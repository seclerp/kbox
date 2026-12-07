use gpui_kit::{App, AppContext as _, Entity, Global};
use std::path::PathBuf;

use crate::model::CompilerModel;
use crate::model::FileSystemModel;
use crate::model::OpenDocumentsModel;
use crate::model::log::LogModel;

pub struct AppState {
    pub logs: Entity<LogModel>,
    pub file_system: Entity<FileSystemModel>,
    pub open_documents: Entity<OpenDocumentsModel>,
    pub compiler: Entity<CompilerModel>,
}

impl Global for AppState {}

impl AppState {
    pub fn init(kotlinc_sources: Option<PathBuf>, cx: &mut App) {
        let logs = cx.new(|_| LogModel::new());
        let file_system = cx.new(FileSystemModel::new);
        let open_documents = cx.new(|_| OpenDocumentsModel::new());
        let compiler = cx.new(|cx| CompilerModel::new(kotlinc_sources, cx));
        cx.set_global(Self {
            logs,
            file_system,
            open_documents,
            compiler,
        });
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}
