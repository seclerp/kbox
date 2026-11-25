use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use futures::future::{Either, select};
use gpui_kit::{Context, Task};
use kbox_core::fs::{FileSystemNode, scan};
use notify::{RecursiveMode, Watcher};

/// Quiet period after the last filesystem event before a rescan.
///
/// 200 ms coalesces the bursty writes of a compile (artifact generation can
/// produce thousands of notify events) into a single scan, without the tree
/// feeling laggy. Raising it delays tree updates; lowering it wastes scans
/// re-reading a directory that is still changing.
const DEBOUNCE: Duration = Duration::from_millis(200);

pub struct FileSystemModel {
    root_dir: Option<PathBuf>,
    tree: Option<FileSystemNode>,
    /// The platform watcher and its debounce pump, created together on the
    /// first [`Self::set_root`]. Until a root exists there is nothing to
    /// watch, and an eager watcher would give every gpui test that builds
    /// an [`crate::AppState`] a real OS thread — whose teardown wake fails
    /// the deterministic test scheduler on Linux (inotify drops the watcher
    /// callback on its own thread; FSEvents on macOS does not).
    watch: Option<(notify::RecommendedWatcher, Task<()>)>,
}

impl FileSystemModel {
    /// Creates the model, idle until [`Self::set_root`] points it at a directory.
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            root_dir: None,
            tree: None,
            watch: None,
        }
    }

    /// Creates the watcher and its debounce pump, wired by a channel.
    fn watch_pipeline(cx: &mut Context<Self>) -> (notify::RecommendedWatcher, Task<()>) {
        // Bounded and small: while the pump waits out the debounce, ticks pile
        // up here. Dropping them is fine — any retained tick triggers the
        // same single rescan.
        let (tx, rx) = async_channel::bounded::<()>(64);

        let pump = cx.spawn(async move |entity, cx| {
            while rx.recv().await.is_ok() {
                // Wait out the burst: restart the timer on every tick and
                // rescan only after DEBOUNCE passes with no new events.
                loop {
                    let tick = rx.recv();
                    let quiet = cx.background_executor().timer(DEBOUNCE);
                    match select(pin!(quiet), pin!(tick)).await {
                        Either::Left(_) => break,
                        Either::Right((Ok(()), _)) => continue,
                        // Channel closed: the model, and with it the watcher, is gone.
                        Either::Right((Err(_), _)) => return,
                    }
                }
                if entity.update(cx, |model, cx| model.rescan(cx)).is_err() {
                    return;
                }
            }
        });

        // The callback owns the only sender: when the model (and with it the
        // watcher) is dropped, the channel closes and the pump exits.
        let watcher = notify::recommended_watcher(move |_| {
            // The watcher thread only signals; the pump debounces.
            let _ = tx.try_send(());
        })
        .expect("notify creates a platform watcher");

        (watcher, pump)
    }

    /// Points the model at `dir`, rescans it, and keeps it in sync from here on.
    pub fn set_root(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if self.root_dir.as_deref() == Some(dir.as_path()) {
            self.rescan(cx);
            return;
        }
        let watcher = &mut self.watch.get_or_insert_with(|| Self::watch_pipeline(cx)).0;
        if let Some(previous) = &self.root_dir {
            let _ = watcher.unwatch(previous);
        }
        if let Err(error) = watcher.watch(&dir, RecursiveMode::Recursive) {
            log::warn!("failed to watch {}: {error}", dir.display());
        }
        self.root_dir = Some(dir);
        self.rescan(cx);
    }

    pub fn root(&self) -> Option<&Path> {
        self.root_dir.as_deref()
    }

    pub fn tree(&self) -> Option<&FileSystemNode> {
        self.tree.as_ref()
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let fresh = self.root_dir.as_deref().and_then(scan);
        if fresh != self.tree {
            self.tree = fresh;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::time::Instant;
    use tempfile::tempdir;

    /// Sorted direct-child names of a folder node (empty for files).
    fn child_names(node: &FileSystemNode) -> Vec<String> {
        match node {
            FileSystemNode::Folder { children, .. } => children
                .iter()
                .map(|child| child.name().to_string())
                .collect(),
            FileSystemNode::File { .. } => Vec::new(),
        }
    }

    #[gpui_kit::test]
    fn set_root_scans_immediately(cx: &mut TestAppContext) {
        // The watcher thread may post events at any time; this is real I/O.
        cx.executor().allow_parking();

        let dir = tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.js"), "").expect("write a.js");

        let model = cx.update(|cx| cx.new(FileSystemModel::new));
        cx.update(|cx| {
            model.update(cx, |model, cx| model.set_root(dir.path().to_path_buf(), cx));
        });

        let names = cx.update(|cx| {
            model
                .read(cx)
                .tree()
                .map(child_names)
                .expect("tree is scanned")
        });
        assert_eq!(names, vec!["a.js"]);
    }

    #[gpui_kit::test]
    fn watcher_events_rescan_after_debounce(cx: &mut TestAppContext) {
        // Real watcher, real filesystem: ticks arrive from the notify thread,
        // so this test mixes non-deterministic I/O with the scheduler.
        cx.executor().allow_parking();

        let dir = tempdir().expect("tempdir");
        let model = cx.update(|cx| cx.new(FileSystemModel::new));
        cx.update(|cx| {
            model.update(cx, |model, cx| model.set_root(dir.path().to_path_buf(), cx));
        });

        std::fs::write(dir.path().join("late.js"), "").expect("write late.js");

        // Tick delivery is real time; the debounce runs on the scheduler's
        // fake clock. Let real time deliver the tick, then advance past
        // DEBOUNCE and drain, until the rescan shows the file.
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            std::thread::sleep(Duration::from_millis(25));
            cx.executor().advance_clock(DEBOUNCE);
            cx.run_until_parked();
            let names = cx.update(|cx| model.read(cx).tree().map(child_names).unwrap_or_default());
            if names.iter().any(|name| name == "late.js") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "watcher did not trigger a rescan in time; tree: {names:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn set_root_to_a_new_dir_swaps_the_tree(cx: &mut TestAppContext) {
        // Real watcher, real filesystem: ticks arrive from the notify thread.
        cx.executor().allow_parking();

        let first = tempdir().expect("first tempdir");
        let second = tempdir().expect("second tempdir");
        std::fs::write(first.path().join("first.txt"), "").expect("write first");
        std::fs::write(second.path().join("second.txt"), "").expect("write second");

        let model = cx.update(|cx| cx.new(FileSystemModel::new));
        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.set_root(first.path().to_path_buf(), cx)
            });
            model.update(cx, |model, cx| {
                model.set_root(second.path().to_path_buf(), cx)
            });
        });

        let (root, names) = cx.update(|cx| {
            let model = model.read(cx);
            (
                model.root().map(Path::to_path_buf),
                model.tree().map(child_names).expect("tree is scanned"),
            )
        });
        assert_eq!(root, Some(second.path().to_path_buf()));
        assert_eq!(names, vec!["second.txt"]);

        // A change in the abandoned dir must not leak into the new tree:
        // if the old watch survived, its tick would fire the debounce and
        // rescan the abandoned dir into the model.
        std::fs::write(first.path().join("leaked.txt"), "").expect("write leaked");
        std::thread::sleep(Duration::from_millis(50));
        cx.executor().advance_clock(DEBOUNCE * 2);
        cx.run_until_parked();
        let names = cx.update(|cx| {
            model
                .read(cx)
                .tree()
                .map(child_names)
                .expect("tree is scanned")
        });
        assert_eq!(names, vec!["second.txt"]);
    }
}
