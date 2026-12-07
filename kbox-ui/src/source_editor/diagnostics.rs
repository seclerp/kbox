use gpui_kit::Context;
use gpui_kit::component::highlighter::Diagnostic;

/// Problems reported for the source snippet. Owned by [`super::SourceEditorPanel`], which
/// observes it and copies every update into its editor.
#[derive(Default)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    /// Replaces all diagnostics and notifies observers.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "compile diagnostics are not wired into the editor yet; only tests feed it"
        )
    )]
    pub fn set(&mut self, items: Vec<Diagnostic>, cx: &mut Context<Self>) {
        self.items = items;
        cx.notify();
    }
}
