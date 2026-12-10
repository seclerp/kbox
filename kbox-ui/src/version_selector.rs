use gpui_kit::assets::IconName as CatalogIcon;
use gpui_kit::base::{Disableable as _, v_flex};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    popover::Popover,
    progress::Progress,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kbox_compilers::DownloadProgress;
use kbox_core::{CompilerId, KotlinVersion};

use crate::AppState;
use crate::model::CompilerModel;
use crate::model::compiler_catalog::{
    CatalogEntry, CompilerCatalogModel, EntryStatus, display_name,
};
use crate::model::session::SessionState;

/// Side of the square row buttons (download, cancel, delete); their icons take three quarters of it.
const ROW_BUTTON_SIZE: Pixels = px(24.);

/// One width for every download bar; it still fits beside the longest pre-release label.
const PROGRESS_BAR_WIDTH: Pixels = px(64.);

/// The toolbar dropdown that picks the active compiler and downloads releases.
pub struct CompilerSelector {
    catalog: Entity<CompilerCatalogModel>,
    compiler: Entity<CompilerModel>,
    filter: Entity<InputState>,
    open: bool,
    _subscriptions: Vec<Subscription>,
}

impl CompilerSelector {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let catalog = AppState::global(cx).catalog.clone();
        let compiler = AppState::global(cx).compiler.clone();
        let session = AppState::global(cx).session.clone();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter versions"));

        let subscriptions = vec![
            cx.observe(&catalog, |_, _, cx| cx.notify()),
            cx.observe(&compiler, |_, _, cx| cx.notify()),
            cx.observe(&session, |this, session, cx| {
                if session.read(cx).state() != SessionState::Idle {
                    this.open = false;
                }
                cx.notify();
            }),
            cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];

        Self {
            catalog,
            compiler,
            filter,
            open: false,
            _subscriptions: subscriptions,
        }
    }

    /// Makes an installed entry the active compiler and closes the popup.
    fn select(&mut self, id: CompilerId, cx: &mut Context<Self>) {
        AppState::select_compiler(id, cx);
        self.open = false;
        cx.notify();
    }

    /// The borderless toolbar button: the active compiler's name and a chevron.
    fn trigger(&self, cx: &App) -> Button {
        let label = trigger_label(self.compiler.read(cx).selected_version());
        Button::new("compiler-selector-trigger")
            .ghost()
            .rounded(px(6.))
            .h(px(28.))
            .accessibility_label(label.clone())
            .child(self.trigger_text(label, cx))
            .dropdown_caret(true)
            .tooltip("Kotlin compiler")
            .disabled(AppState::global(cx).session.read(cx).state() != SessionState::Idle)
    }

    /// The trigger text at the root font size; a button `label` would use the smaller button size.
    fn trigger_text(&self, label: SharedString, cx: &App) -> impl IntoElement + use<> {
        div()
            .min_w_0()
            .text_ellipsis()
            .text_size(cx.theme().font_size)
            .child(label)
    }

    /// The popover content: the filter field above the version list.
    fn popup(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let query = self.filter.read(cx).value();
        let entries = filter_entries(&self.catalog.read(cx).entries(), &query);
        let selected = self.compiler.read(cx).selected_version().cloned();
        let body = if entries.is_empty() {
            self.empty_state(cx).into_any_element()
        } else {
            self.version_list(entries, selected.as_ref(), cx)
                .into_any_element()
        };
        v_flex()
            .gap_2()
            .w(px(320.))
            .text_size(cx.theme().font_size)
            .child(self.filter_input(cx))
            .child(body)
    }

    /// The input sizes its own text, so it takes the root font size explicitly.
    fn filter_input(&self, cx: &App) -> impl IntoElement + use<> {
        Input::new(&self.filter)
            .small()
            .text_size(cx.theme().font_size)
    }

    /// Scrollable rows, one per catalog entry.
    fn version_list(
        &self,
        entries: Vec<CatalogEntry>,
        selected: Option<&CompilerId>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows: Vec<AnyElement> = entries
            .into_iter()
            .map(|entry| {
                let active = selected == Some(&entry.id);
                self.version_row(entry, active, cx).into_any_element()
            })
            .collect();
        v_flex()
            .id("compiler-versions")
            .max_h(px(320.))
            .overflow_y_scroll()
            .gap_0p5()
            .children(rows)
    }

    /// One version: check mark, label and badge, then the status-specific controls.
    fn version_row(
        &self,
        entry: CatalogEntry,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let hover_bg = theme.list_hover;
        let muted = theme.muted_foreground;
        let radius = theme.radius;
        let installed = entry.status == EntryStatus::Installed;
        let version = match &entry.id {
            CompilerId::Release(version) => Some(version.clone()),
            CompilerId::Local => None,
        };

        let row = h_flex()
            .id(SharedString::from(format!("compiler-row-{}", entry.id)))
            .w_full()
            .min_h(ROW_BUTTON_SIZE)
            .gap_2()
            .px_2()
            .py_1()
            .rounded(radius)
            .child(self.check_mark(active))
            .child(self.version_label(entry.label.clone()))
            .when(entry.prerelease, |row| row.child(self.prerelease_badge(cx)));

        let row = match (entry.status, version) {
            (EntryStatus::NotInstalled, Some(version)) => row
                .text_color(muted)
                .child(div().flex_1())
                .child(self.download_button(version)),
            (EntryStatus::Downloading(progress), Some(version)) => row
                .text_color(muted)
                .child(self.download_progress(&version, progress))
                .child(self.cancel_button(version)),
            (EntryStatus::Installed, Some(version)) => {
                row.child(div().flex_1()).child(self.delete_button(version))
            }
            _ => row.child(div().flex_1()),
        };

        let id = entry.id;
        row.when(installed, |row| {
            row.cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.select(id.clone(), cx)),
                )
        })
    }

    /// Fixed-width slot so labels line up whether or not the row is active.
    fn check_mark(&self, active: bool) -> impl IntoElement + use<> {
        div().flex_none().w(px(14.)).when(active, |slot| {
            slot.child(Icon::new(IconName::Check).xsmall())
        })
    }

    /// Shortened with an ellipsis rather than pushing the row controls out when space is short.
    fn version_label(&self, label: SharedString) -> impl IntoElement + use<> {
        div().min_w_0().text_ellipsis().child(label)
    }

    fn prerelease_badge(&self, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        div()
            .flex_none()
            .px_1()
            .rounded(px(4.))
            .border_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child("pre")
    }

    fn download_button(&self, version: KotlinVersion) -> impl IntoElement + use<> {
        let catalog = self.catalog.clone();
        row_icon_button(
            format!("download-{version}"),
            CatalogIcon::Download,
            format!("Download Kotlin {version}"),
        )
        .on_click(move |_, _, cx| {
            catalog.update(cx, |catalog, cx| {
                catalog.start_download(version.clone(), cx)
            });
        })
    }

    fn cancel_button(&self, version: KotlinVersion) -> impl IntoElement + use<> {
        let catalog = self.catalog.clone();
        row_icon_button(
            format!("cancel-{version}"),
            IconName::Close,
            "Cancel download",
        )
        .on_click(move |_, _, cx| {
            catalog.update(cx, |catalog, cx| catalog.cancel_download(&version, cx));
        })
    }

    /// Deletes an installed release right away; the click does not select the row behind it.
    fn delete_button(&self, version: KotlinVersion) -> impl IntoElement + use<> {
        row_icon_button(
            format!("delete-{version}"),
            CatalogIcon::Trash,
            format!("Delete Kotlin {version}"),
        )
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            AppState::delete_compiler(version.clone(), cx);
        })
    }

    /// Determinate while the size is known, indeterminate otherwise. Fixed width, right-aligned
    /// next to the cancel button, so every bar lines up.
    fn download_progress(
        &self,
        version: &KotlinVersion,
        progress: DownloadProgress,
    ) -> impl IntoElement + use<> {
        let percent = progress_percent(progress);
        div().flex_none().ml_auto().w(PROGRESS_BAR_WIDTH).child(
            Progress::new(SharedString::from(format!("download-progress-{version}")))
                .xsmall()
                .loading(percent.is_none())
                .value(percent.unwrap_or_default()),
        )
    }

    fn empty_state(&self, cx: &App) -> impl IntoElement + use<> {
        div()
            .py_2()
            .text_color(cx.theme().muted_foreground)
            .child("No matching versions")
    }
}

impl Render for CompilerSelector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus_handle = self.filter.read(cx).focus_handle(cx);
        let popup = if self.open {
            Some(self.popup(cx))
        } else {
            None
        };
        let on_open_change = cx.listener(|this, open: &bool, _, cx| {
            this.open = *open;
            if *open {
                // Catches compilers removed from disk outside kbox.
                AppState::refresh_compilers(cx).detach();
            }
            cx.notify();
        });
        Popover::new("compiler-selector")
            .trigger(self.trigger(cx))
            .open(self.open)
            .on_open_change(on_open_change)
            .track_focus(&focus_handle)
            .children(popup)
    }
}

/// Shared styling of the download, cancel and delete buttons in a version row.
fn row_icon_button(
    id: impl Into<SharedString>,
    icon: impl Into<Icon>,
    tooltip: impl Into<SharedString>,
) -> Button {
    Button::new(id.into())
        .ghost()
        .with_size(ROW_BUTTON_SIZE)
        .icon(icon)
        .tooltip(tooltip)
}

/// The trigger text: `Local sources`, `Kotlin 2.2.0` or `No compiler`.
fn trigger_label(selected: Option<&CompilerId>) -> SharedString {
    match selected {
        None => "No compiler".into(),
        Some(id) => display_name(id),
    }
}

/// Keeps the entries whose label contains `query`, ignoring case. An empty query keeps all.
pub(crate) fn filter_entries(entries: &[CatalogEntry], query: &str) -> Vec<CatalogEntry> {
    let query = query.trim().to_lowercase();
    entries
        .iter()
        .filter(|entry| query.is_empty() || entry.label.to_lowercase().contains(&query))
        .cloned()
        .collect()
}

/// Download progress in percent, or `None` while the total size is unknown.
fn progress_percent(progress: DownloadProgress) -> Option<f32> {
    match progress.total {
        Some(total) if total > 0 => {
            Some((progress.downloaded as f64 / total as f64 * 100.).min(100.) as f32)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompilerSelector, PROGRESS_BAR_WIDTH, filter_entries, progress_percent, trigger_label,
    };
    use crate::AppState;
    use crate::model::compiler_catalog::{CatalogEntry, EntryStatus};
    use crate::test_support::{
        init_app_state_in, init_app_state_with_releases, install_fake_release, ready,
    };
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, SharedString, TestAppContext, WindowOptions};
    use kbox_compilers::{DownloadProgress, RemoteRelease};
    use kbox_core::{CompilerId, KotlinVersion};

    #[gpui_kit::test]
    fn open_popup_renders_focuses_the_filter_and_filters_rows(cx: &mut TestAppContext) {
        let store = tempfile::tempdir().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        cx.update(|cx| {
            crate::init(cx);
            init_app_state_in(
                Some("/sources/kotlin".into()),
                store.path().to_path_buf(),
                cx,
            );
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| CompilerSelector::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, selector) = ready(opening).expect("open test window");

        cx.update_window(window, |_, window, cx| {
            selector.update(cx, |selector, cx| {
                selector.open = true;
                cx.notify();
            });
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .expect("window is still open");
        cx.run_until_parked();

        let filter_focused = cx
            .update_window(window, |_, window, cx| {
                let filter = selector.read(cx).filter.clone();
                filter.read(cx).focus_handle(cx).is_focused(window)
            })
            .expect("window is still open");
        assert!(
            filter_focused,
            "the filter takes focus when the popup opens"
        );

        cx.update_window(window, |_, window, cx| {
            selector.update(cx, |selector, cx| {
                selector
                    .filter
                    .update(cx, |input, cx| input.set_value("1.9", window, cx));
                cx.notify();
            });
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .expect("window is still open");
        cx.run_until_parked();

        cx.update(|cx| {
            let selector = selector.read(cx);
            assert!(selector.open);
            let query = selector.filter.read(cx).value();
            let entries = selector.catalog.read(cx).entries();
            assert_eq!(entries.len(), 2, "local sources and the installed release");
            assert!(filter_entries(&entries, &query).is_empty());
        });
    }

    #[gpui_kit::test]
    fn delete_button_removes_the_release_without_selecting_its_row(cx: &mut TestAppContext) {
        let store = tempfile::tempdir().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.1.0");
        cx.update(|cx| {
            crate::init(cx);
            init_app_state_in(None, store.path().to_path_buf(), cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| CompilerSelector::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, selector) = ready(opening).expect("open test window");

        cx.update_window(window, |_, window, cx| {
            selector.update(cx, |selector, cx| {
                selector.open = true;
                cx.notify();
            });
            window.render_frame(cx);
            window.click("delete-2.2.0", cx);
        })
        .expect("window is still open");
        cx.run_until_parked();

        assert!(!store.path().join("release-2.2.0").exists());
        cx.update(|cx| {
            assert!(selector.read(cx).open, "deleting does not select and close");
            let selected = AppState::global(cx)
                .compiler
                .read(cx)
                .selected_version()
                .cloned();
            let fallback = KotlinVersion::parse("2.1.0").expect("valid version");
            assert_eq!(selected, Some(CompilerId::Release(fallback)));
        });
    }

    /// The bars line up and have one width, whatever the label and badge before them.
    #[gpui_kit::test]
    fn download_progress_bars_have_one_width(cx: &mut TestAppContext) {
        let store = tempfile::tempdir().expect("tempdir");
        let versions = ["2.2.20-Beta2", "2.3.21"];
        let releases = versions
            .iter()
            .map(|version| RemoteRelease {
                version: KotlinVersion::parse(version).expect("valid version"),
                prerelease: version.contains('-'),
                zip_url: format!("https://example.invalid/{version}.zip"),
                sha256_url: None,
                size: Some(1_000),
            })
            .collect();
        cx.update(|cx| {
            crate::init(cx);
            init_app_state_with_releases(releases, store.path().to_path_buf(), cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| CompilerSelector::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, selector) = ready(opening).expect("open test window");

        // One update, so the downloads are still running while the frame is measured.
        let [long, short] = cx
            .update_window(window, |_, window, cx| {
                let catalog = AppState::global(cx).catalog.clone();
                catalog.update(cx, |catalog, cx| {
                    for version in versions {
                        let version = KotlinVersion::parse(version).expect("valid version");
                        catalog.start_download(version, cx);
                    }
                });
                selector.update(cx, |selector, cx| {
                    selector.open = true;
                    cx.notify();
                });
                window.render_frame(cx);
                versions.map(|version| {
                    let bar =
                        window.find(SharedString::from(format!("download-progress-{version}")));
                    let cancel = window.find(SharedString::from(format!("cancel-{version}")));
                    (bar.bounds(), cancel.bounds())
                })
            })
            .expect("window is still open");
        cx.run_until_parked();

        let ((long_bar, long_cancel), (short_bar, short_cancel)) = (long, short);
        assert_eq!(
            long_bar.size.width, short_bar.size.width,
            "{long_bar:?} vs {short_bar:?}"
        );
        assert_eq!(short_bar.size.width, PROGRESS_BAR_WIDTH);
        assert_eq!(long_bar.right(), short_bar.right(), "the bars line up");
        assert_eq!(
            long_cancel.right(),
            short_cancel.right(),
            "no row overflows"
        );
        assert!(long_bar.right() <= long_cancel.left());
    }

    fn entry(label: &str) -> CatalogEntry {
        let id = match label.strip_prefix("Kotlin ") {
            Some(version) => {
                CompilerId::Release(KotlinVersion::parse(version).expect("valid version"))
            }
            None => CompilerId::Local,
        };
        CatalogEntry {
            id,
            label: label.to_string().into(),
            prerelease: false,
            status: EntryStatus::Installed,
        }
    }

    fn labels(entries: &[CatalogEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| entry.label.to_string())
            .collect()
    }

    fn sample() -> Vec<CatalogEntry> {
        vec![
            entry("Local sources"),
            entry("Kotlin 2.2.20"),
            entry("Kotlin 2.2.0-RC2"),
            entry("Kotlin 2.1.0"),
        ]
    }

    #[test]
    fn empty_or_blank_query_keeps_every_entry() {
        assert_eq!(filter_entries(&sample(), "").len(), 4);
        assert_eq!(filter_entries(&sample(), "   ").len(), 4);
    }

    #[test]
    fn query_matches_case_insensitive_substrings() {
        assert_eq!(
            labels(&filter_entries(&sample(), "2.2")),
            vec!["Kotlin 2.2.20", "Kotlin 2.2.0-RC2"]
        );
        assert_eq!(
            labels(&filter_entries(&sample(), "-rc")),
            vec!["Kotlin 2.2.0-RC2"]
        );
        assert_eq!(
            labels(&filter_entries(&sample(), "LOCAL")),
            vec!["Local sources"]
        );
    }

    #[test]
    fn query_without_matches_yields_no_entries() {
        assert!(filter_entries(&sample(), "1.9").is_empty());
    }

    #[test]
    fn trigger_label_names_the_selected_compiler() {
        assert_eq!(trigger_label(None).as_ref(), "No compiler");
        assert_eq!(
            trigger_label(Some(&CompilerId::Local)).as_ref(),
            "Local sources"
        );
        let release = CompilerId::Release(KotlinVersion::parse("2.2.0").expect("valid version"));
        assert_eq!(trigger_label(Some(&release)).as_ref(), "Kotlin 2.2.0");
    }

    #[test]
    fn progress_percent_is_known_only_with_a_total_size() {
        let progress = |downloaded, total| DownloadProgress { downloaded, total };
        assert_eq!(progress_percent(progress(50, Some(200))), Some(25.));
        assert_eq!(progress_percent(progress(300, Some(200))), Some(100.));
        assert_eq!(progress_percent(progress(50, None)), None);
        assert_eq!(progress_percent(progress(0, Some(0))), None);
    }
}
