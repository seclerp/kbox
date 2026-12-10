//! Owns the active compile or compile-and-run session and publishes its console transcript.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::{AsyncApp, Context, EventEmitter, Task, WeakEntity};
use kbox_session_runner_client::session::SessionKillHandle;

use crate::runner::{JsRunner, RunControl, RunError, RunOutput};

const NODE_REQUIRED: &str = "Node.js is required to run Kotlin/JS programs. Install it from https://nodejs.org and make sure `node` is on PATH (or set KBOX_NODE).";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Compile,
    CompileAndRun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStage {
    Compiling,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Active {
        kind: SessionKind,
        stage: SessionStage,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    StateChanged(SessionState),
    ConsoleCleared,
    ConsoleOutput { stream: ConsoleStream, text: String },
    RunFailed { title: String, message: String },
}

/// Stops the compiler even if it wasn't yet started when Stop was pressed.
#[derive(Default)]
pub struct CompileCancel {
    cancelled: AtomicBool,
    killer: Mutex<Option<SessionKillHandle>>,
}

impl CompileCancel {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn attach(&self, handle: SessionKillHandle) {
        let mut killer = self.killer.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cancelled() {
            handle.kill();
        } else {
            *killer = Some(handle);
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let handle = self
            .killer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            handle.kill();
        }
    }
}

pub struct SessionModel {
    runner: Arc<dyn JsRunner>,
    active: Option<ActiveSession>,
}

struct ActiveSession {
    kind: SessionKind,
    stage: Stage,
}

enum Stage {
    Compiling(Arc<CompileCancel>),
    Running {
        label: String,
        control: Box<dyn RunControl>,
        stop_requested: bool,
        _pump: Task<()>,
    },
}

impl EventEmitter<SessionEvent> for SessionModel {}

impl SessionModel {
    pub fn new(runner: Arc<dyn JsRunner>) -> Self {
        Self {
            runner,
            active: None,
        }
    }

    pub fn state(&self) -> SessionState {
        match &self.active {
            None => SessionState::Idle,
            Some(active) => SessionState::Active {
                kind: active.kind,
                stage: match active.stage {
                    Stage::Compiling(_) => SessionStage::Compiling,
                    Stage::Running { .. } => SessionStage::Running,
                },
            },
        }
    }

    /// Begins compilation, or returns `None` if a session is already active.
    pub fn begin(
        &mut self,
        kind: SessionKind,
        cx: &mut Context<Self>,
    ) -> Option<Arc<CompileCancel>> {
        if self.active.is_some() {
            return None;
        }
        let cancel = Arc::new(CompileCancel::default());
        self.active = Some(ActiveSession {
            kind,
            stage: Stage::Compiling(cancel.clone()),
        });
        self.state_changed(cx);
        Some(cancel)
    }

    /// Ends a session that won't proceed from compilation to running.
    pub fn finish(&mut self, cx: &mut Context<Self>) {
        if let Some(ActiveSession {
            stage: Stage::Compiling(_),
            ..
        }) = self.active
        {
            self.end(cx);
        }
    }

    pub fn stop(&mut self, _cx: &mut Context<Self>) {
        match self.active.as_mut().map(|active| &mut active.stage) {
            Some(Stage::Compiling(cancel)) => cancel.cancel(),
            Some(Stage::Running {
                control,
                stop_requested,
                ..
            }) if !*stop_requested => {
                *stop_requested = true;
                control.kill();
            }
            _ => {}
        }
    }

    /// Starts a successful Compile & Run's entry file, unless compilation was stopped.
    pub fn start_run(&mut self, entry: &Path, cx: &mut Context<Self>) {
        let Some(ActiveSession {
            kind: SessionKind::CompileAndRun,
            stage: Stage::Compiling(cancel),
        }) = &self.active
        else {
            return;
        };
        if cancel.is_cancelled() {
            self.end(cx);
            return;
        }

        cx.emit(SessionEvent::ConsoleCleared);
        console_output(
            ConsoleStream::System,
            format!("> {}", self.runner.command_line(entry)),
            cx,
        );
        let label = self.runner.label(entry);
        let (tx, rx) = async_channel::unbounded();
        let control = match self.runner.start(entry, tx) {
            Ok(control) => control,
            Err(error) => {
                let (title, message) = match error {
                    RunError::NodeNotFound => ("Node.js not found".into(), NODE_REQUIRED.into()),
                    RunError::Spawn(error) => (
                        "Could not run Kotlin/JS program".into(),
                        format!("Could not start {label}: {error}"),
                    ),
                };
                cx.emit(SessionEvent::RunFailed {
                    title,
                    message: message.clone(),
                });
                console_output(ConsoleStream::System, message, cx);
                self.end(cx);
                return;
            }
        };

        let pump = cx.spawn(async move |session: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                let (stream, text) = match rx.recv().await {
                    Ok(RunOutput::Stdout(text)) => (ConsoleStream::Stdout, text),
                    Ok(RunOutput::Stderr(text)) => (ConsoleStream::Stderr, text),
                    result => {
                        let code = match result {
                            Ok(RunOutput::Exited(code)) => code,
                            _ => None,
                        };
                        let _ = session.update(cx, |session, cx| session.run_finished(code, cx));
                        break;
                    }
                };
                if session
                    .update(cx, |_, cx| console_output(stream, text, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        self.active = Some(ActiveSession {
            kind: SessionKind::CompileAndRun,
            stage: Stage::Running {
                label,
                control,
                stop_requested: false,
                _pump: pump,
            },
        });
        self.state_changed(cx);
    }

    pub fn send_input(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(ActiveSession {
            stage:
                Stage::Running {
                    control,
                    stop_requested: false,
                    ..
                },
            ..
        }) = &mut self.active
            && let Err(error) = control.write_stdin(text)
        {
            console_output(
                ConsoleStream::System,
                format!("Could not write to stdin: {error}"),
                cx,
            );
        }
    }

    fn run_finished(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        let Some(ActiveSession {
            stage:
                Stage::Running {
                    label,
                    stop_requested,
                    ..
                },
            ..
        }) = &self.active
        else {
            return;
        };
        let text = if *stop_requested {
            format!("{label} was stopped")
        } else if let Some(code) = code {
            format!("{label} finished with exit code {code}")
        } else {
            format!("{label} finished without an exit code")
        };
        console_output(ConsoleStream::System, text, cx);
        self.end(cx);
    }

    fn end(&mut self, cx: &mut Context<Self>) {
        self.active = None;
        self.state_changed(cx);
    }

    fn state_changed(&self, cx: &mut Context<Self>) {
        cx.emit(SessionEvent::StateChanged(self.state()));
        cx.notify();
    }
}

impl Drop for SessionModel {
    fn drop(&mut self) {
        if let Some(ActiveSession {
            stage: Stage::Running { control, .. },
            ..
        }) = &mut self.active
        {
            control.kill();
        }
    }
}

fn console_output(stream: ConsoleStream, text: String, cx: &mut Context<SessionModel>) {
    cx.emit(SessionEvent::ConsoleOutput { stream, text });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{Entity, Subscription, TestAppContext};

    use super::*;
    use crate::AppState;
    use crate::test_support::init_app_state_with_runner;

    #[derive(Default)]
    struct FakeRunner {
        output: Mutex<Option<async_channel::Sender<RunOutput>>>,
    }

    impl FakeRunner {
        fn emit(&self, event: RunOutput) {
            self.output
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .try_send(event)
                .unwrap();
        }
    }

    impl JsRunner for FakeRunner {
        fn label(&self, _: &Path) -> String {
            "node main.mjs".into()
        }

        fn command_line(&self, _: &Path) -> String {
            "node --enable-source-maps main.mjs".into()
        }

        fn start(
            &self,
            _: &Path,
            output: async_channel::Sender<RunOutput>,
        ) -> Result<Box<dyn RunControl>, RunError> {
            *self.output.lock().unwrap() = Some(output.clone());
            Ok(Box::new(FakeControl(output)))
        }
    }

    struct FakeControl(async_channel::Sender<RunOutput>);

    impl RunControl for FakeControl {
        fn write_stdin(&mut self, text: &str) -> std::io::Result<()> {
            self.0.try_send(RunOutput::Stdout(text.into())).unwrap();
            Ok(())
        }

        fn kill(&mut self) {
            let _ = self.0.try_send(RunOutput::Exited(None));
        }
    }

    fn setup(runner: Arc<dyn JsRunner>, cx: &mut TestAppContext) -> Entity<SessionModel> {
        cx.update(|cx| {
            init_app_state_with_runner(None, runner, cx);
            AppState::global(cx).session.clone()
        })
    }

    fn record(
        session: &Entity<SessionModel>,
        cx: &mut TestAppContext,
    ) -> (Rc<RefCell<Vec<SessionEvent>>>, Subscription) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = events.clone();
        let subscription = cx.update(|cx| {
            session.update(cx, |_, cx| {
                cx.subscribe(session, move |_, _, event: &SessionEvent, _| {
                    received.borrow_mut().push(event.clone())
                })
            })
        });
        (events, subscription)
    }

    fn system(text: &str) -> SessionEvent {
        SessionEvent::ConsoleOutput {
            stream: ConsoleStream::System,
            text: text.into(),
        }
    }

    fn state(stage: SessionStage) -> SessionEvent {
        SessionEvent::StateChanged(SessionState::Active {
            kind: SessionKind::CompileAndRun,
            stage,
        })
    }

    #[gpui_kit::test]
    fn compile_and_run_streams_output_and_returns_to_idle(cx: &mut TestAppContext) {
        let runner = Arc::new(FakeRunner::default());
        let session = setup(runner.clone(), cx);
        let (events, _subscription) = record(&session, cx);

        cx.update(|cx| {
            session.update(cx, |session, cx| {
                assert!(session.begin(SessionKind::CompileAndRun, cx).is_some());
                assert!(session.begin(SessionKind::Compile, cx).is_none());
                session.start_run(Path::new("main.mjs"), cx);
                session.send_input("hello\n", cx);
            })
        });
        runner.emit(RunOutput::Stderr("error".into()));
        runner.emit(RunOutput::Exited(Some(0)));
        cx.run_until_parked();

        assert_eq!(
            *events.borrow(),
            [
                state(SessionStage::Compiling),
                SessionEvent::ConsoleCleared,
                system("> node --enable-source-maps main.mjs"),
                state(SessionStage::Running),
                SessionEvent::ConsoleOutput {
                    stream: ConsoleStream::Stdout,
                    text: "hello\n".into()
                },
                SessionEvent::ConsoleOutput {
                    stream: ConsoleStream::Stderr,
                    text: "error".into()
                },
                system("node main.mjs finished with exit code 0"),
                SessionEvent::StateChanged(SessionState::Idle),
            ]
        );
    }

    #[gpui_kit::test]
    fn stopped_compile_cannot_start_runner(cx: &mut TestAppContext) {
        let runner = Arc::new(FakeRunner::default());
        let session = setup(runner.clone(), cx);
        cx.update(|cx| {
            session.update(cx, |session, cx| {
                let cancel = session.begin(SessionKind::CompileAndRun, cx).unwrap();
                session.stop(cx);
                assert!(cancel.is_cancelled());
                session.start_run(Path::new("main.mjs"), cx);
                assert_eq!(session.state(), SessionState::Idle);
            })
        });
        assert!(runner.output.lock().unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn cancelled_compile_kills_a_late_runner() {
        use std::os::unix::process::ExitStatusExt as _;

        let sources = tempfile::tempdir().expect("sources");
        let lib = sources.path().join("dist/kotlinc/lib");
        std::fs::create_dir_all(&lib).expect("create lib");
        std::fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");
        std::fs::write(lib.join("kotlin-stdlib.klib"), "").expect("write klib");
        let env = kbox_core::CompilerEnvironment::from_sources(sources.path().to_path_buf())
            .expect("compiler environment");
        let cancel = CompileCancel::default();
        cancel.cancel();

        let compiler = kbox_session_runner_client::session::CompilerSession::start(&env)
            .expect("start runner");
        cancel.attach(compiler.kill_handle());
        let status = compiler.close().expect("wait for runner");
        assert!(status.signal().is_some(), "runner was not killed: {status}");
    }

    #[gpui_kit::test]
    fn stopped_program_reports_stop_and_returns_to_idle(cx: &mut TestAppContext) {
        let session = setup(Arc::new(FakeRunner::default()), cx);
        let (events, _subscription) = record(&session, cx);
        cx.update(|cx| {
            session.update(cx, |session, cx| {
                session.begin(SessionKind::CompileAndRun, cx).unwrap();
                session.start_run(Path::new("main.mjs"), cx);
                session.stop(cx);
            })
        });
        cx.run_until_parked();
        assert!(events.borrow().ends_with(&[
            system("node main.mjs was stopped"),
            SessionEvent::StateChanged(SessionState::Idle)
        ]));
    }

    #[gpui_kit::test]
    fn missing_node_reports_hint_without_entering_running(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let runner = crate::runner::NodeRunner::with_binary(dir.path().join("missing-node"));
        let session = setup(Arc::new(runner), cx);
        let (events, _subscription) = record(&session, cx);
        cx.update(|cx| {
            session.update(cx, |session, cx| {
                session.begin(SessionKind::CompileAndRun, cx).unwrap();
                session.start_run(&dir.path().join("main.mjs"), cx);
                assert_eq!(session.state(), SessionState::Idle);
            })
        });
        cx.run_until_parked();

        assert_eq!(
            *events.borrow(),
            [
                state(SessionStage::Compiling),
                SessionEvent::ConsoleCleared,
                system("> node --enable-source-maps main.mjs"),
                SessionEvent::RunFailed {
                    title: "Node.js not found".into(),
                    message: NODE_REQUIRED.into()
                },
                system(NODE_REQUIRED),
                SessionEvent::StateChanged(SessionState::Idle),
            ]
        );
    }
}
