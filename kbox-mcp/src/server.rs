//! The MCP tools.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Error, bail};
use kbox_compilers::RemoteRelease;
use kbox_core::{CompilerPhase, CompilerTarget};
use kbox_program_runner::RunFn;
use kbox_session_runner_client::args_reader::read_compiler_args;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::ProgressNotificationParam;
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::compile::{Compiled, Job, compile};
use crate::compiler::{Choice, Compiler, CompilerList, Compilers, Lookup};
use crate::installs::{Install, Installs};
use crate::report::{CompileReport, RunReport, Status, plain_integer};
use crate::run::run;

/// How long one call waits for a compiler download.
///
/// Codex, Junie and Pi give up on a tool call after 60 seconds by default. This leaves room for
/// the compile that follows a finished download.
const INSTALL_WAIT: Duration = Duration::from_secs(40);

/// How often a long call reports progress, which resets the timeout of some clients.
const PROGRESS_INTERVAL: Duration = Duration::from_secs(5);

/// How long a program may run when the call doesn't say.
const DEFAULT_RUN_TIMEOUT_SECS: u64 = 30;

/// The longest run a call can ask for.
const MAX_RUN_TIMEOUT_SECS: u64 = 600;

/// What the program is compiled to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
enum Target {
    Js,
    WasmJs,
    WasmWasi,
    Jvm,
}

impl From<Target> for CompilerTarget {
    fn from(target: Target) -> Self {
        match target {
            Target::Js => Self::Js,
            Target::WasmJs => Self::WasmJs,
            Target::WasmWasi => Self::WasmWasi,
            Target::Jvm => Self::Jvm,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct CompileParams {
    /// Kotlin source. `// FILE: name.kt` splits it into files, `// MODULE: name(dependency)`
    /// into modules. With modules, the one holding `fun main()` must be called `main`.
    code: String,
    target: Target,
    /// A Kotlin version such as `2.2.0`, the absolute path of a Kotlin checkout with a built
    /// `dist/`, or `local` for the checkout the server was started with. Default: see
    /// `list_compilers`.
    #[serde(default)]
    compiler: Option<String>,
    /// Extra compiler arguments per phase, e.g. `{"klib": ["-Xcontext-parameters"]}`. Phases:
    /// `klib` then `js`, `wasm-js` or `wasm-wasi`; only `jvm` for the JVM.
    #[serde(default)]
    compiler_args: BTreeMap<String, Vec<String>>,
    /// Download the compiler release if it isn't installed. Set it only when the user agreed.
    #[serde(default)]
    install_missing: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct RunParams {
    #[serde(flatten)]
    compile: CompileParams,
    /// The program's whole standard input.
    #[serde(default)]
    stdin: String,
    /// Stop the program after this many seconds, 1 to 600. Default: 30.
    #[serde(default)]
    #[schemars(transform = plain_integer)]
    timeout_secs: Option<u64>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct ListCompilersParams {
    /// Also list the releases that can be downloaded.
    #[serde(default)]
    include_remote: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct ListArgsParams {
    target: Target,
    /// Same as in `compile`. It must be installed.
    #[serde(default)]
    compiler: Option<String>,
    /// Keep only arguments whose name or description contains this text, ignoring case.
    #[serde(default)]
    query: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct ArgEntry {
    name: String,
    description: String,
    obsolete: bool,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct ArgList {
    compiler: String,
    args: Vec<ArgEntry>,
}

/// The kbox MCP server.
#[derive(Clone)]
pub(crate) struct Kbox {
    compilers: Compilers,
    installs: Arc<Installs>,
    start_program: RunFn,
    install_wait: Duration,
}

/// What a compile leads to: a finished compile, or the reason there is none yet.
enum Outcome {
    Compiled(Box<(Compiler, Compiled)>),
    Stopped(Box<CompileReport>),
}

impl Kbox {
    pub(crate) fn new(compilers: Compilers, start_program: RunFn) -> Self {
        let installs = Installs::new(compilers.source.clone(), compilers.store.clone());
        Self {
            compilers,
            installs: Arc::new(installs),
            start_program,
            install_wait: INSTALL_WAIT,
        }
    }

    async fn find_compiler(&self, choice: Option<&str>) -> Result<Lookup, Error> {
        let choice = choice.map(str::parse::<Choice>).transpose()?;
        let compilers = self.compilers.clone();
        blocking(move || compilers.find(choice)).await
    }

    /// Finds the call's compiler, installing it when that is allowed.
    async fn prepare_compiler(
        &self,
        params: &CompileParams,
    ) -> Result<Result<Compiler, CompileReport>, Error> {
        let target = params.target.into();
        let release = match self.find_compiler(params.compiler.as_deref()).await? {
            Lookup::Ready(compiler) => return Ok(Ok(*compiler)),
            Lookup::Missing(release) => release,
        };
        // A started download was already agreed to.
        if !params.install_missing && !self.installs.is_started(&release.version) {
            return Ok(Err(CompileReport::not_installed(target, &release)));
        }
        let install = self.installs.install(release.clone(), self.install_wait);
        match install.await? {
            Install::Running(progress) => {
                Ok(Err(CompileReport::installing(target, &release, progress)))
            }
            Install::Finished => self.installed(&release).await.map(Ok),
        }
    }

    async fn installed(&self, release: &RemoteRelease) -> Result<Compiler, Error> {
        match self
            .find_compiler(Some(&release.version.to_string()))
            .await?
        {
            Lookup::Ready(compiler) => Ok(*compiler),
            Lookup::Missing(_) => bail!("Kotlin {} was removed while in use", release.version),
        }
    }

    async fn compile_snippet(&self, params: CompileParams) -> Result<Outcome, Error> {
        let target = CompilerTarget::from(params.target);
        let args = phase_args(target, &params.compiler_args)?;
        let compiler = match self.prepare_compiler(&params).await? {
            Ok(compiler) => compiler,
            Err(report) => return Ok(Outcome::Stopped(Box::new(report))),
        };
        let compiled = compile(Job {
            environment: compiler.environment.clone(),
            target,
            code: params.code,
            args,
        })
        .await?;
        Ok(Outcome::Compiled(Box::new((compiler, compiled))))
    }

    async fn run_snippet(&self, params: RunParams) -> Result<RunReport, Error> {
        let timeout = params.timeout_secs.unwrap_or(DEFAULT_RUN_TIMEOUT_SECS);
        if !(1..=MAX_RUN_TIMEOUT_SECS).contains(&timeout) {
            bail!("timeout_secs must be from 1 to {MAX_RUN_TIMEOUT_SECS}, got {timeout}");
        }
        let target = params.compile.target.into();
        let (compiler, compiled) = match self.compile_snippet(params.compile).await? {
            Outcome::Compiled(done) => *done,
            Outcome::Stopped(report) => return Ok((*report).into()),
        };
        let mut report: RunReport =
            CompileReport::compiled(target, compiler.label, &compiled).into();
        let Some(output) = &compiled.result.output else {
            return Ok(report);
        };
        let program = run(
            &self.start_program,
            output,
            compiler
                .environment
                .jvm_stdlib_file()
                .map(|path| path.as_path()),
            params.stdin,
            Duration::from_secs(timeout),
        );
        match program.await {
            Ok(program) => report.program = Some(program),
            Err(error) => {
                report.compile.status = Status::RunFailedToStart;
                report.compile.message = Some(error.to_string());
            }
        }
        Ok(report)
    }

    async fn compiler_args(&self, params: ListArgsParams) -> Result<ArgList, Error> {
        let compiler = match self.find_compiler(params.compiler.as_deref()).await? {
            Lookup::Ready(compiler) => compiler,
            Lookup::Missing(release) => bail!(
                "Kotlin {0} is not installed. Ask the user whether to download it, then call `compile` with `compiler: \"{0}\"` and `install_missing: true`.",
                release.version
            ),
        };
        let query = params.query.unwrap_or_default().to_lowercase();
        blocking(move || {
            let args = read_compiler_args(params.target.into(), compiler.environment.jar_files())?;
            let args = args
                .into_iter()
                .filter(|arg| {
                    arg.name.to_lowercase().contains(&query)
                        || arg.description.to_lowercase().contains(&query)
                })
                .map(|arg| ArgEntry {
                    name: arg.name,
                    description: arg.description,
                    obsolete: arg.is_obsolete,
                })
                .collect();
            Ok(ArgList {
                compiler: compiler.label,
                args,
            })
        })
        .await
    }
}

#[tool_router]
impl Kbox {
    #[tool(
        description = "Compile a Kotlin snippet. Returns diagnostics and the paths of the generated files (JavaScript, Wasm, klibs, jars). Compile errors are a normal result, not a tool failure.",
        annotations(
            title = "Compile Kotlin",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn compile(
        &self,
        Parameters(params): Parameters<CompileParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<Json<CompileReport>, String> {
        let target = params.target.into();
        let work = async {
            Ok(match self.compile_snippet(params).await? {
                Outcome::Compiled(done) => CompileReport::compiled(target, done.0.label, &done.1),
                Outcome::Stopped(report) => *report,
            })
        };
        answer(&context, work).await
    }

    #[tool(
        description = "Compile a Kotlin snippet and run its main(). Returns what `compile` returns plus stdout, stderr and the exit code. The code runs on this machine without a sandbox. JVM programs need Java; JS and Wasm programs need Node.js.",
        annotations(
            title = "Run Kotlin",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = true
        )
    )]
    async fn run(
        &self,
        Parameters(params): Parameters<RunParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<Json<RunReport>, String> {
        answer(&context, self.run_snippet(params)).await
    }

    #[tool(
        description = "List the Kotlin compilers that can be used, the targets each supports, and the default one.",
        annotations(title = "List Kotlin compilers", read_only_hint = true)
    )]
    async fn list_compilers(
        &self,
        Parameters(params): Parameters<ListCompilersParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<Json<CompilerList>, String> {
        let compilers = self.compilers.clone();
        answer(
            &context,
            blocking(move || compilers.list(params.include_remote)),
        )
        .await
    }

    #[tool(
        description = "List the command-line arguments a compiler accepts for a target, with descriptions. Pass `query` to search: the full list has hundreds.",
        annotations(title = "List Kotlin compiler arguments", read_only_hint = true)
    )]
    async fn list_compiler_args(
        &self,
        Parameters(params): Parameters<ListArgsParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<Json<ArgList>, String> {
        answer(&context, self.compiler_args(params)).await
    }
}

#[tool_handler(
    name = "kbox",
    instructions = "Compiles and runs Kotlin snippets for JVM, JS and Wasm with any Kotlin 2.x compiler, including one built from a local Kotlin checkout."
)]
impl ServerHandler for Kbox {}

/// Runs `work` off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .context("The call stopped unexpectedly")?
}

/// Turns `work` into a tool result, reporting progress while it lasts.
///
/// Drops `work` when the client cancels the call or disconnects, which stops the processes it
/// started.
async fn answer<T>(
    context: &RequestContext<RoleServer>,
    work: impl Future<Output = Result<T, Error>>,
) -> Result<Json<T>, String> {
    let progress_token = context.meta.get_progress_token();
    let mut ticks = tokio::time::interval_at(Instant::now() + PROGRESS_INTERVAL, PROGRESS_INTERVAL);
    let mut progress = 0.0;
    let mut work = std::pin::pin!(work);
    loop {
        tokio::select! {
            result = &mut work => return result.map(Json).map_err(|error| format!("{error:#}")),
            () = context.ct.cancelled() => return Err("The call was cancelled".to_owned()),
            _ = ticks.tick() => {
                if let Some(token) = &progress_token {
                    progress += 1.0;
                    let update = ProgressNotificationParam::new(token.clone(), progress);
                    let _ = context.peer.notify_progress(update).await;
                }
            }
        }
    }
}

/// `args` keyed by the phases of `target`'s pipeline.
///
/// # Errors
///
/// Returns an error for a phase `target` doesn't have.
fn phase_args(
    target: CompilerTarget,
    args: &BTreeMap<String, Vec<String>>,
) -> Result<BTreeMap<CompilerPhase, Vec<String>>, Error> {
    let pipeline = target.pipeline();
    args.iter()
        .map(|(name, args)| {
            let phase = pipeline.iter().find(|phase| phase.to_string() == *name);
            match phase {
                Some(phase) => Ok((*phase, args.clone())),
                None => {
                    let phases: Vec<String> = pipeline.iter().map(ToString::to_string).collect();
                    bail!(
                        "The {target} target has no `{name}` phase; its phases are: {}",
                        phases.join(", ")
                    )
                }
            }
        })
        .collect()
}

/// Tests over a real MCP connection, with fake releases. Compiles with a real compiler are in
/// `tests/stdio.rs`.
#[cfg(test)]
mod tests {
    use rmcp::ServiceExt as _;
    use rmcp::model::{CallToolRequestParams, CallToolResult};
    use rmcp::service::{RoleClient, RunningService};
    use serde_json::{Value, json};

    use super::*;
    use crate::test_support::{FakeReleases, compilers_from, install_release};

    type Client = RunningService<RoleClient, ()>;

    /// Connects a client to a server that finds releases in `releases` and `store`.
    async fn connect(
        store: &std::path::Path,
        releases: Arc<FakeReleases>,
        install_wait: Duration,
    ) -> Client {
        let start: RunFn = Arc::new(kbox_program_runner::run);
        let mut kbox = Kbox::new(compilers_from(store, releases), start);
        kbox.install_wait = install_wait;
        let (client, server) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            let service = kbox.serve(server).await.expect("server starts");
            service.waiting().await.expect("server ends");
        });
        ().serve(client).await.expect("client connects")
    }

    async fn call(client: &Client, tool: &'static str, args: Value) -> CallToolResult {
        let Value::Object(args) = args else {
            panic!("arguments must be an object");
        };
        client
            .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
            .await
            .expect("the call is answered")
    }

    fn structured(result: CallToolResult) -> Value {
        assert_ne!(result.is_error, Some(true), "{result:?}");
        result.structured_content.expect("structured content")
    }

    fn error_text(result: &CallToolResult) -> String {
        assert_eq!(result.is_error, Some(true), "{result:?}");
        format!("{:?}", result.content)
    }

    /// Clients before the 2026-07-28 protocol drop output schemas that aren't objects, and
    /// not every client follows a `$ref` in the arguments.
    #[tokio::test]
    async fn every_tool_has_flat_arguments_and_an_object_result() {
        let store = tempfile::tempdir().unwrap();
        let client = connect(store.path(), Arc::default(), INSTALL_WAIT).await;

        let tools = client.list_all_tools().await.unwrap();

        let mut names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["compile", "list_compiler_args", "list_compilers", "run"]
        );
        for tool in &tools {
            assert!(tool.description.is_some(), "{}", tool.name);
            assert!(!tool.input_schema.contains_key("$defs"), "{}", tool.name);
            let output = tool.output_schema.as_ref().expect("output schema");
            assert_eq!(output["type"], "object", "{}", tool.name);
            let schemas = format!("{:?} {output:?}", tool.input_schema);
            assert!(!schemas.contains("uint"), "{}: {schemas}", tool.name);
        }
        let run = tools.iter().find(|tool| tool.name == "run").unwrap();
        let properties = run.input_schema["properties"].as_object().unwrap();
        for name in ["code", "target", "compiler", "stdin", "timeout_secs"] {
            assert!(properties.contains_key(name), "{name} in {properties:?}");
        }
    }

    #[tokio::test]
    async fn a_missing_compiler_is_downloaded_only_with_consent() {
        let store = tempfile::tempdir().unwrap();
        let releases = Arc::new(FakeReleases::listing(&["2.2.0"]));
        let client = connect(store.path(), releases.clone(), INSTALL_WAIT).await;

        for tool in ["compile", "run"] {
            let args = json!({ "code": "fun main() {}", "target": "js", "compiler": "2.2.0" });
            let report = structured(call(&client, tool, args).await);
            assert_eq!(report["status"], "compiler_not_installed");
            assert_eq!(report["release"]["version"], "2.2.0");
            assert_eq!(report["release"]["download_bytes"], 1000);
        }
        assert_eq!(releases.downloads(), 0);
    }

    #[tokio::test]
    async fn a_running_download_is_joined_by_the_next_call() {
        let store = tempfile::tempdir().unwrap();
        let releases = Arc::new(FakeReleases::listing(&["2.2.0"]).gated());
        let client = connect(store.path(), releases.clone(), Duration::from_millis(10)).await;
        let args = json!({ "code": "fun main() {}", "target": "js", "compiler": "2.2.0" });
        let mut consent = args.clone();
        consent["install_missing"] = json!(true);

        let first = structured(call(&client, "compile", consent).await);
        // The user already agreed: no `install_missing` needed any more.
        let second = structured(call(&client, "compile", args).await);

        assert_eq!(first["status"], "installing");
        assert_eq!(second["status"], "installing");
        releases.open_gate();
        let marker = store.path().join("release-2.2.0/kbox.json");
        tokio::time::timeout(Duration::from_secs(20), async {
            while !marker.is_file() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the download goes on between calls");
        assert_eq!(releases.downloads(), 1);
    }

    #[tokio::test]
    async fn bad_arguments_are_explained() {
        let store = tempfile::tempdir().unwrap();
        install_release(store.path(), "2.2.0");
        let client = connect(store.path(), Arc::default(), INSTALL_WAIT).await;
        let with = |key: &str, value: Value| {
            let mut args = json!({ "code": "fun main() {}", "target": "js" });
            args[key] = value;
            args
        };

        for (args, expected) in [
            (
                with("compiler_args", json!({ "jvm": [] })),
                "its phases are: klib, js",
            ),
            (with("compiler", json!("kotlin/dist")), "must be absolute"),
            (with("timeout_secs", json!(0)), "from 1 to 600"),
        ] {
            let error = error_text(&call(&client, "run", args).await);
            assert!(error.contains(expected), "{error}");
        }
    }

    #[tokio::test]
    async fn an_unknown_target_is_rejected() {
        let store = tempfile::tempdir().unwrap();
        let client = connect(store.path(), Arc::default(), INSTALL_WAIT).await;
        let args = json!({ "code": "", "target": "native" });
        let Value::Object(args) = args else {
            unreachable!("the literal above is an object");
        };

        let result = client
            .call_tool(CallToolRequestParams::new("compile").with_arguments(args))
            .await;

        let text = format!("{result:?}");
        assert!(
            text.contains("native") && text.contains("wasm-js"),
            "{text}"
        );
    }
}
