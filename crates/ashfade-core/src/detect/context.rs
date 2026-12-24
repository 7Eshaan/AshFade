//! Context-aware secret detector for `.env`, YAML, JSON, shell exports, and connection URLs.
//!
//! Redacts the **value only**, keeping key names (e.g., `DATABASE_PASSWORD=`) and
//! URL schemes/hosts readable.

use std::sync::LazyLock;

use regex::Regex;

use crate::detect::{Confidence, Detector, Preset, SecretKind, TextMatch};

const SENSITIVE_KEY_WORDS: &str = r"(?:SECRET|TOKEN|PASSWORD|PASSWD|PASS|API[_ ]?KEY|ACCESS[_ ]?KEY|PRIVATE[_ ]?KEY|CREDENTIAL|PRIVATE|AUTH[_ ]?KEY|AUTH[_ ]?TOKEN|CLIENT[_ ]?SECRET|SIGNING[_ ]?KEY|DATABASE[_ ]?URL|CONNECTION[_ ]?STRING|DSN|KEY)";

/// Matches `.env` / shell `export KEY=value` / YAML `key: value` / JSON `"key": "value"`.
/// Captures:
/// - group 1: key name
/// - group 2: value including paired quotes, so escaped punctuation is kept intact
static KV_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(
        r#"(?im)(?:^|[\s{{,(])(?:export[ \t]+)?["']?((?:[A-Za-z_][A-Za-z0-9_.-]*)?{SENSITIVE_KEY_WORDS}[A-Za-z0-9_.-]*)["']?[ \t]*(?:=|:)[ \t]*("(?:\\[^\r\n]|[^"\\\r\n]){{4,}}"|'(?:\\[^\r\n]|[^'\\\r\n]){{4,}}'|["']?[^\s"',;}}\]) ]{{4,}})"#
    );
    Regex::new(&pattern).expect("valid context key-value regex")
});

/// Matches `scheme://user:pass@host` in URLs and database connection strings
/// (accepts any RFC 3986 scheme so minor OCR typos like `p0stgres://` still match).
/// Captures group 1: `user:pass` (credentials only).
static URL_CREDS_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b[a-z][a-z0-9+.-]{2,15}://([^/\s:@]*:[^/\s@]+)@[^\s/]+")
        .expect("valid URL credentials regex")
});

// The left edge of a redaction can obscure the slashes of a database URL.
// Allow one misread glyph only when the rest is a separate host and port.
// Never treat an attached credential, @, query or arbitrary field as a chip.
static REDACTED_DATABASE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:postgres(?:ql)?|mysql|mongodb|redis):(?:/[,./]?|[a-z0-9])?[ \t]+(?:secret[ \t]+)?[a-z0-9-]+(?:\.[a-z0-9-]+)+:[0-9]{1,5}(?:/[a-z0-9_./-]*)?[ \t]*$",
    )
    .expect("valid redacted database URL regex")
});

/// Matches URL query parameters (`?name=value` / `&name=value`) and whitespace-preceded
/// AWS `SigV4` query parameters (`X-Amz-Signature=value`).
/// Captures group 1 or 2: parameter name, group 3: parameter value only.
static URL_QUERY_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:[?&][ \t]*([^&#=\s"'<>]{1,64})|(?:^|[\s?&])(x[-–—_·•]am[z27][-–—_·•][a-z0-9._-]{3,32}))[ \t]*=[ \t]*([^&#\s"'<>]{6,})"#,
    )
    .expect("valid URL query parameter regex")
});

/// Matches CLI secret flags in terminal screenshots (`--token <val>`, `--password=<val>`,
/// `curl -u user:pass`). Groups 2–4 capture double-quoted, single-quoted or bare values.
static CLI_FLAG_SECRET_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im)(?:^|[ \t])(--(?:api-key|token|password|passwd|pass|secret|auth-token|access-token|client-secret|private-key|bearer)|-u|--user)(?:=|[ \t]+)(?:"((?:\\[^\r\n]|[^"\\\r\n]){6,})"|'((?:\\[^\r\n]|[^'\\\r\n]){6,})'|["']?([^\s"'`]{6,}))"#,
    )
    .expect("valid CLI flag secret regex")
});

/// Values that are obviously placeholders/booleans/variable references or AshFade's own
/// rendered `Label` chip text rather than real secrets.
pub(super) fn is_placeholder_value(val: &str) -> bool {
    const PLACEHOLDERS: &[&str] = &[
        "true",
        "false",
        "null",
        "none",
        "empty",
        "todo",
        "changeme",
        "your_key_here",
        "your_api_key",
        "your-api-key",
        "placeholder",
        "redacted",
        "xxxx",
        "xxxxxxxx",
        // AshFade's own Label redaction chip text (spaced, underscored, & OCR-joined forms)
        "api key",
        "api_key",
        "apikey",
        "api",
        "key",
        "token",
        "private key",
        "private_key",
        "privatekey",
        "secret",
        "email",
        "ip / net",
        "ip/net",
        "phone",
        "card / iban",
        "card/iban",
        "path",
        "entropy",
        "qr code",
        "qr_code",
        "qrcode",
    ];
    let trimmed = val.trim();
    PLACEHOLDERS.iter().any(|p| trimmed.eq_ignore_ascii_case(p))
        || trimmed.starts_with("${")
        || trimmed.starts_with("$ENV")
        || trimmed.ends_with("://")
        || trimmed.ends_with(":/")
        || (trimmed.starts_with('<') && trimmed.ends_with('>'))
}

fn is_harmless_key(key: &str) -> bool {
    const HARMLESS: &[&str] = &[
        "primary_key",
        "foreign_key",
        "sort_key",
        "hotkey",
        "keybinding",
        "keyboard",
        "key",
        "key_size",
        "key_type",
        "key_length",
        "keymap",
        "keywords",
        "keyword",
        "public_key",
        "max_tokens",
        "min_tokens",
        "token_type",
        "token_ttl",
        "token_count",
        "tokenizer",
        "passed",
        "bypass",
        "private_repo",
    ];
    HARMLESS.iter().any(|h| key.eq_ignore_ascii_case(h))
}

fn is_harmless_query_param(param: &str) -> bool {
    const HARMLESS_QUERY: &[&str] = &[
        "author",
        "authors",
        "design",
        "assign",
        "assignee",
        "signal",
        "signup",
        "sign_up",
        "signin",
        "sign_in",
        "signout",
        "sign_out",
        "auth_type",
        "auth_mode",
        "auth_method",
        "signature_type",
    ];
    (!param.eq_ignore_ascii_case("key") && is_harmless_key(param))
        || HARMLESS_QUERY.iter().any(|h| param.eq_ignore_ascii_case(h))
}

fn is_secret_query_param(param: &str) -> bool {
    if is_harmless_query_param(param) {
        return false;
    }
    let lower = param.to_ascii_lowercase();
    if [
        "token",
        "secret",
        "password",
        "passwd",
        "apikey",
        "credential",
        "signatur",
        "s1gnatur",
        "slgnatur",
        "siqnatur",
        "si9natur",
        "sigrature",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return true;
    }

    let segs: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if segs
        .iter()
        .any(|s| matches!(*s, "sig" | "auth" | "oauth" | "key"))
    {
        return true;
    }
    // AWS SigV4 query parameters (`X-Amz-Signature`, `X-Amz-Security-Token`, `X-Amz-Credential`),
    // tolerant of 1-character OCR substitutions in the prefix or suffix.
    segs.len() >= 3
        && segs[0] == "x"
        && segs[1].starts_with("am")
        && segs[1].len() <= 4
        && (segs[2].starts_with("sig")
            || segs[2].starts_with("s1g")
            || segs[2].starts_with("slg")
            || segs[2].starts_with("siq")
            || segs[2].starts_with("si9")
            || segs[2].starts_with("sec")
            || segs[2].starts_with("cred")
            || segs[2].starts_with("tok"))
}

fn detect_assignments(text: &str, matches: &mut Vec<TextMatch>) {
    if !text.contains(['=', ':']) {
        return;
    }
    for caps in KV_REGEX.captures_iter(text) {
        let Some(key) = caps.get(1) else { continue };
        let Some(val) = caps.get(2) else { continue };

        if is_harmless_key(key.as_str()) {
            continue;
        }

        let raw = val.as_str();
        let quote = raw.chars().next().filter(|c| matches!(c, '"' | '\''));
        let closed = quote.is_some_and(|c| raw.ends_with(c));
        let start = val.start() + usize::from(quote.is_some());
        let mut end = val.end() - usize::from(closed);
        // Unlike JSON/call separators, commas and brackets inside a standalone shell
        // assignment (`PASSWORD=a,b}c`) can be part of the credential.
        let line_start = text[..key.start()].rfind('\n').map_or(0, |i| i + 1);
        let in_call_or_object = text[line_start..key.start()].contains(['(', '{']);
        if quote.is_none()
            && !in_call_or_object
            && text[key.end()..start].contains('=')
            && text[end..].starts_with([',', ']', '}'])
        {
            end += text[end..]
                .find(|c: char| c.is_whitespace() || matches!(c, ';' | ')'))
                .unwrap_or(text.len() - end);
        }
        let value = &text[start..end];
        if is_placeholder_value(value) {
            continue;
        }
        // Vision can insert a word break inside the literal placeholder.
        // Require the entire remaining row, never just a shared prefix.
        if quote.is_none()
            && value.len() < "placeholder".len()
            && "placeholder".as_bytes()[..value.len()].eq_ignore_ascii_case(value.as_bytes())
            && text[start..].lines().next().is_some_and(|line| {
                line.bytes()
                    .filter(|b| !b.is_ascii_whitespace())
                    .map(|b| b.to_ascii_lowercase())
                    .eq(b"placeholder".iter().copied())
            })
        {
            continue;
        }

        if key.as_str().eq_ignore_ascii_case("DATABASE_URL")
            && quote.is_none()
            && text[start..]
                .lines()
                .next()
                .is_some_and(|line| REDACTED_DATABASE_URL.is_match(line))
        {
            continue;
        }

        // If the value is a URL/connection string with embedded `user:pass@host`,
        // let `URL_CREDS_REGEX` below redact only the credentials cleanly.
        if URL_CREDS_REGEX.is_match(value) {
            continue;
        }

        // Skip Cookie / Set-Cookie lines handled surgically by `session.rs` so attributes aren't eaten.
        let line_prefix = text[line_start..key.start()].trim_start();
        if line_prefix.split_once(':').is_some_and(|(name, _)| {
            let name = name.trim_end();
            name.eq_ignore_ascii_case("cookie") || name.eq_ignore_ascii_case("set-cookie")
        }) {
            continue;
        }

        let continuation = if closed {
            0
        } else {
            super::known::continuation_len(&text[end..])
        };
        matches.push(TextMatch {
            span: start..end + continuation,
            kind: SecretKind::EnvSecret,
            confidence: Confidence::Medium,
            reason: "Secret configuration value".into(),
        });
    }
}

/// Detects secret values by surrounding key name or URL credential syntax.
#[derive(Debug, Default, Clone, Copy)]
pub struct ContextDetector;

impl Detector for ContextDetector {
    fn name(&self) -> &'static str {
        "context"
    }

    fn detect(&self, text: &str, preset: Preset) -> Vec<TextMatch> {
        if preset == Preset::Minimal {
            return Vec::new();
        }

        let mut matches = Vec::new();
        super::session::detect(text, &mut matches);

        detect_assignments(text, &mut matches);

        if text.contains("://") {
            for caps in URL_CREDS_REGEX.captures_iter(text) {
                if let Some(creds) = caps.get(1) {
                    matches.push(TextMatch {
                        span: creds.start()..creds.end(),
                        kind: SecretKind::EnvSecret,
                        confidence: Confidence::High,
                        reason: "Embedded `user:pass` credentials in URL / connection string"
                            .into(),
                    });
                }
            }
        }

        if text.contains(['=', ':']) && (text.contains(['?', '&']) || text.contains('-')) {
            for caps in URL_QUERY_PARAM_RE.captures_iter(text) {
                let Some(param) = caps.get(1).or_else(|| caps.get(2)) else {
                    continue;
                };
                let Some(val) = caps.get(3) else { continue };
                let param_str = param.as_str();
                let val_str = val.as_str();
                if !is_secret_query_param(param_str)
                    || is_placeholder_value(val_str)
                    || val_str.starts_with('$')
                {
                    continue;
                }
                // For bare `key=...` in URLs, require digits or >= 16 chars to avoid harmless words.
                if param_str.eq_ignore_ascii_case("key")
                    && val_str.len() < 16
                    && !val_str.bytes().any(|b| b.is_ascii_digit())
                {
                    continue;
                }
                matches.push(TextMatch {
                    span: val.start()..val.end(),
                    kind: SecretKind::EnvSecret,
                    confidence: Confidence::High,
                    reason: "Secret URL query parameter".into(),
                });
            }
        }

        if text.contains('-') {
            for caps in CLI_FLAG_SECRET_REGEX.captures_iter(text) {
                let Some(flag) = caps.get(1) else { continue };
                let Some(val) = (2..=4).find_map(|i| caps.get(i)) else {
                    continue;
                };
                let val_str = val.as_str();
                if val_str.starts_with('-')
                    || val_str.starts_with('$')
                    || is_placeholder_value(val_str)
                {
                    continue;
                }
                // `-u` / `--user` only indicates credentials when formatted as `user:pass`
                // (avoids false positives on `git push -u origin`).
                let is_user_flag = flag.as_str().eq_ignore_ascii_case("-u")
                    || flag.as_str().eq_ignore_ascii_case("--user");
                if is_user_flag && !val_str.contains(':') {
                    continue;
                }
                matches.push(TextMatch {
                    span: val.start()..val.end(),
                    kind: SecretKind::EnvSecret,
                    confidence: Confidence::High,
                    reason: format!("Secret CLI flag `{}` value", flag.as_str()),
                });
            }
        }

        matches
    }
}

#[cfg(test)]
mod tests {
    use super::ContextDetector;
    use crate::detect::{Detector, Preset};

    #[test]
    fn multilingual_prefix_cannot_split_a_utf8_character() {
        for text in [
            "Status🔒 PASSWORD=fake_demo_123",
            "123456789🔒 PASSWORD=fake_demo_123",
        ] {
            let found = ContextDetector.detect(text, Preset::Balanced);
            assert_eq!(found.len(), 1);
            assert_eq!(&text[found[0].span.clone()], "fake_demo_123");
        }
    }

    #[test]
    fn query_reason_never_copies_arbitrary_ocr_text() {
        let text = "?token_demo_canary=fake_demo_123";
        let found = ContextDetector.detect(text, Preset::Balanced);
        assert_eq!(found.len(), 1);
        assert!(!found[0].reason.contains("demo"));
    }

    #[test]
    fn cookie_context_keeps_sensitive_assignments_outside_session_rules() {
        for text in [
            "Cookie: api_key=fake_demo_123; theme=light",
            "Cookie: theme=light; password=fake_demo_123",
        ] {
            let found = ContextDetector.detect(text, Preset::Balanced);
            assert_eq!(found.len(), 1);
            assert_eq!(&text[found[0].span.clone()], "fake_demo_123");
        }
    }

    #[test]
    fn captures_complete_flags_prefix_keys_and_password_only_urls() {
        for (line, expected) in [
            (
                r#"curl --password "fake pass \"end" --verbose"#,
                r#"fake pass \"end"#,
            ),
            ("tool --token='fake one two'", "fake one two"),
            ("SECRET_SUFFIX=demoValue", "demoValue"),
            ("redis://:fakePassword@localhost", ":fakePassword"),
        ] {
            let found = ContextDetector.detect(line, Preset::Balanced);
            assert_eq!(found.len(), 1, "{line}");
            assert_eq!(&line[found[0].span.clone()], expected);
            assert!(!found[0].reason.contains("SECRET_SUFFIX"));
        }
    }

    #[test]
    fn redacts_only_value_in_env_json_and_yaml() {
        let det = ContextDetector;

        let env_line = "export DATABASE_PASSWORD=super_secret_pw_42";
        let m = det.detect(env_line, Preset::Balanced);
        assert_eq!(m.len(), 1);
        assert_eq!(&env_line[m[0].span.clone()], "super_secret_pw_42");

        let json_line = r#"{"api_token": "tok_internal_987654"}"#;
        let m = det.detect(json_line, Preset::Balanced);
        assert_eq!(m.len(), 1);
        assert_eq!(&json_line[m[0].span.clone()], "tok_internal_987654");

        let yaml_line = "signing_secret: yaml_secret_value_123";
        let m = det.detect(yaml_line, Preset::Balanced);
        assert_eq!(m.len(), 1);
        assert_eq!(&yaml_line[m[0].span.clone()], "yaml_secret_value_123");
    }

    #[test]
    fn redacts_connection_string_credentials_only() {
        let det = ContextDetector;
        let line = "postgres://admin:p4ssw0rd!@db.prod.internal:5432/app";
        let m = det.detect(line, Preset::Balanced);
        assert_eq!(m.len(), 1);
        assert_eq!(&line[m[0].span.clone()], "admin:p4ssw0rd!");
    }

    #[test]
    fn redacts_url_query_params_and_cli_secret_flags() {
        let det = ContextDetector;

        let url = "https://api.example-app.dev/v1/data?api_key=fake_query_key_9988&X-Amz-Signature=deadbeef0123456789&page=2";
        let m = det.detect(url, Preset::Balanced);
        let slices: Vec<&str> = m.iter().map(|x| &url[x.span.clone()]).collect();
        assert_eq!(slices, vec!["fake_query_key_9988", "deadbeef0123456789"]);

        let ocr_url = "https://api.acme-cloud.dev/v2/export?api_key=fake_url_secret_8842&X·Amz·Siqnaturo=deadbeef99887766";
        let m_ocr = det.detect(ocr_url, Preset::Balanced);
        let ocr_vals: Vec<&str> = m_ocr.iter().map(|x| &ocr_url[x.span.clone()]).collect();
        assert_eq!(ocr_vals, vec!["fake_url_secret_8842", "deadbeef99887766"]);

        let ocr_url_space = "https://api.acme-cloud.dev/v2/export?api_key=fake_url_secret_8842 X–Amz–Signature=deadbeef99887766";
        let m_ocr2 = det.detect(ocr_url_space, Preset::Balanced);
        let ocr_vals2: Vec<&str> = m_ocr2
            .iter()
            .map(|x| &ocr_url_space[x.span.clone()])
            .collect();
        assert_eq!(ocr_vals2, vec!["fake_url_secret_8842", "deadbeef99887766"]);

        let curl = "curl -u admin:fakePass42 --token cli_secret_tok_7788 https://internal.dev";
        let m = det.detect(curl, Preset::Balanced);
        let slices: Vec<&str> = m.iter().map(|x| &curl[x.span.clone()]).collect();
        assert_eq!(slices, vec!["admin:fakePass42", "cli_secret_tok_7788"]);

        // Harmless `-u origin` and env var references must not be flagged.
        assert_eq!(
            det.detect(
                "git push -u origin main --token $MY_TOKEN",
                Preset::Balanced
            ),
            Vec::new()
        );
        let url_short = "https://api.dev/get?sig=deadbeef1234&auth=bearer998877&key=abc12345";
        let m_short = det.detect(url_short, Preset::Balanced);
        let short_vals: Vec<&str> = m_short.iter().map(|x| &url_short[x.span.clone()]).collect();
        assert_eq!(short_vals, vec!["deadbeef1234", "bearer998877", "abc12345"]);

        // Bare `?key=ascending` and harmless param names should not be flagged.
        assert_eq!(
            det.detect(
                "https://docs.dev/search?key=ascending&author=alice123&design=modern99&signal=active123",
                Preset::Balanced
            ),
            Vec::new()
        );
    }

    #[test]
    fn skips_placeholders_and_minimal_preset() {
        let det = ContextDetector;
        assert_eq!(
            det.detect("API_SECRET=${MY_VAR}", Preset::Balanced),
            Vec::new()
        );
        assert_eq!(
            det.detect("API_SECRET=real_secret_123", Preset::Minimal),
            Vec::new()
        );
        assert_eq!(
            det.detect(
                "const API_KEY = placeholder;\nmax_tokens: 4096\ntoken_type: Bearer\nAWS_ACCESS_KEY_ID= API KEY",
                Preset::Balanced
            ),
            Vec::new()
        );
    }

    #[test]
    fn clipped_scheme_needs_an_isolated_host_and_port_after_the_mask() {
        for prefix in ["postgres:/,", "postgres:", "postgres: SECRET", "postgres:T"] {
            let row = format!("DATABASE_URL={prefix} db.test:5432/demo");
            assert_eq!(ContextDetector.detect(&row, Preset::Balanced), Vec::new());
        }
        for row in [
            "DATABASE_URL=postgres:fake_demo db.test:5432/demo",
            "DATABASE_URL=postgres:T",
            "PASSWORD=postgres:T db.test:5432/demo",
            "DATABASE_URL=postgres:T fake@db.test:5432/demo",
            "DATABASE_URL=postgres://fake:fake@db.test:5432/demo",
        ] {
            assert!(
                !ContextDetector.detect(row, Preset::Balanced).is_empty(),
                "{row}"
            );
        }
    }

    #[test]
    fn skips_harmless_keys_and_label_chips() {
        let det = ContextDetector;
        for safe in [
            "API_TOKEN=placeho lder",
            "API_TOKEN=place holder",
            "AWS_ACCESS_KEY_ID=APIKEY",
            "AWS_ACCESS_KEY_ID=API KEY",
            "DATABASE_URL=postgres://",
            "DATABASE_URL=postgres:/",
            "max_tokens: 4096",
            "token_type: bearer",
            "public_key: ssh-ed25519",
        ] {
            assert_eq!(det.detect(safe, Preset::Balanced), Vec::new(), "{safe}");
        }
    }
}
