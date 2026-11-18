use gpui_kit::base::h_flex;
use gpui_kit::component::{ActiveTheme as _, tooltip::Tooltip};
use gpui_kit::*;
use kbox_daemon_client::service::DaemonStatus;

use crate::AppState;

const DAEMON_LABEL: &str = "daemon";
const STATUS_DOT: &str = "●";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusColor {
    Success,
    Warning,
    Danger,
    Muted,
}

fn status_color(status: &DaemonStatus) -> StatusColor {
    match status {
        DaemonStatus::Ready(_) => StatusColor::Success,
        DaemonStatus::Starting => StatusColor::Warning,
        DaemonStatus::Failed(_) => StatusColor::Danger,
        DaemonStatus::Stopped => StatusColor::Muted,
    }
}

fn status_tooltip(status: &DaemonStatus) -> String {
    format!("Daemon status: {status}")
}

pub struct StatusLine {
    daemon: Entity<crate::DaemonModel>,
    _subscriptions: Vec<Subscription>,
}

impl StatusLine {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let daemon = AppState::global(cx).daemon.clone();
        let _subscriptions = vec![cx.observe(&daemon, |_, _, cx| cx.notify())];

        Self {
            daemon,
            _subscriptions,
        }
    }
}

impl Render for StatusLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.daemon.read(cx).status();
        let tooltip = status_tooltip(status);
        let theme = cx.theme();
        let dot_color = match status_color(status) {
            StatusColor::Success => theme.success,
            StatusColor::Warning => theme.warning,
            StatusColor::Danger => theme.danger,
            StatusColor::Muted => theme.muted_foreground,
        };

        let daemon = h_flex()
            .id("daemon-status")
            .items_center()
            .gap(px(4.))
            .child(DAEMON_LABEL)
            .child(div().text_color(dot_color).child(STATUS_DOT))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx));

        h_flex()
            .w_full()
            .items_center()
            .px(px(10.))
            .py(px(3.))
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .font_family(theme.mono_font_family.clone())
            .text_size(px(11.5))
            .text_color(theme.foreground)
            .child(div().flex_1())
            .child(daemon)
    }
}

#[cfg(test)]
mod tests {
    use super::{StatusColor, status_color, status_tooltip};
    use kbox_daemon_client::service::DaemonStatus;

    #[test]
    fn daemon_status_maps_to_dot_color_and_tooltip() {
        let starting = DaemonStatus::Starting;
        assert_eq!(status_color(&starting), StatusColor::Warning);
        assert_eq!(status_tooltip(&starting), "Daemon status: Starting");

        let failed = DaemonStatus::Failed("connection refused".to_string());
        assert_eq!(status_color(&failed), StatusColor::Danger);
        assert_eq!(
            status_tooltip(&failed),
            "Daemon status: Failed: connection refused"
        );

        let stopped = DaemonStatus::Stopped;
        assert_eq!(status_color(&stopped), StatusColor::Muted);
        assert_eq!(status_tooltip(&stopped), "Daemon status: Stopped");
    }
}
