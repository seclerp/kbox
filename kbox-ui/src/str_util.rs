//! String scanners for the log panel: URL and absolute-path detection, and
//! the conversion of a found target into something the platform can open.
//! Also converts compiler positions to editor positions.

use std::ops::Range;

use gpui_kit::component::input::Position;

/// Byte ranges of `http(s)://…` URLs in `s`, for styling and click hit-testing.
///
/// A run starts only at a word boundary (a preceding ASCII alnum or
/// `-._~` rejects it, anything else — including non-ASCII — allows it), stops
/// at ASCII whitespace, quotes, angle brackets and the pipe, and keeps
/// balanced `([{` pairs while an unbalanced closer ends it. Trailing
/// `.,;:!?` is dropped; a bare scheme is not a URL. Every returned boundary
/// is a char boundary: runs start at an ASCII `h` and end at an ASCII stop.
pub fn find_urls(s: &str) -> Vec<Range<usize>> {
    const SCHEMES: [&[u8]; 2] = [b"https://", b"http://"];

    let bytes = s.as_bytes();
    let mut urls = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let scheme = SCHEMES.iter().find(|scheme| bytes[i..].starts_with(scheme));
        let Some(scheme) = scheme else {
            i += 1;
            continue;
        };
        if i > 0 && is_word_byte(bytes[i - 1]) {
            i += 1;
            continue;
        }

        let scheme_end = i + scheme.len();
        let end = scan_run_end(bytes, scheme_end, is_stop);
        let trimmed = trim_trailing_punctuation(bytes, scheme_end, end);

        if trimmed > scheme_end {
            urls.push(i..trimmed);
        }

        // Resume after the raw run, so a stop byte can start no second URL.
        i = end;
    }
    urls
}

/// Byte ranges of absolute POSIX paths (`/…`) in `s`, for styling and click
/// hit-testing.
///
/// A run starts at a `/` whose preceding byte is not an ASCII alnum, `-._~`,
/// `:` or `/` — the last two keep the slashes of `https://…` and `file://…`
/// out of the results. It stops at ASCII whitespace, quotes, angle brackets,
/// the pipe, backslash and the characters `;,:`; balanced `([{` pairs are
/// kept while an unbalanced closer ends it. Trailing `.,;:!?` is dropped —
/// so the `:line:column` suffix of a compiler diagnostic stays out of the
/// path. A bare `/` is not a path.
pub fn find_paths(s: &str) -> Vec<Range<usize>> {
    let bytes = s.as_bytes();
    let mut paths = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let starts_path = bytes[i] == b'/' && (i == 0 || !is_path_start_rejected(bytes[i - 1]));
        if !starts_path {
            i += 1;
            continue;
        }

        let start = i;
        let end = scan_run_end(bytes, start + 1, is_path_stop);
        let trimmed = trim_trailing_punctuation(bytes, start + 1, end);

        if trimmed > start + 1 {
            paths.push(start..trimmed);
        }

        // Resume after the raw run, so a stop byte can start no second path.
        i = end;
    }
    paths
}

/// A `file://` URL for an absolute path, percent-encoded just enough for
/// `NSURL::URLWithString` (a raw space or non-ASCII byte yields `nil` there).
pub fn path_to_file_url(path: &str) -> String {
    let mut url = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

/// The 0-based position of a 1-based `line` and `column`. The column keeps its unit.
pub fn zero_based_position(line: usize, column: usize) -> Position {
    let zero_based = |n: usize| u32::try_from(n.saturating_sub(1)).unwrap_or(u32::MAX);
    Position::new(zero_based(line), zero_based(column))
}

/// The number of characters of `line` before its UTF-16 offset `utf16_offset`.
///
/// Counts all of them when the line is shorter. An offset inside a surrogate pair counts the
/// pair's character.
pub fn utf16_to_char_offset(line: impl IntoIterator<Item = char>, utf16_offset: usize) -> usize {
    line.into_iter()
        .scan(0, |start, c| {
            let char_start = *start;
            *start += c.len_utf16();
            Some(char_start)
        })
        .take_while(|&char_start| char_start < utf16_offset)
        .count()
}

/// The end of a run that starts at `from`: consumes everything until `stop`
/// says no, keeping balanced `([{` pairs and stopping at an unbalanced closer.
fn scan_run_end(bytes: &[u8], from: usize, stop: impl Fn(u8) -> bool) -> usize {
    let mut end = from;
    let mut depth = 0usize;
    while end < bytes.len() {
        let b = bytes[end];
        if stop(b) {
            break;
        }
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    break; // an unbalanced closer ends the run
                }
                depth -= 1;
            }
            _ => {}
        }
        end += 1;
    }
    end
}

/// Trim trailing `.,;:!?` from `end`, never below `floor`.
fn trim_trailing_punctuation(bytes: &[u8], floor: usize, end: usize) -> usize {
    let mut trimmed = end;
    while trimmed > floor && matches!(bytes[trimmed - 1], b'.' | b',' | b';' | b':' | b'!' | b'?') {
        trimmed -= 1;
    }
    trimmed
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

/// A `/` preceded by such a byte cannot start an absolute path: mid-token
/// slashes (`src/main.kt`), and the slashes of `https://…` and `file://…`.
fn is_path_start_rejected(b: u8) -> bool {
    is_word_byte(b) || b == b':' || b == b'/'
}

fn is_stop(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'"' | b'\'' | b'`' | b'<' | b'>' | b'|' | b'\\')
}

/// Paths also stop at `;,:` — a compiler diagnostic's `:line:column` suffix
/// must stay out of the path.
fn is_path_stop(b: u8) -> bool {
    is_stop(b) || matches!(b, b';' | b',' | b':')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls_in(s: &str) -> Vec<&str> {
        find_urls(s).into_iter().map(|range| &s[range]).collect()
    }

    fn paths_in(s: &str) -> Vec<&str> {
        find_paths(s).into_iter().map(|range| &s[range]).collect()
    }

    #[test]
    fn utf16_offsets_count_characters() {
        let offset = |utf16| utf16_to_char_offset("é😀x".chars(), utf16);

        assert_eq!(offset(0), 0);
        assert_eq!(offset(1), 1, "é is one unit");
        assert_eq!(offset(3), 2, "the emoji is two");
        assert_eq!(offset(4), 3);
        assert_eq!(offset(99), 3, "clamped to the line");
    }

    #[test]
    fn urls_empty_and_no_match() {
        assert!(find_urls("").is_empty());
        assert!(urls_in("no links here").is_empty());
        assert!(
            urls_in("xhttps://e.com/a").is_empty(),
            "word-boundary reject"
        );
        assert!(urls_in("HTTPS://e.com").is_empty(), "case-sensitive");
        assert!(urls_in("see http:// now").is_empty(), "bare scheme");
    }

    #[test]
    fn urls_plain_runs() {
        assert_eq!(urls_in("https://e.com"), ["https://e.com"]);
        assert_eq!(
            urls_in("see https://example.com/x now"),
            ["https://example.com/x"]
        );
        assert_eq!(
            urls_in("a https://e.com/1 b http://e.com/2 c"),
            ["https://e.com/1", "http://e.com/2"]
        );
    }

    #[test]
    fn urls_trims_trailing_punctuation() {
        for s in [
            "https://e.com/a.",
            "https://e.com/a,",
            "https://e.com/a;",
            "https://e.com/a:",
            "https://e.com/a!",
            "https://e.com/a?",
        ] {
            assert_eq!(urls_in(s), ["https://e.com/a"], "in {s:?}");
        }
    }

    #[test]
    fn urls_brackets_and_quotes() {
        assert_eq!(urls_in("(https://e.com/(a))"), ["https://e.com/(a)"]);
        assert_eq!(urls_in("](https://e.com/x)"), ["https://e.com/x"]);
        assert_eq!(urls_in("'https://e.com'"), ["https://e.com"]);
        assert_eq!(urls_in("<https://e.com>"), ["https://e.com"]);
        assert_eq!(urls_in("\"https://e.com\""), ["https://e.com"]);
    }

    #[test]
    fn urls_after_non_ascii() {
        // The ellipsis is not an ASCII word byte, so the URL matches from `h`;
        // attached non-ASCII at the far end is consumed (known limitation).
        assert_eq!(urls_in("…https://e.com/x"), ["https://e.com/x"]);
        assert_eq!(urls_in("https://e.com/…"), ["https://e.com/…"]);
    }

    #[test]
    fn paths_empty_and_no_match() {
        assert!(find_paths("").is_empty());
        assert!(
            paths_in("no paths here").is_empty(),
            "no slash, no absolute path"
        );
        assert!(paths_in("src/main.kt").is_empty(), "relative stays out");
        assert!(paths_in("see / now").is_empty(), "bare slash");
        assert!(
            paths_in("https://e.com/x").is_empty(),
            "URL slashes stay out"
        );
        assert!(paths_in("file:///tmp/x").is_empty());
    }

    #[test]
    fn paths_plain_runs() {
        assert_eq!(paths_in("/tmp"), ["/tmp"]);
        assert_eq!(
            paths_in("Output is available here '/var/folders/xx/T/kbox'."),
            ["/var/folders/xx/T/kbox"]
        );
        assert_eq!(
            paths_in("at /var/folders/xx/T/kbox now"),
            ["/var/folders/xx/T/kbox"]
        );
    }

    #[test]
    fn paths_stop_at_line_and_column_suffix() {
        assert_eq!(
            paths_in("[klib] /tmp/sources/program/main.kt:1:9: unresolved reference: foo"),
            ["/tmp/sources/program/main.kt"]
        );
    }

    #[test]
    fn paths_trim_trailing_punctuation() {
        assert_eq!(paths_in("see /tmp/a."), ["/tmp/a"]);
        assert_eq!(paths_in("see /tmp/a,"), ["/tmp/a"]);
        assert_eq!(paths_in("see /tmp/a;"), ["/tmp/a"]);
        assert_eq!(paths_in("see /tmp/a!"), ["/tmp/a"]);
    }

    #[test]
    fn paths_brackets_and_quotes() {
        assert_eq!(paths_in("(/tmp/(v2)/a.kt)"), ["/tmp/(v2)/a.kt"]);
        assert_eq!(paths_in("\"/tmp/a.kt\""), ["/tmp/a.kt"]);
        assert_eq!(paths_in("<-=/tmp/a.kt"), ["/tmp/a.kt"]);
    }

    #[test]
    fn paths_multiple_runs() {
        assert_eq!(
            paths_in("from /tmp/a.kt to /tmp/b.kt"),
            ["/tmp/a.kt", "/tmp/b.kt"]
        );
    }

    #[test]
    fn file_url_encoding() {
        assert_eq!(path_to_file_url("/tmp/a.kt"), "file:///tmp/a.kt");
        assert_eq!(
            path_to_file_url("/tmp/my folder/a b.kt"),
            "file:///tmp/my%20folder/a%20b.kt"
        );
    }
}
