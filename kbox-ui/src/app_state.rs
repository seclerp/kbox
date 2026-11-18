use gpui_kit::{App, AppContext as _, Entity, Global};
use kbox_daemon_client::service::DaemonService;
use std::path::PathBuf;

use crate::DaemonModel;
use crate::model::FileSystemModel;
use crate::model::log::LogModel;

pub struct AppState {
    pub daemon: Entity<DaemonModel>,
    pub logs: Entity<LogModel>,
    pub file_system: Entity<FileSystemModel>,
    pub kotlinc_sources: Option<PathBuf>,
}

impl Global for AppState {}

impl AppState {
    pub fn init(service: DaemonService, kotlinc_sources: Option<PathBuf>, cx: &mut App) {
        let daemon = cx.new(|cx| DaemonModel::new(service, cx));
        let logs = cx.new(|_| LogModel::new());
        let file_system = cx.new(|cx| FileSystemModel::new(cx));
        cx.set_global(Self {
            daemon,
            logs,
            file_system,
            kotlinc_sources,
        });
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}
