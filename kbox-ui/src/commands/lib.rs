use anyhow::Error;
use async_trait::async_trait;
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::{App, AsyncApp, Global, Task};

/// A UI command executed serially by the [`CommandDispatcher`].
#[async_trait(?Send)]
pub trait Command {
    /// Executes the command asynchronously on the GPUI main thread.
    async fn execute(&self, cx: &mut AsyncApp) -> Result<(), Error>;
}

/// A serial, FIFO command queue drained on the GPUI main thread.
///
/// Stored as a GPUI [`Global`], so any code with access to `&App` can enqueue
/// commands once [`CommandDispatcher::init`] has run (see [`crate::init`]).
/// Commands execute one at a time, in dispatch order; a command dispatched
/// while another one is running waits until that command completes.
pub struct CommandDispatcher {
    tx: UnboundedSender<Box<dyn Command>>,
    _worker: Task<()>,
}

impl Global for CommandDispatcher {}

impl CommandDispatcher {
    /// Installs the dispatcher global and spawns its drain task. Call once at startup.
    pub fn init(cx: &mut App) {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Box<dyn Command>>();
        let worker = cx.spawn(async move |cx| {
            while let Some(command) = rx.next().await {
                if let Err(error) = command.execute(cx).await {
                    log::error!("{error}");
                }
            }
        });
        cx.set_global(Self {
            tx,
            _worker: worker,
        });
    }

    /// Enqueues a command for serial, in-order execution on the GPUI main thread.
    ///
    /// Panics if [`CommandDispatcher::init`] has not run yet.
    pub fn dispatch(command: impl Command + 'static, cx: &App) {
        cx.global::<Self>()
            .tx
            .clone()
            .unbounded_send(Box::new(command))
            .expect("command dispatcher worker is not running");
    }
}

#[cfg(test)]
mod tests {
    use super::CommandDispatcher;
    use crate::Command;
    use anyhow::{Error, anyhow};
    use async_trait::async_trait;
    use gpui_kit::{AsyncApp, TestAppContext};
    use std::{cell::RefCell, rc::Rc};

    /// Records command start and completion so interleaving between commands becomes visible.
    pub(super) struct ProbeCommand {
        pub(super) name: &'static str,
        pub(super) log: Rc<RefCell<Vec<String>>>,
    }

    #[async_trait(?Send)]
    impl Command for ProbeCommand {
        async fn execute(&self, _cx: &mut AsyncApp) -> Result<(), Error> {
            self.log.borrow_mut().push(format!("{}:start", self.name));
            yield_once().await;
            self.log.borrow_mut().push(format!("{}:end", self.name));
            Ok(())
        }
    }

    struct FailingCommand {
        name: &'static str,
        log: Rc<RefCell<Vec<String>>>,
    }

    #[async_trait(?Send)]
    impl Command for FailingCommand {
        async fn execute(&self, _cx: &mut AsyncApp) -> Result<(), Error> {
            self.log.borrow_mut().push(format!("{}:fail", self.name));
            yield_once().await;
            Err(anyhow!("command failed"))
        }
    }

    /// Yields once to the executor so concurrent command execution becomes visible.
    async fn yield_once() {
        let mut yielded = false;
        std::future::poll_fn(|cx| {
            if yielded {
                std::task::Poll::Ready(())
            } else {
                yielded = true;
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        })
        .await;
    }

    #[gpui_kit::test]
    fn dispatches_commands_serially_in_fifo_order(cx: &mut TestAppContext) {
        cx.update(CommandDispatcher::init);
        let log = Rc::new(RefCell::new(Vec::new()));

        cx.update(|cx| {
            CommandDispatcher::dispatch(
                ProbeCommand {
                    name: "first",
                    log: log.clone(),
                },
                cx,
            );
            CommandDispatcher::dispatch(
                ProbeCommand {
                    name: "second",
                    log: log.clone(),
                },
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(
            *log.borrow(),
            ["first:start", "first:end", "second:start", "second:end"]
        );

        // A dispatch after the queue has drained wakes the idle worker again.
        cx.update(|cx| {
            CommandDispatcher::dispatch(
                ProbeCommand {
                    name: "third",
                    log: log.clone(),
                },
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(
            *log.borrow(),
            [
                "first:start",
                "first:end",
                "second:start",
                "second:end",
                "third:start",
                "third:end",
            ]
        );
    }

    #[gpui_kit::test]
    fn continues_draining_after_failed_command(cx: &mut TestAppContext) {
        cx.update(CommandDispatcher::init);
        let log = Rc::new(RefCell::new(Vec::new()));

        cx.update(|cx| {
            CommandDispatcher::dispatch(
                FailingCommand {
                    name: "first",
                    log: log.clone(),
                },
                cx,
            );
            CommandDispatcher::dispatch(
                ProbeCommand {
                    name: "second",
                    log: log.clone(),
                },
                cx,
            );
        });
        cx.run_until_parked();

        assert_eq!(*log.borrow(), ["first:fail", "second:start", "second:end"]);
    }
}
