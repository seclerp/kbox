use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::{
    ActiveTheme as _,
    dock::Panel,
    h_flex,
    list::ListItem,
    tree::{TreeEntry, TreeEvent, TreeItem, TreeState, tree},
};
use gpui_kit::*;

use crate::model::FileSystemModel;
use crate::{AppState, theme};
use kbox_core::fs::FileSystemNode;

/// The OUTPUTS panel: a live tree of the files the compiler wrote.
pub struct OutputsPanel {
    model: Entity<FileSystemModel>,
    tree_state: Entity<TreeState>,
    focus_handle: FocusHandle,
    collapsed: HashSet<PathBuf>,
    tracked_root: Option<PathBuf>,
    _subscriptions: Vec<Subscription>,
}

impl OutputsPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = AppState::global(cx).file_system.clone();
        let tree_state = cx.new(|cx| TreeState::new(cx));
        let focus_handle = cx.focus_handle();

        let mut subscriptions = Vec::new();
        // Every rescan rewrites the rows; expand/collapse state survives it.
        subscriptions.push(cx.observe(&model, |this, model, cx| {
            this.sync_tree(&model, cx);
            // The dock can reuse this panel's rendered element between
            // frames, which drops the FileSystemModel/TreeState entities
            // out of the window's tracked set. Notify the panel itself so
            // the window is reliably marked dirty and a frame is scheduled.
            cx.notify();
        }));
        // The tree owns expansion; mirror it so the next rescan can restore it.
        subscriptions.push(cx.subscribe_in(
            &tree_state,
            window,
            |this, _, event: &TreeEvent, _, _| {
                let path = PathBuf::from(id_of(event).as_str());
                match event {
                    TreeEvent::Expanded(_) => {
                        this.collapsed.remove(&path);
                    }
                    TreeEvent::Collapsed(_) => {
                        this.collapsed.insert(path);
                    }
                }
            },
        ));

        let mut this = Self {
            model,
            tree_state,
            focus_handle,
            collapsed: HashSet::new(),
            tracked_root: None,
            _subscriptions: subscriptions,
        };
        // Show a tree that exists already when the panel itself is rebuilt.
        let model = this.model.clone();
        this.sync_tree(&model, cx);
        this
    }

    /// Rebuilds the tree rows from the model's current scan.
    fn sync_tree(&mut self, model: &Entity<FileSystemModel>, cx: &mut Context<Self>) {
        let model = model.read(cx);
        let root = model.root().map(Path::to_path_buf);
        if root != self.tracked_root {
            // Fresh output dir → fully expanded tree.
            self.collapsed.clear();
            self.tracked_root = root;
        }
        let items = match model.tree() {
            Some(FileSystemNode::Folder { children, .. }) => children
                .iter()
                .map(|child| to_item(child, &self.collapsed))
                .collect(),
            _ => Vec::new(),
        };
        self.tree_state
            .update(cx, |tree_state, cx| tree_state.set_items(items, cx));
    }
}

/// The id of the entry an expansion event is about.
fn id_of(event: &TreeEvent) -> &SharedString {
    match event {
        TreeEvent::Expanded(id) | TreeEvent::Collapsed(id) => id,
    }
}

/// Converts one scan node into a tree row, restoring its expand/collapse state.
fn to_item(node: &FileSystemNode, collapsed: &HashSet<PathBuf>) -> TreeItem {
    let item = TreeItem::new(
        node.path().to_string_lossy().into_owned(),
        node.name().to_string(),
    );
    if let FileSystemNode::Folder { children, path, .. } = node {
        item.children(children.iter().map(|child| to_item(child, collapsed)))
            .expanded(!collapsed.contains(path))
    } else {
        item
    }
}

/// Left padding of a row by depth (§2.5 `indent.tree`): 8 / 20 / 34 / 48 px,
/// then +14 px per level.
fn row_indent(depth: usize) -> Pixels {
    match depth {
        0 => px(8.),
        depth => px(6. + 14. * depth as f32),
    }
}

/// One tree row (§5.5): a chevron slot, folders at weight 600, files at 400.
fn render_row(
    ix: usize,
    entry: &TreeEntry,
    selected: bool,
    _: &mut Window,
    cx: &mut App,
) -> ListItem {
    let theme = cx.theme();
    let folder = entry.is_folder();
    let chevron = match (folder, entry.is_expanded()) {
        (true, true) => ">",
        (true, false) => ">",
        (false, _) => "",
    };

    let label = entry.item().label.clone();
    ListItem::new(ix)
        .accessibility_label(label.clone())
        .selected(selected)
        .py_0()
        .pl(row_indent(entry.depth()))
        .pr(px(8.))
        .text_size(theme.font_size)
        .line_height(relative(theme::CODE_LINE_HEIGHT))
        .child(
            h_flex()
                .gap_1()
                .child(
                    div()
                        .min_w(px(12.))
                        .text_color(theme.muted_foreground)
                        .child(chevron),
                )
                .child(
                    div()
                        .font_weight(if folder {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .child(label),
                ),
        )
}

impl EventEmitter<PanelEvent> for OutputsPanel {}

impl Focusable for OutputsPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for OutputsPanel {
    fn panel_name(&self) -> &'static str {
        "OutputsPanel"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for OutputsPanel {
    fn title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle(cx).contains_focused(window, cx);
        div()
            .text_color(theme::panel_title_color(focused, cx))
            .child("OUTPUTS")
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for OutputsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The scan root itself stays hidden; only what the compiler produced shows.
        let has_output = self.model.read(cx).tree().is_some_and(
            |tree| !matches!(tree, FileSystemNode::Folder { children, .. } if children.is_empty()),
        );

        let body = if has_output {
            tree(&self.tree_state, render_row).into_any_element()
        } else {
            // §5.3: an empty panel body is a single centered dim line.
            let theme = cx.theme();
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .text_size(theme.font_size)
                .child("⌘S to run")
                .into_any_element()
        };

        div()
            .id("outputs")
            .track_focus(&self.focus_handle)
            // Focus follows clicks like in the editor panels, so the title's
            // focused coloring (§5.3) reflects where the user is working.
            .on_click({
                let focus_handle = self.focus_handle.clone();
                move |_, window, cx| focus_handle.focus(window, cx)
            })
            .size_full()
            .flex()
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*` here: it would re-import gpui's `test` attribute
    // macro (via the `gpui_kit::*` glob in this file) over the built-in one.
    use super::to_item;
    use gpui_kit::component::tree::TreeItem;
    use kbox_core::fs::FileSystemNode;
    use std::collections::HashSet;
    use std::path::PathBuf;

    /// Expands a tree item into its (id, expanded) pairs, depth-first.
    fn flattened(item: &TreeItem) -> Vec<(String, bool)> {
        let mut result = vec![(item.id.to_string(), item.is_expanded())];
        for child in &item.children {
            result.extend(flattened(child));
        }
        result
    }

    fn node(path: &str, children: Vec<FileSystemNode>) -> FileSystemNode {
        let path = PathBuf::from(path);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        FileSystemNode::Folder {
            name,
            path,
            children,
        }
    }

    #[test]
    fn to_item_maps_paths_ids_and_expansion() {
        let file = FileSystemNode::File {
            name: "main.mjs".into(),
            path: "/out/js/main.mjs".into(),
        };
        let js = node("/out/js", vec![file]);
        let out = node("/out", vec![js]);

        let item = to_item(&out, &HashSet::new());
        assert_eq!(
            flattened(&item),
            vec![
                ("/out".into(), true),
                ("/out/js".into(), true),
                ("/out/js/main.mjs".into(), false),
            ]
        );

        // A collapsed path collapses only that folder; its children stay
        // attached for when it is expanded again.
        let mut collapsed = HashSet::new();
        collapsed.insert(PathBuf::from("/out/js"));
        let item = to_item(&out, &collapsed);
        assert_eq!(
            flattened(&item),
            vec![
                ("/out".into(), true),
                ("/out/js".into(), false),
                ("/out/js/main.mjs".into(), false),
            ]
        );
    }
}
