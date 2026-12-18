//! Owns the active compile or compile-and-run session and publishes its console transcript.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::Sender;
use gpui_kit::{AsyncApp, Context, EventEmitter, Task, WeakEntity};
use kbox_core::OutputProgram;
use kbox_session_runner_client::session::SessionKillHandle;

use crate::runner::{RunControl, RunError, RunOutput, Running};

/// Starts a compiled program: [`crate::runner::run`], or a fake in tests.
pub type RunFn = Arc<
    dyn Fn(&OutputProgram, Option<&Path>, Sender<RunOutput>) -> Result<Running, RunError>
        + Send
        + Sync,
>;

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
    run: RunFn,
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
    pub fn new(run: RunFn) -> Self {
        Self { run, active: None }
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

    /// Starts a successful Compile & Run's program, unless compilation was stopped.
    ///
    /// `jvm_stdlib` is the compiler's `kotlin-stdlib.jar`, which JVM programs run against.
    pub fn start_run(
        &mut self,
        output: &OutputProgram,
        jvm_stdlib: Option<&Path>,
        cx: &mut Context<Self>,
    ) {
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
        let (tx, rx) = async_channel::unbounded();
        let Running {
            control,
            label,
            command_line,
        } = match (self.run)(output, jvm_stdlib, tx) {
            Ok(running) => running,
            Err(RunError { title, message }) => {
                cx.emit(SessionEvent::RunFailed {
                    title,
                    message: message.clone(),
                });
                console_output(ConsoleStream::System, message, cx);
                self.end(cx);
                return;
            }
        };
        console_output(ConsoleStream::System, format!("> {command_line}"), cx);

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
    use std::path::PathBuf;
    use std::rc::Rc;

    use gpui_kit::{Entity, Subscription, TestAppContext};
    use kbox_core::{JsOutput, JvmOutput};

    use super::*;
    use crate::AppState;
    use crate::test_support::init_app_state_with_run;

    /// A fake program starter: records what it was given and answers with `emit`, or fails
    /// with `error`.
    #[derive(Default)]
    struct FakeRun {
        output: Mutex<Option<Sender<RunOutput>>>,
        jvm_stdlib: Mutex<Option<PathBuf>>,
        error: Option<RunError>,
    }

    impl FakeRun {
        fn failing(title: &str, message: &str) -> Self {
            Self {
                error: Some(RunError {
                    title: title.into(),
                    message: message.into(),
                }),
                ..Self::default()
            }
        }

        fn emit(&self, event: RunOutput) {
            self.output
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .try_send(event)
                .unwrap();
        }

        fn start(
            &self,
            program: &OutputProgram,
            jvm_stdlib: Option<&Path>,
            output: Sender<RunOutput>,
        ) -> Result<Running, RunError> {
            if let Some(error) = &self.error {
                return Err(error.clone());
            }
            *self.output.lock().unwrap() = Some(output.clone());
            *self.jvm_stdlib.lock().unwrap() = jvm_stdlib.map(Path::to_path_buf);
            let (label, command_line) = match program {
                OutputProgram::Js(_) => ("node main.mjs", "node --enable-source-maps main.mjs"),
                OutputProgram::Jvm(_) => ("java MainKt", "java -cp /out/build/jvm/main.jar MainKt"),
            };
            Ok(Running {
                control: Box::new(FakeControl(output)),
                label: label.into(),
                command_line: command_line.into(),
            })
        }
    }

    struct FakeControl(Sender<RunOutput>);

    impl RunControl for FakeControl {
        fn write_stdin(&mut self, text: &str) -> std::io::Result<()> {
            self.0.try_send(RunOutput::Stdout(text.into())).unwrap();
            Ok(())
        }

        fn kill(&mut self) {
            let _ = self.0.try_send(RunOutput::Exited(None));
        }
    }

    fn setup(fake: &Arc<FakeRun>, cx: &mut TestAppContext) -> Entity<SessionModel> {
        let fake = fake.clone();
        let run: RunFn =
            Arc::new(move |program, jvm_stdlib, output| fake.start(program, jvm_stdlib, output));
        cx.update(|cx| {
            init_app_state_with_run(None, run, cx);
            AppState::global(cx).session.clone()
        })
    }

    fn js_output() -> OutputProgram {
        OutputProgram::Js(JsOutput {
            entry: PathBuf::from("/out/build/js/main.mjs"),
        })
    }

    fn jvm_output() -> OutputProgram {
        OutputProgram::Jvm(JvmOutput {
            main_jar: PathBuf::from("/out/build/jvm/main.jar"),
            jars: vec![],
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
        let fake = Arc::new(FakeRun::default());
        let session = setup(&fake, cx);
        let (events, _subscription) = record(&session, cx);

        cx.update(|cx| {
            session.update(cx, |session, cx| {
                assert!(session.begin(SessionKind::CompileAndRun, cx).is_some());
                assert!(session.begin(SessionKind::Compile, cx).is_none());
                session.start_run(&js_output(), None, cx);
                session.send_input("hello\n", cx);
            })
        });
        fake.emit(RunOutput::Stderr("error".into()));
        fake.emit(RunOutput::Exited(Some(0)));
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
        let fake = Arc::new(FakeRun::default());
        let session = setup(&fake, cx);
        cx.update(|cx| {
            session.update(cx, |session, cx| {
                let cancel = session.begin(SessionKind::CompileAndRun, cx).unwrap();
                session.stop(cx);
                assert!(cancel.is_cancelled());
                session.start_run(&js_output(), None, cx);
                assert_eq!(session.state(), SessionState::Idle);
            })
        });
        assert!(fake.output.lock().unwrap().is_none());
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
        let session = setup(&Arc::new(FakeRun::default()), cx);
        let (events, _subscription) = record(&session, cx);
        cx.update(|cx| {
            session.update(cx, |session, cx| {
                session.begin(SessionKind::CompileAndRun, cx).unwrap();
                session.start_run(&js_output(), None, cx);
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
    fn a_failed_start_reports_the_error_without_entering_running(cx: &mut TestAppContext) {
        let fake = Arc::new(FakeRun::failing("Node.js not found", "Install Node.js."));
        let session = setup(&fake, cx);
        let (events, _subscription) = record(&session, cx);
        cx.update(|cx| {
            session.update(cx, |session, cx| {
                session.begin(SessionKind::CompileAndRun, cx).unwrap();
                session.start_run(&js_output(), None, cx);
                assert_eq!(session.state(), SessionState::Idle);
            })
        });
        cx.run_until_parked();

        assert_eq!(
            *events.borrow(),
            [
                state(SessionStage::Compiling),
                SessionEvent::ConsoleCleared,
                SessionEvent::RunFailed {
                    title: "Node.js not found".into(),
                    message: "Install Node.js.".into()
                },
                system("Install Node.js."),
                SessionEvent::StateChanged(SessionState::Idle),
            ]
        );
    }

    #[gpui_kit::test]
    fn jvm_run_gets_the_stdlib_and_streams_output(cx: &mut TestAppContext) {
        let fake = Arc::new(FakeRun::default());
        let session = setup(&fake, cx);
        let (events, _subscription) = record(&session, cx);
        let stdlib = PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar");

        cx.update(|cx| {
            session.update(cx, |session, cx| {
                assert!(session.begin(SessionKind::CompileAndRun, cx).is_some());
                session.start_run(&jvm_output(), Some(&stdlib), cx);
            })
        });
        fake.emit(RunOutput::Stdout("Hello\n".into()));
        fake.emit(RunOutput::Exited(Some(0)));
        cx.run_until_parked();

        assert_eq!(*fake.jvm_stdlib.lock().unwrap(), Some(stdlib));
        assert_eq!(
            *events.borrow(),
            [
                state(SessionStage::Compiling),
                SessionEvent::ConsoleCleared,
                system("> java -cp /out/build/jvm/main.jar MainKt"),
                state(SessionStage::Running),
                SessionEvent::ConsoleOutput {
                    stream: ConsoleStream::Stdout,
                    text: "Hello\n".into()
                },
                system("java MainKt finished with exit code 0"),
                SessionEvent::StateChanged(SessionState::Idle),
            ]
        );
    }
}
