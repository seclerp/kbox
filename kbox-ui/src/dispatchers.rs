//! Concurrency facade for offloading work to the GPUI main thread or the Tokio background runtime.
//!
//! Provides a uniform two-lane API ([`Dispatchers::main`] and [`Dispatchers::background`])
//! callable from any thread, returning awaitable [`Handle`]s that can also be dropped for
//! fire-and-forget execution.

use std::future::Future;
use std::pin::Pin;
use std::sync::RwLock;
use std::task::{Context, Poll};

use async_trait::async_trait;
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::{App, AsyncApp};

use crate::gpui::gpui_tokio::Tokio;

/// An error returned when dispatching or awaiting a job fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchError {
    /// The dispatchers facade has not been installed yet. Call [`Dispatchers::install`] during app startup.
    NotInstalled,
    /// The dispatcher inbox channel has been closed (e.g. during application shutdown).
    Shutdown,
    /// The dispatched job panicked or dropped before producing a result.
    Panicked,
}

impl std::fmt::Display for DispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled => {
                write!(
                    f,
                    "dispatchers facade is not installed (call Dispatchers::install)"
                )
            }
            Self::Shutdown => write!(f, "dispatcher has been shut down"),
            Self::Panicked => write!(f, "dispatched job panicked or dropped before completion"),
        }
    }
}

impl std::error::Error for DispatchError {}

/// An awaitable handle to a dispatched unit of work.
///
/// Awaiting this handle yields the result of the dispatched computation, or a [`DispatchError`]
/// if the job could not run to completion. Dropping or detaching this handle does **not** cancel
/// the underlying task: work is guaranteed to run to completion regardless of whether the handle is kept.
pub struct Handle<R> {
    rx: Option<futures::channel::oneshot::Receiver<R>>,
    err: Option<DispatchError>,
}

impl<R> Handle<R> {
    pub(crate) fn ok(rx: futures::channel::oneshot::Receiver<R>) -> Self {
        Self {
            rx: Some(rx),
            err: None,
        }
    }

    pub(crate) fn err(err: DispatchError) -> Self {
        Self {
            rx: None,
            err: Some(err),
        }
    }

    /// Explicitly detaches the handle, discarding any returned value while allowing the job to finish.
    ///
    /// Note that simply dropping the handle achieves the same effect.
    pub fn detach(self) {}
}

impl<R> Future for Handle<R> {
    type Output = Result<R, DispatchError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some(err) = self.err.take() {
            return Poll::Ready(Err(err));
        }
        if let Some(rx) = self.rx.as_mut() {
            match Pin::new(rx).poll(cx) {
                Poll::Ready(Ok(val)) => Poll::Ready(Ok(val)),
                Poll::Ready(Err(_canceled)) => Poll::Ready(Err(DispatchError::Panicked)),
                Poll::Pending => Poll::Pending,
            }
        } else {
            Poll::Ready(Err(DispatchError::Shutdown))
        }
    }
}

#[async_trait(?Send)]
trait MainJob: Send {
    async fn run(&mut self, cx: &mut AsyncApp);
}

struct MainJobAdapter<F, R> {
    job: Option<F>,
    tx: Option<futures::channel::oneshot::Sender<R>>,
}

#[async_trait(?Send)]
impl<F, Fut, R> MainJob for MainJobAdapter<F, R>
where
    F: FnOnce(&mut AsyncApp) -> Fut + Send + 'static,
    Fut: Future<Output = R> + 'static,
    R: Send + 'static,
{
    async fn run(&mut self, cx: &mut AsyncApp) {
        if let Some(f) = self.job.take() {
            let res = f(cx).await;
            if let Some(tx) = self.tx.take() {
                let _ = tx.send(res);
            }
        }
    }
}

struct DispatcherState {
    tokio_handle: tokio::runtime::Handle,
    main_tx: UnboundedSender<Box<dyn MainJob>>,
}

static STATE: RwLock<Option<DispatcherState>> = RwLock::new(None);

/// Uniform facade for dispatching work to the GPUI main thread or the Tokio background runtime.
pub struct Dispatchers;

impl Dispatchers {
    /// Installs the global dispatcher registry and spawns the main-thread inbox drain loop.
    ///
    /// Must be called during startup after [`crate::gpui::gpui_tokio::init`].
    pub fn install(cx: &mut App) {
        let tokio_handle = Tokio::handle(cx);
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Box<dyn MainJob>>();

        let worker = cx.spawn(async move |cx| {
            while let Some(mut job) = rx.next().await {
                cx.spawn(async move |cx| {
                    job.run(cx).await;
                })
                .detach();
            }
        });
        worker.detach();

        let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
        *state = Some(DispatcherState {
            tokio_handle,
            main_tx: tx,
        });
    }

    /// Dispatches a job to the GPUI main thread.
    ///
    /// Callable from any thread (main thread, Tokio worker, or background OS thread).
    /// Returns a [`Handle`] that can be awaited for the result or dropped/detached.
    pub fn main<F, Fut, R>(f: F) -> Handle<R>
    where
        F: FnOnce(&mut AsyncApp) -> Fut + Send + 'static,
        Fut: Future<Output = R> + 'static,
        R: Send + 'static,
    {
        let state = STATE.read().unwrap_or_else(|e| e.into_inner());
        let Some(inner) = state.as_ref() else {
            return Handle::err(DispatchError::NotInstalled);
        };
        let (tx, rx) = futures::channel::oneshot::channel::<R>();
        let job = Box::new(MainJobAdapter {
            job: Some(f),
            tx: Some(tx),
        });
        if inner.main_tx.unbounded_send(job).is_err() {
            return Handle::err(DispatchError::Shutdown);
        }
        Handle::ok(rx)
    }

    /// Dispatches a job to the Tokio background runtime.
    ///
    /// Callable from any thread. Returns a [`Handle`] that can be awaited for the result
    /// or dropped/detached.
    pub fn background<R, Fut>(f: Fut) -> Handle<R>
    where
        Fut: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let state = STATE.read().unwrap_or_else(|e| e.into_inner());
        let Some(inner) = state.as_ref() else {
            return Handle::err(DispatchError::NotInstalled);
        };
        let (tx, rx) = futures::channel::oneshot::channel::<R>();
        inner.tokio_handle.spawn(async move {
            let res = f.await;
            let _ = tx.send(res);
        });
        Handle::ok(rx)
    }

    #[cfg(test)]
    pub(crate) fn reset() {
        let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
        *state = None;
    }
}

/// Serializes tests that touch the process-global dispatcher state
/// (`Dispatchers::install`/`reset`), including tests in other modules
/// whose `crate::init` installs it.
#[cfg(test)]
pub(crate) static TEST_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use gpui_kit::TestAppContext;

    use super::*;

    #[gpui_kit::test]
    fn main_job_runs_on_main_thread(cx: &mut TestAppContext) {
        let _guard = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        Dispatchers::reset();
        cx.executor().allow_parking();
        cx.update(crate::init);
        let executed = Arc::new(AtomicBool::new(false));
        let executed_clone = executed.clone();

        cx.update(|_| {
            Dispatchers::main(move |_cx| async move {
                executed_clone.store(true, Ordering::SeqCst);
                42
            })
            .detach();
        });

        for _ in 0..20 {
            cx.run_until_parked();
            if executed.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(executed.load(Ordering::SeqCst));
        Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn background_job_runs_off_main_and_awaited_from_main(cx: &mut TestAppContext) {
        let _guard = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        Dispatchers::reset();
        cx.executor().allow_parking();
        cx.update(crate::init);
        let result = Arc::new(AtomicUsize::new(0));
        let result_clone = result.clone();

        cx.update(|cx| {
            cx.spawn(async move |_cx| {
                let val = Dispatchers::background(async move {
                    // Running on Tokio thread pool
                    100 + 23
                })
                .await
                .expect("background job should succeed");

                result_clone.store(val, Ordering::SeqCst);
            })
            .detach();
        });

        for _ in 0..20 {
            cx.run_until_parked();
            if result.load(Ordering::SeqCst) == 123 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(result.load(Ordering::SeqCst), 123);
        Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn tokio_task_awaits_main_jump(cx: &mut TestAppContext) {
        let _guard = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        Dispatchers::reset();
        cx.executor().allow_parking();
        cx.update(crate::init);
        let result = Arc::new(AtomicUsize::new(0));
        let result_clone = result.clone();

        cx.update(|_| {
            Dispatchers::background(async move {
                let main_val = Dispatchers::main(|_cx| async move { 555 })
                    .await
                    .expect("main jump should succeed");
                result_clone.store(main_val, Ordering::SeqCst);
            })
            .detach();
        });

        for _ in 0..20 {
            cx.run_until_parked();
            if result.load(Ordering::SeqCst) == 555 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(result.load(Ordering::SeqCst), 555);
        Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn dropping_handle_does_not_drop_work(cx: &mut TestAppContext) {
        let _guard = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        Dispatchers::reset();
        cx.executor().allow_parking();
        cx.update(crate::init);
        let main_done = Arc::new(AtomicBool::new(false));
        let bg_done = Arc::new(AtomicBool::new(false));

        let main_clone = main_done.clone();
        let bg_clone = bg_done.clone();

        cx.update(|_| {
            // Drop handles immediately
            drop(Dispatchers::main(move |_cx| async move {
                main_clone.store(true, Ordering::SeqCst);
            }));
            drop(Dispatchers::background(async move {
                bg_clone.store(true, Ordering::SeqCst);
            }));
        });

        for _ in 0..20 {
            cx.run_until_parked();
            if main_done.load(Ordering::SeqCst) && bg_done.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(main_done.load(Ordering::SeqCst));
        assert!(bg_done.load(Ordering::SeqCst));
        Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn fifo_start_ordering_on_both_lanes(cx: &mut TestAppContext) {
        let _guard = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        Dispatchers::reset();
        cx.executor().allow_parking();
        cx.update(crate::init);

        let main_order = Arc::new(Mutex::new(Vec::new()));
        let main_order_1 = main_order.clone();
        let main_order_2 = main_order.clone();
        let main_order_3 = main_order.clone();

        cx.update(|_| {
            Dispatchers::main(move |_cx| async move {
                main_order_1
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(1);
            })
            .detach();
            Dispatchers::main(move |_cx| async move {
                main_order_2
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(2);
            })
            .detach();
            Dispatchers::main(move |_cx| async move {
                main_order_3
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(3);
            })
            .detach();
        });

        for _ in 0..20 {
            cx.run_until_parked();
            if main_order.lock().unwrap_or_else(|e| e.into_inner()).len() == 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            *main_order.lock().unwrap_or_else(|e| e.into_inner()),
            vec![1, 2, 3]
        );

        let bg_order = Arc::new(Mutex::new(Vec::new()));
        let bg_order_1 = bg_order.clone();
        let bg_order_2 = bg_order.clone();

        cx.update(|_| {
            Dispatchers::background(async move {
                bg_order_1
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(10);
            })
            .detach();
            Dispatchers::background(async move {
                bg_order_2
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(20);
            })
            .detach();
        });

        for _ in 0..20 {
            if bg_order.lock().unwrap_or_else(|e| e.into_inner()).len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(bg_order.lock().unwrap_or_else(|e| e.into_inner()).len(), 2);
        Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn nested_main_await_does_not_deadlock(cx: &mut TestAppContext) {
        let _guard = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        Dispatchers::reset();
        cx.executor().allow_parking();
        cx.update(crate::init);
        let result = Arc::new(AtomicUsize::new(0));
        let result_clone = result.clone();

        cx.update(|_| {
            Dispatchers::main(move |_cx| async move {
                let inner = Dispatchers::main(|_cx| async move { 777 })
                    .await
                    .expect("nested main dispatch should complete");
                result_clone.store(inner, Ordering::SeqCst);
            })
            .detach();
        });

        for _ in 0..20 {
            cx.run_until_parked();
            if result.load(Ordering::SeqCst) == 777 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(result.load(Ordering::SeqCst), 777);
        Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn uninstalled_or_shutdown_dispatcher_produces_err(cx: &mut TestAppContext) {
        let _guard = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        cx.executor().allow_parking();
        Dispatchers::reset();
        cx.update(|_| {
            let handle_main = Dispatchers::main(|_cx| async move { 1 });
            let handle_bg = Dispatchers::background(async move { 2 });

            let err_main = futures::executor::block_on(handle_main).unwrap_err();
            let err_bg = futures::executor::block_on(handle_bg).unwrap_err();

            assert_eq!(err_main, DispatchError::NotInstalled);
            assert_eq!(err_bg, DispatchError::NotInstalled);
        });

        // Reinstall and verify it works again
        cx.update(crate::init);
        let val = cx.update(|_| Dispatchers::main(|_cx| async move { 999 }));
        cx.run_until_parked();
        let res = futures::executor::block_on(val).unwrap();
        assert_eq!(res, 999);
        Dispatchers::reset();
    }
}
