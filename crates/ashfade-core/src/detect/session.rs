//! Session cookies and bounded recovery-code lists. Context is mandatory.
use std::{ops::Range, sync::LazyLock};

use regex::Regex;

use super::{Confidence, SecretKind, TextMatch, context::is_placeholder_value};

static COOKIE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:set-)?cookie[ \t]*:[ \t]*").unwrap());
static SESSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^_?(?:_(?:secure|host)-)?(?:[a-z0-9_.-]+[._-])?(?:sid|(?:j|php|asp\.net_)?session(?:[._-]?(?:id|token|key))?|connect\.sid|auth(?:[_-]?token)?|(?:access|refresh|id)[_-]?token|jwt|token|password|passwd|secret|api[_-]?key)[ \t]*=[ \t]*["']?([^;"'\s]{4,})"#).unwrap()
});
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:backup|recovery|emergency)[ _-]+codes?\b[ \t:=-]*").unwrap()
});
static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:[A-Za-z0-9]{4,6}[- ][A-Za-z0-9]{4,6}|[A-Za-z0-9]{8,12})\b").unwrap()
});

fn is_cookie_attribute_or_noise(val: &str) -> bool {
    const ATTRS: &[&str] = &[
        "secure",
        "httponly",
        "samesite",
        "path",
        "domain",
        "max-age",
        "expires",
        "partitioned",
        "priority",
        "deleted",
        "expired",
    ];
    let core = val.trim_end_matches(';');
    ATTRS.iter().any(|a| core.eq_ignore_ascii_case(a))
        || core.starts_with('/')
        || is_placeholder_value(core)
}

fn push(matches: &mut Vec<TextMatch>, span: Range<usize>, reason: &str) {
    matches.push(TextMatch {
        span,
        kind: SecretKind::Token,
        confidence: Confidence::Medium,
        reason: reason.into(),
    });
}

pub(super) fn detect(text: &str, matches: &mut Vec<TextMatch>) {
    let has_cookie_cue = text.contains(':');
    let mut offset = 0;
    let mut remaining = 0;
    for line in text.split_inclusive('\n') {
        if has_cookie_cue && let Some(header) = COOKIE.find(line) {
            let mut pos = offset + header.end();
            for entry in line[header.end()..].split(';') {
                let item = entry.trim_start();
                if let Some(value) = SESSION.captures(item).and_then(|c| c.get(1))
                    && !value.as_str().starts_with('$')
                    && !is_cookie_attribute_or_noise(value.as_str())
                    && !value.as_str().trim_end_matches('=').contains('=')
                {
                    let start = pos + entry.len() - item.len() + value.start();
                    push(matches, start..start + value.len(), "Session cookie value");
                }
                pos += entry.len() + 1;
            }
        }
        let start = offset;
        offset += line.len();
        let from = if let Some(heading) = HEADING.find(line) {
            remaining = 20;
            if line[heading.end()..].trim().is_empty() {
                continue;
            }
            heading.end()
        } else if remaining > 0 {
            0
        } else {
            continue;
        };
        let content = &line[from..];
        let before = matches.len();
        let mut last = 0;
        for code in CODE.find_iter(content) {
            let gap = content[last..code.start()].trim_matches([' ', '\t', '-', '•', '*', ',']);
            // Allow optional numbered-list prefix (`1.` / `12)`) before the first code on a row.
            let gap_ok = gap.is_empty()
                || (last == 0
                    && gap.ends_with(['.', ')'])
                    && gap[..gap.len() - 1].bytes().all(|b| b.is_ascii_digit())
                    && gap.len() <= 3);
            let s = code.as_str();
            let looks_like_code = s.bytes().any(|b| b.is_ascii_digit())
                || (s.contains('-') && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'-'));
            if !gap_ok || !looks_like_code {
                break;
            }
            push(
                matches,
                start + from + code.start()..start + from + code.end(),
                "Recovery or backup code",
            );
            last = code.end();
        }
        if matches.len() == before || !content[last..].trim().is_empty() {
            remaining = 0;
        } else {
            remaining -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ContextDetector, Detector, Preset};
    fn detected(text: &str) -> Vec<&str> {
        ContextDetector
            .detect(text, Preset::Balanced)
            .into_iter()
            .map(|m| &text[m.span])
            .collect()
    }
    #[test]
    fn session_values_keep_names_attributes_and_preferences_visible() {
        let text = "Cookie: theme=light; SID=fake1234; JSESSIONID=demo.ABC+12==; lang=en\r\nSet-Cookie: __Host-session=demo%40xyz; Secure; HttpOnly";
        assert_eq!(detected(text), ["fake1234", "demo.ABC+12==", "demo%40xyz"]);
        assert_eq!(ContextDetector.detect(text, Preset::Minimal), Vec::new());
        assert_eq!(
            detected(
                "sid=visible\nCookie: theme=dark; session=redacted; sid=$VAR\nSet-Cookie: __Host-session=   Secure; HttpOnly\nCookie: sid=   theme=dark"
            ),
            Vec::<&str>::new()
        );
    }
    #[test]
    fn recovery_lists_require_context_and_stop_at_first_unrelated_row() {
        let text = "Report 1234-5678\nBackup codes:\r\n• ab12-cd34  5555-6666\n 98765432\nPage settings\n2026-1234\nRecovery code: Demo1234";
        assert_eq!(
            detected(text),
            ["ab12-cd34", "5555-6666", "98765432", "Demo1234"]
        );
        assert_eq!(
            detected("Recovery codes\n\n12345678\nBackup codes\nDownload\n12345678"),
            Vec::<&str>::new()
        );
        assert_eq!(
            detected(&format!("Emergency codes\n{}", "12345678\n".repeat(25))).len(),
            20
        );
    }
    #[test]
    fn quoted_values_preserve_internal_delimiters_spaces_and_utf8_offsets() {
        let text = r#"{"password":"démo,} ] '%+\"end","color":"blue"}"#;
        assert_eq!(detected(text), [r#"démo,} ] '%+\"end"#]);
        assert_eq!(
            detected("API_TOKEN='demo!,.+?234'\nUnrelatedRow12345"),
            ["demo!,.+?234"]
        );
    }
    #[test]
    fn assignment_continuation_excludes_neighboring_configuration() {
        assert_eq!(
            detected("PASSWORD=demo_1,ab}c]def OTHER=public"),
            ["demo_1,ab}c]def"]
        );
        let text = "TOKEN=demoValue12\r\n  AbCd45678xyz+==\nPORT=8080\nOTHER=demo";
        assert_eq!(detected(text), ["demoValue12\r\n  AbCd45678xyz+=="]);
        assert_eq!(
            detected("PASSWORD=\nPUBLIC_PORT=123456"),
            Vec::<&str>::new()
        );
    }
}
