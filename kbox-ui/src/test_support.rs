//! Helpers shared by the crate's unit tests.

use std::future::Future as _;
use std::pin::pin;

/// Takes the output of a task the test has already run to completion, e.g.
/// an `open_window` request after `run_until_parked`.
///
/// Opening a window is asynchronous, and the obvious blocking helper is
/// broken in the gpui-kit version we pin, so this polls the task once
/// instead. A pending result means the test forgot to run the executor
/// first, so it panics rather than waits.
pub(crate) fn ready<T: 'static>(task: gpui_kit::Task<T>) -> T {
    let mut task = pin!(task);
    match task
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the task has not finished; run the executor first"),
    }
}
