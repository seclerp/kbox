use std::ops::Range;

use gpui_kit::{Context, EventEmitter};
use kbox_core::{DiagnosticSeverity, SnippetLocation};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    Plain,
}

impl From<DiagnosticSeverity> for LogLevel {
    fn from(severity: DiagnosticSeverity) -> Self {
        match severity {
            DiagnosticSeverity::Error | DiagnosticSeverity::Exception => Self::Error,
            DiagnosticSeverity::Warning | DiagnosticSeverity::StrongWarning => Self::Warn,
            DiagnosticSeverity::Info | DiagnosticSeverity::Logging => Self::Info,
            DiagnosticSeverity::Output
            | DiagnosticSeverity::Other
            | DiagnosticSeverity::Unspecified => Self::Plain,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub level: LogLevel,
    pub message: String,
    pub link: Option<SnippetLink>,
}

/// A part of a log message that leads to a position in the snippet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetLink {
    /// The link's byte range in [`LogEntry::message`].
    pub range: Range<usize>,
    pub location: SnippetLocation,
}

pub enum LogEvent {
    Cleared,
    Appended(LogEntry),
}

#[derive(Default)]
pub struct LogModel;

impl EventEmitter<LogEvent> for LogModel {}

impl LogModel {
    pub fn new() -> Self {
        Self
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        cx.emit(LogEvent::Cleared);
    }

    fn append(
        &mut self,
        level: LogLevel,
        message: impl Into<String>,
        link: Option<SnippetLink>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(LogEvent::Appended(LogEntry {
            level,
            message: message.into(),
            link,
        }));
    }

    /// A compiler output line, with the snippet position it is about, if known.
    pub fn append_compiler(
        &mut self,
        level: LogLevel,
        message: impl Into<String>,
        link: Option<SnippetLink>,
        cx: &mut Context<Self>,
    ) {
        self.append(level, message, link, cx);
    }

    /// A kbox status message.
    pub fn info(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.append(LogLevel::Info, message, None, cx);
    }

    pub fn error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.append(LogLevel::Error, message, None, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::{cell::RefCell, rc::Rc};

    #[gpui_kit::test]
    fn append_paths_emit_levels(cx: &mut TestAppContext) {
        let logs = cx.update(|cx| cx.new(|_| LogModel::new()));

        // Subscribe from the model's own context, the same shape gpui-pre's
        // own test helpers (`events`, `next_event`) use.
        let received = Rc::new(RefCell::new(Vec::<LogLevel>::new()));
        let _subscription = cx.update(|cx| {
            logs.update(cx, |_, cx| {
                let received = received.clone();
                cx.subscribe(&logs, move |_, _, event: &LogEvent, _| {
                    if let LogEvent::Appended(entry) = event {
                        received.borrow_mut().push(entry.level.clone());
                    }
                })
            })
        });

        cx.update(|cx| {
            logs.update(cx, |logs, cx| {
                logs.append_compiler(LogLevel::Error, "compiler line", None, cx);
                logs.info("info line", cx);
                logs.error("error line", cx);
            });
        });
        cx.run_until_parked();

        assert_eq!(
            received.borrow().as_slice(),
            &[LogLevel::Error, LogLevel::Info, LogLevel::Error]
        );
    }
}
