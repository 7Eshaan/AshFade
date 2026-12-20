//! PII and host-identity detectors: emails, phones, IPs, MACs, credit cards (Luhn),
//! IBANs (mod-97), terminal prompts (`user@host`), and home-directory paths.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use regex::Regex;

use crate::detect::checksum::{iban_mod97_valid, luhn_valid};
use crate::detect::{Confidence, Detector, Preset, SecretKind, TextMatch};

static EMAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    // Allow OCR digit-lookalike `0`/`1` inside short TLDs (e.g. `.i0` or `.10` for `.io`)
    // checked below against the host label to avoid IP/version false positives.
    Regex::new(r"\b([A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z01]{2,24})\b")
        .expect("valid email regex")
});

// OCR can replace @ with a round glyph, drop `_`/`=`, or split punctuation into separate
// words. Only relax the address shape after an explicit email field label.
// Keep offsets in the original document and never consume a neighboring row.
static EMAIL_FIELD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im)(?:^|[\s{,"'_.-])((?:[a-z_][a-z0-9_.-]*)?e[ _-]?ma[i1l][l1i](?:[_ -]address)?)["']?([ \t]*[=:]+[ \t]*|[ \t]*[-–—][ \t]*|[ \t]+)["']?([a-z0-9_%+]+(?:[ \t]*[.@＠©®?·–—,-][ \t]*[a-z0-9_%+]+)+)"#,
    )
    .expect("valid email field regex")
});

static IPV4_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})\b").expect("valid ipv4 regex")
});

static IPV6_RE: LazyLock<Regex> = LazyLock::new(|| {
    // Include compressed leading/trailing groups and embedded IPv4. The
    // standard parser + boundary checks below reject MACs, timestamps, and C++/Rust `::` paths.
    Regex::new(r"(?:[0-9a-fA-F]{1,4}:|::)[0-9a-fA-F:]*:[0-9a-fA-F:.]*|::[0-9a-fA-F:.]+")
        .expect("valid ipv6 regex")
});

static MAC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([0-9A-Fa-f]{2}(?:[:-][0-9A-Fa-f]{2}){5})\b").expect("valid mac regex")
});

static PHONE_RE: LazyLock<Regex> = LazyLock::new(|| {
    // International E.164 (`+1 415-555-0199`) or formatted North American/standard phones.
    Regex::new(r"(?:^|[\s(:=])(\+\d{1,3}[\s.-]?\(?\d{2,4}\)?[\s.-]?\d{3,4}[\s.-]?\d{3,4}|\(\d{3}\)\s?\d{3}[-.\s]\d{4}|\b\d{3}[-.]\d{3}[-.]\d{4}\b)")
        .expect("valid phone regex")
});

static CARD_CANDIDATE_RE: LazyLock<Regex> = LazyLock::new(|| {
    // Match standard grouped payment cards (4-4-4-4, 4-4-4-4-3, Amex 4-6-5) or contiguous 13-19 digits,
    // avoiding space-separated single-digit table rows (`1 2 3 4 ...`).
    Regex::new(r"\b(\d{4}(?:[ -]\d{4}){2,3}(?:[ -]\d{1,4})?|\d{4}[ -]\d{6}[ -]\d{5}|\d{13,19})\b")
        .expect("valid card candidate regex")
});

static IBAN_CANDIDATE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([A-Z]{2}\d{2}(?:[ -]?[A-Z0-9]{4}){2,7}(?:[ -]?[A-Z0-9]{1,4})?)\b")
        .expect("valid iban candidate regex")
});

/// Matches `/Users/<name>/...`, `/home/<name>/...`, or `C:\Users\<name>\...`.
/// Captures group 1: the username segment only.
static HOME_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:/(?:Users|home)/|[A-Za-z]:[/\\]Users[/\\])([A-Za-z0-9._-]{2,32})(?:[/\\"'\s,;)]|$)"#)
        .expect("valid home path regex")
});

/// Matches shell prompt `user@hostname:~` / `user@hostname:/path` / `user@hostname$` (not package
/// specs like `react@latest` or emails with a `.tld`).
static TERMINAL_PROMPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?m)(?:^|[ \t])([a-z_][a-z0-9._-]{1,31}@[a-zA-Z0-9][a-zA-Z0-9-]{1,62})(?::(?:~|/|\S*[$#%])|[ \t]*[$#%]|[ \t]+~)",
    )
    .expect("valid terminal prompt regex")
});

/// Detects personal information, network addresses, financial numbers, and host/user paths.
#[derive(Debug, Default, Clone, Copy)]
pub struct PiiDetector;

impl Detector for PiiDetector {
    fn name(&self) -> &'static str {
        "pii"
    }

    fn detect(&self, text: &str, preset: Preset) -> Vec<TextMatch> {
        if preset == Preset::Minimal {
            return Vec::new();
        }

        let mut matches = Vec::new();
        detect_emails_and_phones(text, &mut matches);
        detect_network_addresses(text, &mut matches);
        detect_financial(text, &mut matches);
        detect_host_identities(text, &mut matches);
        matches
    }
}

fn detect_emails_and_phones(text: &str, matches: &mut Vec<TextMatch>) {
    if text.contains('@') {
        for caps in EMAIL_RE.captures_iter(text) {
            if let Some(m) = caps.get(1) {
                // Skip `user:pass@host` inside URLs / DB connection strings (handled by `ContextDetector`).
                let prefix = text[..m.start()]
                    .rsplit(char::is_whitespace)
                    .next()
                    .unwrap_or_default();
                if prefix.rsplit_once("://").is_some_and(|(_, authority)| {
                    authority.contains(':') && !authority.contains(['/', '?', '#', '@'])
                }) {
                    continue;
                }
                let email = m.as_str();
                let (host_prefix, tld) = email.rsplit_once('.').unwrap_or(("", ""));
                let host_label = host_prefix.rsplit_once('@').map_or("", |(_, h)| h);
                let is_ocr_io = tld == "10"
                    && host_label.len() >= 3
                    && host_label.bytes().any(|b| b.is_ascii_alphabetic())
                    && !(host_label.starts_with(['v', 'V'])
                        && host_label[1..].bytes().all(|b| b.is_ascii_digit()));
                if tld.bytes().any(|b| b.is_ascii_alphabetic()) || is_ocr_io {
                    matches.push(TextMatch {
                        span: m.start()..m.end(),
                        kind: SecretKind::Email,
                        confidence: Confidence::High,
                        reason: "Email address".into(),
                    });
                }
            }
        }
    }

    for caps in EMAIL_FIELD_RE.captures_iter(text) {
        let (Some(key), Some(sep), Some(value)) = (caps.get(1), caps.get(2), caps.get(3)) else {
            continue;
        };
        let mut raw = value.as_str();
        // Avoid consuming the next `key=` token in comma-separated lists like `email=a@b.io,next=1`.
        if text[value.end()..].starts_with(['=', ':'])
            && let Some(comma_idx) = raw.rfind(',')
        {
            raw = &raw[..comma_idx];
        }
        raw = raw.trim_end_matches(['.', '-', ',', ' ', '\t']);
        let has_at = raw.contains(['@', '＠', '©', '®']);
        let has_assign_sep = sep.as_str().contains(['=', ':']);
        let env_style_key = key.as_str().contains('_')
            && key
                .as_str()
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        let valid_shape = if has_assign_sep || env_style_key {
            has_at || (raw.contains('.') && raw.len() >= 6)
        } else {
            has_at
        };
        if raw.is_empty() || super::context::is_placeholder_value(raw) || !valid_shape {
            continue;
        }
        let span = value.start()..(value.start() + raw.len());
        if matches.iter().any(|m| {
            m.kind == SecretKind::Email
                && (m.span.start == span.start
                    || (m.span.start <= span.start && span.end <= m.span.end))
        }) {
            continue;
        }
        matches.push(TextMatch {
            span,
            kind: SecretKind::Email,
            confidence: Confidence::Medium,
            reason: "Address in an email field".into(),
        });
    }

    for caps in PHONE_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let raw = m.as_str();
            let digit_count = raw.bytes().filter(u8::is_ascii_digit).count();
            if (10..=15).contains(&digit_count) {
                matches.push(TextMatch {
                    span: m.start()..m.end(),
                    kind: SecretKind::Phone,
                    confidence: Confidence::Medium,
                    reason: "Phone number".into(),
                });
            }
        }
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn detect_network_addresses(text: &str, matches: &mut Vec<TextMatch>) {
    if text.contains('.') {
        for caps in IPV4_RE.captures_iter(text) {
            if let Some(m) = caps.get(1)
                && m.as_str().parse::<Ipv4Addr>().is_ok()
            {
                matches.push(TextMatch {
                    span: m.start()..m.end(),
                    kind: SecretKind::NetworkAddress,
                    confidence: Confidence::Medium,
                    reason: "IPv4 address".into(),
                });
            }
        }
    }

    if text.contains(':') {
        let bytes = text.as_bytes();
        for m in IPV6_RE.find_iter(text) {
            let address = m.as_str().trim_end_matches('.');
            let end = m.start() + address.len();
            // Reject Rust/C++ namespace paths (`Default::default()`, `std::fs::File`, `Vec::from`).
            if m.start() > 0 && is_ident_byte(bytes[m.start() - 1]) {
                continue;
            }
            if end < bytes.len() && (is_ident_byte(bytes[end]) || bytes[end] == b':') {
                continue;
            }
            // For short `::` forms (<= 2 colons, e.g. `::add`, `dead::beef`, `a::b`), require at
            // least one digit so standalone global-scope C++/Rust identifiers are not flagged.
            let colon_count = address.bytes().filter(|&b| b == b':').count();
            if colon_count <= 2 && !address.bytes().any(|b| b.is_ascii_digit()) {
                continue;
            }
            if address.parse::<Ipv6Addr>().is_ok() {
                matches.push(TextMatch {
                    span: m.start()..end,
                    kind: SecretKind::NetworkAddress,
                    confidence: Confidence::Medium,
                    reason: "IPv6 address".into(),
                });
            }
        }
    }

    if text.contains([':', '-']) {
        for caps in MAC_RE.captures_iter(text) {
            if let Some(m) = caps.get(1) {
                matches.push(TextMatch {
                    span: m.start()..m.end(),
                    kind: SecretKind::NetworkAddress,
                    confidence: Confidence::Medium,
                    reason: "MAC address".into(),
                });
            }
        }
    }
}

fn detect_financial(text: &str, matches: &mut Vec<TextMatch>) {
    for caps in CARD_CANDIDATE_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let raw = m.as_str().trim_end_matches([' ', '-']);
            let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
            if luhn_valid(&digits) {
                matches.push(TextMatch {
                    span: m.start()..(m.start() + raw.len()),
                    kind: SecretKind::Financial,
                    confidence: Confidence::High,
                    reason: "Payment card number (Luhn-validated)".into(),
                });
            }
        }
    }

    for caps in IBAN_CANDIDATE_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let compact: String = m
                .as_str()
                .chars()
                .filter(|c| !matches!(c, ' ' | '-'))
                .collect();
            if iban_mod97_valid(&compact) {
                matches.push(TextMatch {
                    span: m.start()..m.end(),
                    kind: SecretKind::Financial,
                    confidence: Confidence::High,
                    reason: "IBAN account number (mod-97 validated)".into(),
                });
            }
        }
    }
}

fn detect_host_identities(text: &str, matches: &mut Vec<TextMatch>) {
    for caps in HOME_PATH_RE.captures_iter(text) {
        if let Some(user) = caps.get(1) {
            let name = user.as_str();
            // Skip generic system names and Kakusu's own redaction chip labels.
            let generic = [
                "shared", "public", "default", "guest", "runner", "root", "path", "redacted",
            ]
            .iter()
            .any(|g| name.eq_ignore_ascii_case(g));
            if !generic {
                matches.push(TextMatch {
                    span: user.start()..user.end(),
                    kind: SecretKind::HostPath,
                    confidence: Confidence::Medium,
                    reason: "Local username in home directory path".into(),
                });
            }
        }
    }

    if text.contains('@') {
        for caps in TERMINAL_PROMPT_RE.captures_iter(text) {
            if let Some(m) = caps.get(1) {
                // If followed by `.tld`, it's an email (already handled above).
                let after = &text[m.end()..];
                let host = m.as_str().rsplit_once('@').map_or("", |(_, h)| h);
                if !after.starts_with('.') && !host.eq_ignore_ascii_case("localhost") {
                    matches.push(TextMatch {
                        span: m.start()..m.end(),
                        kind: SecretKind::HostPath,
                        confidence: Confidence::Medium,
                        reason: "Terminal `user@hostname` identity".into(),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PiiDetector;
    use crate::detect::{Detector, Preset, SecretKind};

    #[test]
    fn url_credentials_are_handled_by_context_but_query_and_path_emails_are_pii() {
        let text = "postgres://admin:demo@db.test/users/dev@widget.test?to=qa@widget.test";
        let found: Vec<_> = PiiDetector
            .detect(text, Preset::Balanced)
            .into_iter()
            .map(|m| &text[m.span])
            .collect();
        assert_eq!(found, ["dev@widget.test", "qa@widget.test"]);
    }

    #[test]
    fn damaged_email_requires_a_label_and_stays_inside_the_value() {
        for address in [
            "fake.dev0widget.test",
            "fake.dev @ widget . test",
            "fake.dev＠widget–corp.test",
            "fake.dev©widget-corp.test",
            "fake,dev@widget-corp,test",
            "fake.dev@widget.test",
            "fake.dev@widget-corp.10",
        ] {
            let text = format!("✓ ADMIN_EMAIL={address} PORT=8000");
            let found = PiiDetector.detect(&text, Preset::Balanced);
            assert_eq!(found.len(), 1, "{text} -> {found:?}");
            assert_eq!(found[0].kind, SecretKind::Email);
            assert_eq!(&text[found[0].span.clone()], address);
            assert_eq!(PiiDetector.detect(&text, Preset::Minimal), Vec::new());
        }
        for line in [
            "ADMINEMAIL=fake.dev0widget.test",
            "ADMIN_EMAIL-fake.dev0widget.test",
            "ADMIN_EMAIL fake.dev@widget-corp.10",
        ] {
            let found = PiiDetector.detect(line, Preset::Balanced);
            assert_eq!(found.len(), 1, "{line} -> {found:?}");
            assert_eq!(found[0].kind, SecretKind::Email);
        }
        for safe in [
            "EMAIL_ENABLED=true",
            "EMAIL=\nwidget.test",
            "FILE=report.csv",
            "EMAIL=redacted",
            "email-template.html",
            "email me at work.today",
            "pkg@v1.10",
        ] {
            assert_eq!(
                PiiDetector.detect(safe, Preset::Balanced),
                Vec::new(),
                "{safe}"
            );
        }
    }

    #[test]
    fn email_after_multibyte_space_has_valid_byte_offsets() {
        let text = "Owner:\u{2003}dev@widget.test";
        let found = PiiDetector.detect(text, Preset::Balanced);
        assert_eq!(&text[found[0].span.clone()], "dev@widget.test");
    }

    #[test]
    fn detects_emails_ips_macs_cards_ibans_and_paths() {
        let det = PiiDetector;

        let text = "\
contact: alice.dev@acme-corp.io
server: 203.0.113.42
mac: AA:BB:CC:DD:EE:FF
card: 4242 4242 4242 4242
iban: DE89 3704 0044 0532 0130 00
path: /Users/jdoe/Developer/secret-app
prompt: jdoe@workstation-01:~/proj$ ls
phone: +1 415-555-0199
";
        let found = det.detect(text, Preset::Balanced);
        let kinds: Vec<SecretKind> = found.iter().map(|m| m.kind).collect();
        assert!(kinds.contains(&SecretKind::Email));
        assert!(kinds.contains(&SecretKind::NetworkAddress));
        assert!(kinds.contains(&SecretKind::Financial));
        assert!(kinds.contains(&SecretKind::HostPath));
        assert!(kinds.contains(&SecretKind::Phone));

        // Verify home path redacts ONLY `jdoe`, keeping `/Users/` and `/Developer/...`.
        let path_match = found
            .iter()
            .find(|m| &text[m.span.clone()] == "jdoe")
            .expect("should redact username segment in /Users/jdoe/");
        assert_eq!(path_match.kind, SecretKind::HostPath);
    }

    #[test]
    fn detects_compressed_ipv6_addresses_and_paths_at_line_breaks() {
        let text =
            "[::1] 2001:db8:: 2001:db8::42. [::ffff:203.0.113.42] 12:30:59 /home/fakeuser\nnext";
        let found: Vec<_> = PiiDetector
            .detect(text, Preset::Balanced)
            .into_iter()
            .map(|m| &text[m.span])
            .collect();
        for needle in [
            "::1",
            "2001:db8::",
            "2001:db8::42",
            "::ffff:203.0.113.42",
            "fakeuser",
        ] {
            assert!(found.contains(&needle), "{found:?}");
        }
        assert!(!found.contains(&"12:30:59"));
    }

    #[test]
    fn rejects_invalid_luhn_and_invalid_ipv4() {
        let det = PiiDetector;
        let text = "not-a-card: 4242 4242 4242 4243 and bad-ip: 999.1.2.3";
        let found = det.detect(text, Preset::Balanced);
        assert_eq!(found, Vec::new());
    }

    #[test]
    fn ignores_rust_cpp_paths_and_package_version_specs() {
        let code = "\
let x = Default::default();
use std::fs::File;
let v = Vec::from(String::clone(&s));
let e = Result::Err(crate::detect::allowlist);
dead::beef foo::bar ::add
npm install react@latest vite@beta node@20 cargo@nightly image@sha256:abc
root@localhost:~$ echo ok
HOME=\"/Users/alice\" c:\\users\\bob\\file
";
        let found: Vec<_> = PiiDetector
            .detect(code, Preset::Balanced)
            .into_iter()
            .map(|m| &code[m.span])
            .collect();
        assert_eq!(found, vec!["alice", "bob"]);
    }
}
