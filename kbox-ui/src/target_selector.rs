use gpui_kit::base::{Disableable as _, TestSupportExt as _, v_flex};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    popover::Popover,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kbox_core::CompilerTarget;

use crate::AppState;
use crate::model::CompilerModel;
use crate::model::session::SessionState;

/// The targets the selector offers, in menu order. Grows as kbox learns more targets.
const TARGETS: &[CompilerTarget] = &[
    CompilerTarget::Jvm,
    CompilerTarget::Js,
    CompilerTarget::WasmJs,
    CompilerTarget::WasmWasi,
];

/// The toolbar dropdown that picks the active compile target.
pub struct TargetSelector {
    compiler: Entity<CompilerModel>,
    open: bool,
    _subscriptions: Vec<Subscription>,
}

impl TargetSelector {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let compiler = AppState::global(cx).compiler.clone();
        let session = AppState::global(cx).session.clone();

        let subscriptions = vec![
            cx.observe(&compiler, |_, _, cx| cx.notify()),
            cx.observe(&session, |this, session, cx| {
                if session.read(cx).state() != SessionState::Idle {
                    this.open = false;
                }
                cx.notify();
            }),
        ];

        Self {
            compiler,
            open: false,
            _subscriptions: subscriptions,
        }
    }

    /// Makes a target the active one and closes the popup.
    fn select(&mut self, target: CompilerTarget, cx: &mut Context<Self>) {
        AppState::select_target(target, cx);
        self.open = false;
        cx.notify();
    }

    /// The borderless toolbar button: the active target's name and a chevron.
    fn trigger(&self, cx: &App) -> Button {
        let label = trigger_label(self.compiler.read(cx).selected_target().copied());
        Button::new("target-selector-trigger")
            .ghost()
            .rounded(px(6.))
            .accessibility_label(label.clone())
            .child(self.trigger_text(label, cx))
            .dropdown_caret(true)
            .tooltip("Compile target")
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

    /// The popover content: the target list.
    fn popup(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = self.compiler.read(cx).selected_target().copied();
        let rows: Vec<AnyElement> = TARGETS
            .iter()
            .map(|&target| {
                let active = selected == Some(target);
                self.target_row(target, active, cx).into_any_element()
            })
            .collect();
        v_flex()
            .gap_0p5()
            .w(px(168.))
            .text_size(cx.theme().font_size)
            .children(rows)
    }

    /// One target, laid out like a version selector row: check mark, label, hover.
    fn target_row(
        &self,
        target: CompilerTarget,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let hover_bg = cx.theme().list_hover;
        let radius = cx.theme().radius;

        h_flex()
            .id(SharedString::from(format!("target-row-{target}")))
            .w_full()
            .min_h(px(24.))
            .gap_2()
            .px_2()
            .py_1()
            .rounded(radius)
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .child(self.check_mark(active))
            .child(self.target_label(target))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select(target, cx)))
            .test_support()
    }

    /// Shortened with an ellipsis rather than pushing the row out when space is short.
    fn target_label(&self, target: CompilerTarget) -> impl IntoElement + use<> {
        div()
            .min_w_0()
            .text_ellipsis()
            .child(target_display_name(target))
    }

    /// Fixed-width slot so labels line up whether or not the row is active.
    fn check_mark(&self, active: bool) -> impl IntoElement + use<> {
        div().flex_none().w(px(14.)).when(active, |slot| {
            slot.child(Icon::new(IconName::Check).xsmall())
        })
    }
}

impl Render for TargetSelector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let popup = self.open.then(|| self.popup(cx));
        let on_open_change = cx.listener(|this, open: &bool, _, cx| {
            this.open = *open;
            cx.notify();
        });
        Popover::new("target-selector")
            .trigger(self.trigger(cx))
            .open(self.open)
            .on_open_change(on_open_change)
            .children(popup)
    }
}

/// The trigger text: the active target, or `No target` before the startup pick.
fn trigger_label(selected: Option<CompilerTarget>) -> SharedString {
    selected.map_or_else(|| "No target".into(), target_display_name)
}

/// The user-facing target name, e.g. `JS` for `CompilerTarget::Js`.
fn target_display_name(target: CompilerTarget) -> SharedString {
    match target {
        CompilerTarget::Js => "JS".into(),
        CompilerTarget::WasmJs => "Wasm (JS)".into(),
        CompilerTarget::WasmWasi => "Wasm (WASI)".into(),
        CompilerTarget::Jvm => "JVM".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{TargetSelector, target_display_name, trigger_label};
    use crate::AppState;
    use crate::test_support::{init_app_state_in, ready};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
    use kbox_core::CompilerTarget;

    #[gpui_kit::test]
    fn selecting_a_target_row_sets_the_target_and_closes(cx: &mut TestAppContext) {
        let store = tempfile::tempdir().expect("tempdir");
        cx.update(|cx| {
            crate::init(cx);
            init_app_state_in(None, store.path().to_path_buf(), cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(TargetSelector::new)
            })
        });
        cx.run_until_parked();
        let (window, selector) = ready(opening).expect("open test window");

        cx.update_window(window, |_, window, cx| {
            window.click("target-selector-trigger", cx);
            window.click("target-row-js", cx);
        })
        .expect("window is still open");
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(!selector.read(cx).open, "selecting closes the popup");
            let selected = AppState::global(cx)
                .compiler
                .read(cx)
                .selected_target()
                .copied();
            assert_eq!(selected, Some(CompilerTarget::Js));
        });
    }

    #[test]
    fn trigger_label_names_the_selected_target() {
        assert_eq!(trigger_label(None).as_ref(), "No target");
        assert_eq!(trigger_label(Some(CompilerTarget::Js)).as_ref(), "JS");
    }

    #[test]
    fn display_name_of_js_target_is_uppercase() {
        assert_eq!(target_display_name(CompilerTarget::Js).as_ref(), "JS");
    }

    #[test]
    fn display_name_of_jvm_target_is_uppercase() {
        assert_eq!(target_display_name(CompilerTarget::Jvm).as_ref(), "JVM");
    }

    #[test]
    fn every_selectable_target_has_a_distinct_name() {
        let mut names: Vec<String> = super::TARGETS
            .iter()
            .map(|target| target_display_name(*target).to_string())
            .collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }
}
