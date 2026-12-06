use gpui_kit::{App, AppContext as _, Entity, Global};
use kbox_daemon_client::service::DaemonService;
use std::path::PathBuf;

use crate::DaemonModel;
use crate::model::FileSystemModel;
use crate::model::OpenDocumentsModel;
use crate::model::log::LogModel;
use crate::model::lsp::ArgsLspStore;

pub struct AppState {
    pub daemon: Entity<DaemonModel>,
    pub logs: Entity<LogModel>,
    pub file_system: Entity<FileSystemModel>,
    pub open_documents: Entity<OpenDocumentsModel>,
    pub kotlinc_sources: Option<PathBuf>,
    pub kotlinc_args_lsp: Entity<ArgsLspStore>,
}

impl Global for AppState {}

impl AppState {
    pub fn init(service: DaemonService, kotlinc_sources: Option<PathBuf>, cx: &mut App) {
        let daemon = cx.new(|cx| DaemonModel::new(service.clone(), cx));
        let logs = cx.new(|_| LogModel::new());
        let file_system = cx.new(FileSystemModel::new);
        let open_documents = cx.new(|_| OpenDocumentsModel::new());
        let kotlinc_args_lsp = cx.new(|cx| ArgsLspStore::new(service, kotlinc_sources.clone(), cx));
        cx.set_global(Self {
            daemon,
            logs,
            file_system,
            open_documents,
            kotlinc_sources,
            kotlinc_args_lsp,
        });
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}
