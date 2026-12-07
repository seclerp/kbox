use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

const TEXT_SIZE: f32 = 11.5;
/// gpui's default line height is the golden ratio times the font size.
const LINE_HEIGHT: f32 = TEXT_SIZE * 1.618;

/// The empty status bar; keeps the height of one text line.
pub struct StatusLine;

impl StatusLine {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for StatusLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        h_flex()
            .w_full()
            .items_center()
            .px(px(10.))
            .py(px(3.))
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .font_family(theme.mono_font_family.clone())
            .text_size(px(TEXT_SIZE))
            .text_color(theme.foreground)
            .child(div().h(px(LINE_HEIGHT)))
    }
}
