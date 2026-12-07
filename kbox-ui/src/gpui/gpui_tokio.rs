//! Tokio bridge for GPUI (Kit) - owns a Tokio runtime as a GPUI global and hands out its handle.
//!
//! Based on code from Zed Industries:
//! https://github.com/zed-industries/zed/blob/af6385a29355dd2859e9751ebd76e418dd6a249a/crates/gpui_tokio/src/gpui_tokio.rs
//!
//! and on the packaged version from https://github.com/AprilNEA/gpui-tokio-bridge/blob/master/src/lib.rs

use gpui_kit::{App, Global};

/// Initializes the Tokio wrapper using a new Tokio runtime with 2 worker threads.
pub fn init(cx: &mut App) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio");

    cx.set_global(GlobalTokio { runtime });
}

struct GlobalTokio {
    runtime: tokio::runtime::Runtime,
}

impl Global for GlobalTokio {}

pub struct Tokio;

impl Tokio {
    /// Returns a Handle created from a configured Tokio runtime
    pub fn handle(cx: &mut App) -> tokio::runtime::Handle {
        cx.global::<GlobalTokio>().runtime.handle().clone()
    }
}
