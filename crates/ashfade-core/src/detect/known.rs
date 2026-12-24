//! Known-format secret detectors (prefix + shape rules modeled on public token formats).

use std::sync::LazyLock;

use aho_corasick::AhoCorasick;
use regex::Regex;

use crate::detect::{Confidence, Detector, Preset, SecretKind, TextMatch};

struct KnownRule {
    kind: SecretKind,
    confidence: Confidence,
    reason: &'static str,
    /// Optional capture group index to redact instead of the whole match (e.g., Bearer token).
    capture_group: usize,
    regex: Regex,
}

/// Fast multi-pattern prefilter: if none of these prefixes appear anywhere in `text`,
/// skip running the known-format regexes entirely.
static PREFILTER: LazyLock<AhoCorasick> = LazyLock::new(|| {
    AhoCorasick::new([
        "AKIA",
        "AK1A",
        "AKlA",
        "ASIA",
        "ABIA",
        "ACCA",
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxa-",
        "xoxp-",
        "xoxr-",
        "xoxs-",
        "sk_live_",
        "rk_live_",
        "sk_test_",
        "rk_test_",
        "whsec_",
        "sk_",
        "rk_",
        "sk-ant-",
        "sk-proj-",
        "sk-svcacct-",
        "sk-",
        "xai-",
        "xa?-",
        "xa1-",
        "xal-",
        "gsk_",
        "re_",
        "sbp_",
        "sb_secret_",
        "lin_api_",
        "pypi-",
        "dop_v1_",
        "doo_v1_",
        "dor_v1_",
        "AIza",
        "GOCSPX-",
        "ya29.",
        "hf_",
        "npm_",
        "SG.",
        "SK",
        "eyJ",
        "PRIVATE KEY-----",
    ])
    .expect("valid static prefilter patterns")
});

/// Case-insensitive prefilter for HTTP headers, webhooks, OCR-spaced Stripe keys, and Azure keys.
static CI_PREFILTER: LazyLock<AhoCorasick> = LazyLock::new(|| {
    AhoCorasick::builder()
        .ascii_case_insensitive(true)
        .build([
            "sklive",
            "rklive",
            "skiive",
            "rkiive",
            "sk live",
            "rk live",
            "sk iive",
            "rk iive",
            "sktest",
            "rktest",
            "sk test",
            "rk test",
            "bearer",
            "authorization",
            "api-key",
            "key=", // Also covers AccountKey.
            "key:",
            "key ",
            "key\t",
            "hooks.slack.com/services/",
            "/api/webhooks/",
        ])
        .expect("valid static case-insensitive prefilter patterns")
});

static RULES: LazyLock<Vec<KnownRule>> = LazyLock::new(|| {
    let defs: &[(&str, SecretKind, Confidence, &str, usize)] = &[
        // AWS Access Key ID (IAM, STS, AWS Organizations, etc.)
        (
            r"\b((?:AK[I1l]A|ASIA|ABIA|ACCA)[0-9A-Z]{16})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "AWS access key ID (`AKIA`/`ASIA` + 16 chars)",
            1,
        ),
        // Truncated access key in a UI. Require an explicit truncation marker.
        (
            r"\b((?:AK[I1l]A|ASIA|ABIA|ACCA)[0-9A-Za-z]{8,15})[ \t]*(?:…|[.·•․∙。]+(?:\s|$))",
            SecretKind::ApiKey,
            Confidence::Medium,
            "Truncated AWS access key ID",
            1,
        ),
        // OCR can drop a trailing ellipsis entirely. Require a key label
        // and a truncated ID occupying the rest of that same row.
        (
            r"(?m)\b(?i:key)[ \t]*[:=][ \t]*((?:AK[I1l]A|ASIA|ABIA|ACCA)[0-9A-Za-z]{8,15})[ \t]*\r?$",
            SecretKind::ApiKey,
            Confidence::Medium,
            "Labeled AWS access key fragment",
            1,
        ),
        // GitHub tokens (classic + fine-grained)
        (
            r"\b(github_pat_[A-Za-z0-9_]{22,255})\b",
            SecretKind::Token,
            Confidence::High,
            "GitHub fine-grained personal access token (`github_pat_`)",
            1,
        ),
        (
            r"\b(gh[pous]_[A-Za-z0-9]{30,255})\b",
            SecretKind::Token,
            Confidence::High,
            "GitHub access token (`ghp_`/`gho_`/`ghs_`/`ghu_`)",
            1,
        ),
        // GitLab personal access token
        (
            r"\b(glpat-[A-Za-z0-9_-]{20,64})\b",
            SecretKind::Token,
            Confidence::High,
            "GitLab personal access token (`glpat-`)",
            1,
        ),
        // Slack tokens
        (
            r"\b(xox[baprs]-[0-9A-Za-z-]{10,255})\b",
            SecretKind::Token,
            Confidence::High,
            "Slack API token (`xox[baprs]-`)",
            1,
        ),
        // Stripe live / restricted keys (tolerates OCR splitting `_` into space or `l`/`L`)
        (
            r"\b((?:sk|rk)[_ ]?[lLI]ive[_ ]?[0-9A-Za-z]{16,128})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Stripe live API key (`sk_live_`/`rk_live_`)",
            1,
        ),
        // Stripe test keys
        (
            r"\b((?:sk|rk)[_ ]?test[_ ]?[0-9A-Za-z]{16,128})\b",
            SecretKind::ApiKey,
            Confidence::Medium,
            "Stripe test API key (`sk_test_`/`rk_test_`)",
            1,
        ),
        // Stripe webhook signing secret
        (
            r"\b(whsec_[A-Za-z0-9]{24,128})\b",
            SecretKind::Token,
            Confidence::High,
            "Stripe webhook signing secret (`whsec_`)",
            1,
        ),
        // Anthropic API keys (must precede generic OpenAI `sk-`)
        (
            r"\b(sk-ant-[A-Za-z0-9_-]{20,255})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Anthropic API key (`sk-ant-`)",
            1,
        ),
        // OpenAI project / service-account / legacy keys
        (
            r"\b(sk-(?:proj|svcacct)-[A-Za-z0-9_-]{20,255})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "OpenAI API key (`sk-proj-`/`sk-svcacct-`)",
            1,
        ),
        (
            r"\b(sk-[A-Za-z0-9]{20,128})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "OpenAI API key (`sk-`)",
            1,
        ),
        // xAI / Grok API keys (tolerates OCR `i` -> `?`/`1`/`l` on monospace fonts)
        (
            r"\b(xa[i1l?]-[A-Za-z0-9_-]{32,128})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "xAI API key (`xai-`)",
            1,
        ),
        // Groq API keys
        (
            r"\b(gsk_[A-Za-z0-9]{32,128})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Groq API key (`gsk_`)",
            1,
        ),
        // Resend API keys
        (
            r"\b(re_[A-Za-z0-9_]{24,64})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Resend API key (`re_`)",
            1,
        ),
        // Supabase personal access token & secret key (never flags publishable keys)
        (
            r"\b(sbp_[A-Za-z0-9]{32,64}|sb_secret_[A-Za-z0-9_-]{24,128})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Supabase secret key / access token (`sbp_`/`sb_secret_`)",
            1,
        ),
        // Linear API keys
        (
            r"\b(lin_api_[A-Za-z0-9]{32,64})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Linear API key (`lin_api_`)",
            1,
        ),
        // PyPI API tokens
        (
            r"\b(pypi-[A-Za-z0-9_-]{32,256})\b",
            SecretKind::Token,
            Confidence::High,
            "PyPI API token (`pypi-`)",
            1,
        ),
        // DigitalOcean personal / OAuth / refresh tokens
        (
            r"\b(do[por]_v1_[0-9a-f]{64})\b",
            SecretKind::Token,
            Confidence::High,
            "DigitalOcean API token (`do[por]_v1_`)",
            1,
        ),
        // Google API keys & OAuth credentials (no trailing `\b` because `-` is valid at the end)
        (
            r"\b(AIza[0-9A-Za-z_-]{35})",
            SecretKind::ApiKey,
            Confidence::High,
            "Google API key (`AIza` + 35 chars)",
            1,
        ),
        (
            r"\b(GOCSPX-[A-Za-z0-9_-]{24,48})",
            SecretKind::Token,
            Confidence::High,
            "Google OAuth client secret (`GOCSPX-`)",
            1,
        ),
        (
            r"\b(ya29\.[A-Za-z0-9._-]{30,256})",
            SecretKind::Token,
            Confidence::High,
            "Google OAuth access token (`ya29.`)",
            1,
        ),
        // Hugging Face tokens
        (
            r"\b(hf_[A-Za-z0-9]{20,64})\b",
            SecretKind::Token,
            Confidence::High,
            "Hugging Face access token (`hf_`)",
            1,
        ),
        // npm access tokens
        (
            r"\b(npm_[A-Za-z0-9]{30,64})\b",
            SecretKind::Token,
            Confidence::High,
            "npm access token (`npm_`)",
            1,
        ),
        // SendGrid API keys
        (
            r"\b(SG\.[A-Za-z0-9_-]{16,32}\.[A-Za-z0-9_-]{32,64})",
            SecretKind::ApiKey,
            Confidence::High,
            "SendGrid API key (`SG.`)",
            1,
        ),
        // Twilio API Key SID
        (
            r"\b(SK[0-9a-fA-F]{32})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Twilio API key (`SK` + 32 hex chars)",
            1,
        ),
        // JSON Web Tokens (JWT)
        (
            r"\b(eyJ[A-Za-z0-9_-]{6,}\.eyJ[A-Za-z0-9_-]{6,}\.[A-Za-z0-9_-]{6,})",
            SecretKind::Token,
            Confidence::High,
            "JSON Web Token (JWT `eyJ...`)",
            1,
        ),
        // Multi-line PEM private key block (complete)
        (
            r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]+?-----END [A-Z0-9 ]*PRIVATE KEY-----",
            SecretKind::PrivateKey,
            Confidence::High,
            "PEM private key block",
            0,
        ),
        // Truncated PEM private key (if END marker scrolled off-screen)
        (
            r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?:\r?\n[A-Za-z0-9+/=]{16,}){1,}",
            SecretKind::PrivateKey,
            Confidence::High,
            "PEM private key block (truncated)",
            0,
        ),
        // Slack incoming webhook URL — redact the secret workspace/bot/token path
        (
            r"https?://hooks\.slack\.com/services/(T[A-Z0-9]{8,}/B[A-Z0-9]{8,}/[A-Za-z0-9]{20,})",
            SecretKind::Token,
            Confidence::High,
            "Slack incoming webhook URL secret",
            1,
        ),
        // Discord webhook URL — redact the webhook token segment only
        (
            r"https?://(?:canary\.|ptb\.)?discord(?:app)?\.com/api/webhooks/\d{16,22}/([A-Za-z0-9_-]{40,128})",
            SecretKind::Token,
            Confidence::High,
            "Discord webhook token",
            1,
        ),
        // Azure Storage AccountKey in connection strings — redact the base64 key value only
        (
            r"(?i)\bAccountKey=([A-Za-z0-9+/=]{32,128})",
            SecretKind::ApiKey,
            Confidence::High,
            "Azure Storage `AccountKey` secret",
            1,
        ),
    ];

    defs.iter()
        .map(
            |&(pattern, kind, confidence, reason, capture_group)| KnownRule {
                kind,
                confidence,
                reason,
                capture_group,
                regex: Regex::new(pattern).expect("valid known-format regex"),
            },
        )
        .collect()
});

// Vision can split the prefix itself or read a clipped identifier as several
// words. Keep original byte offsets for localization and never join rows.
static KEY_ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?m)^[ \t]*(?i:key)[ \t]*[:=][ \t]*",
        r"([A-Za-z0-9|][A-Za-z0-9| \t]{8,38}[A-Za-z0-9|])[ \t]*",
        r"((?:[.…⋯·•․∙。][ \t]*)+)?\r?$",
    ))
    .expect("valid key row regex")
});

fn detect_key_rows(text: &str, matches: &mut Vec<TextMatch>) {
    let mut rows = KEY_ROW.captures_iter(text).peekable();
    if rows.peek().is_none() {
        return;
    }
    let covered: std::collections::HashSet<_> = matches.iter().map(|m| m.span.clone()).collect();
    for caps in rows {
        let Some(value) = caps.get(1) else { continue };
        if covered.contains(&value.range()) {
            continue;
        }
        let compact: String = value.as_str().split_ascii_whitespace().collect();
        if !(10..=20).contains(&compact.len()) {
            continue;
        }
        // Without a truncation mark, require a recognizable cloud key prefix.
        // With one, tolerate prefix errors only for uppercase identifier shapes.
        let cloud_prefix = matches!(
            &compact.as_bytes()[..4],
            [b'A', b'K' | b'S' | b'B', b'I' | b'1' | b'l' | b'|', b'A'] | b"ACCA"
        );
        let clipped_id = caps.get(2).is_some()
            && compact.bytes().filter(u8::is_ascii_uppercase).count() >= 6
            && !super::context::is_placeholder_value(&compact);
        if cloud_prefix || clipped_id {
            matches.push(TextMatch {
                span: value.range(),
                kind: SecretKind::ApiKey,
                confidence: Confidence::Medium,
                reason: "Labeled access key fragment".into(),
            });
        }
    }
}

static DISCORD_BOT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([MN][A-Za-z0-9]{23,27}\.[A-Za-z0-9_-]{6}\.[A-Za-z0-9_-]{25,40})")
        .expect("valid Discord bot token regex")
});

static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:((?:Proxy-)?Authorization[ \t]*:[ \t]*(?:Bearer|Basic|Token|ApiKey))[ \t]+|(?:x-api-key|api-key)[ \t]*:[ \t]*)([A-Za-z0-9._~+/?=!#%&*^@-][A-Za-z0-9._~+/?=!#$%&*^@:-]{5,})")
        .expect("valid HTTP credential header regex")
});

fn detect_headers(text: &str, matches: &mut Vec<TextMatch>) {
    for caps in HEADER.captures_iter(text) {
        let Some(value) = caps.get(2) else { continue };
        let short = value.len() < 12;
        let basic = caps.get(1).is_some_and(|h| {
            let s = h.as_str();
            s.len() >= 5 && s[s.len() - 5..].eq_ignore_ascii_case("basic")
        });
        if super::context::is_placeholder_value(value.as_str())
            || (short && !basic && !value.as_str().bytes().any(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let (kind, reason) = if caps.get(1).is_some() {
            (SecretKind::Token, "HTTP authorization credential")
        } else {
            (SecretKind::ApiKey, "HTTP `X-API-Key` header value")
        };
        let end = value.end() + continuation_len(&text[value.end()..]);
        matches.push(TextMatch {
            span: value.start()..end,
            kind,
            confidence: if short {
                Confidence::Medium
            } else {
                Confidence::High
            },
            reason: reason.into(),
        });
    }
}

/// Extend a credential only across immediately following, standalone token-like lines.
/// Keep the newline in the span so the locator emits separate boxes per row.
pub(super) fn continuation_len(tail: &str) -> usize {
    let mut consumed = 0;
    let mut lines = tail.split_inclusive('\n');
    let Some(first) = lines.next() else { return 0 };
    if !first.trim().is_empty() {
        return 0;
    }
    let mut offset = first.len();
    for line in lines {
        let token = line.trim();
        if token.len() < 12
            || !token.bytes().any(|b| b.is_ascii_digit())
            || !token.bytes().any(|b| b.is_ascii_alphabetic())
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~+/-=".contains(&b))
            || token.trim_end_matches('=').contains('=')
        {
            break;
        }
        consumed = offset + line.trim_end().len();
        offset += line.len();
    }
    consumed
}

// A prefix may be too short for any rule until the following row is joined.
// Reuse the existing format rules and return offsets in the original document.
fn detect_wrapped(text: &str, matches: &mut Vec<TextMatch>) {
    if !text.contains('\n') {
        return;
    }
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.trim_end().len();
        start += line.len();
        let first = line
            .trim_end()
            .rsplit([' ', '\t', '=', ':', '"', '\''])
            .next()
            .unwrap_or_default();
        if !(6..=256).contains(&first.len())
            || PREFILTER.find(first).is_none_or(|m| m.start() != 0)
            || RULES.iter().any(|rule| {
                rule.regex
                    .captures(first)
                    .and_then(|c| c.get(rule.capture_group))
                    .is_some_and(|m| m.range() == (0..first.len()))
            })
        {
            continue;
        }
        let mut joined = first.to_owned();
        let mut cursor = start;
        let mut wrapped = None;
        for row in text[start..].split_inclusive('\n').take(3) {
            let part = row.trim();
            if !(4..=256).contains(&part.len())
                || PREFILTER
                    .find(part)
                    .is_some_and(|m| m.start() == 0 && (m.end() - m.start()) >= 4)
                || !(part.bytes().any(|b| b.is_ascii_digit())
                    || part.bytes().all(|b| b.is_ascii_uppercase())
                    || (part.len() >= 12 && part.bytes().any(|b| b.is_ascii_uppercase())))
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            {
                break;
            }
            joined.push_str(part);
            if let Some(rule) = RULES.iter().find(|rule| {
                rule.regex
                    .captures(&joined)
                    .and_then(|c| c.get(rule.capture_group))
                    .is_some_and(|m| m.range() == (0..joined.len()))
            }) {
                wrapped = Some(TextMatch {
                    span: end - first.len()..cursor + row.trim_end().len(),
                    kind: rule.kind,
                    confidence: Confidence::Medium,
                    reason: rule.reason.into(),
                });
            }
            cursor += row.len();
        }
        matches.extend(wrapped);
    }
}

/// Detects well-known secret formats (cloud keys, `SaaS` tokens, JWTs, PEM blocks, Bearer headers).
#[derive(Debug, Default, Clone, Copy)]
pub struct KnownFormatDetector;

impl Detector for KnownFormatDetector {
    fn name(&self) -> &'static str {
        "known_formats"
    }

    fn detect(&self, text: &str, _preset: Preset) -> Vec<TextMatch> {
        let has_prefix = PREFILTER.find(text).is_some();
        let has_ci_prefix = CI_PREFILTER.find(text).is_some();
        let maybe_discord = text.contains('.');
        if !has_prefix && !has_ci_prefix && !maybe_discord {
            return Vec::new();
        }

        let mut matches = Vec::new();
        if has_ci_prefix {
            detect_headers(text, &mut matches);
        }
        if has_prefix {
            detect_wrapped(text, &mut matches);
        }
        if has_prefix || has_ci_prefix {
            for rule in RULES.iter() {
                for caps in rule.regex.captures_iter(text) {
                    if let Some(m) = caps.get(rule.capture_group) {
                        matches.push(TextMatch {
                            span: m.range(),
                            kind: rule.kind,
                            confidence: rule.confidence,
                            reason: rule.reason.to_string(),
                        });
                    }
                }
            }
        }
        if has_ci_prefix {
            detect_key_rows(text, &mut matches);
        }
        // Discord bot tokens lack a fixed prefix; run only their single regex when `.` is present.
        if maybe_discord {
            for caps in DISCORD_BOT_RE.captures_iter(text) {
                if let Some(m) = caps.get(1) {
                    matches.push(TextMatch {
                        span: m.range(),
                        kind: SecretKind::Token,
                        confidence: Confidence::High,
                        reason: "Discord bot token".into(),
                    });
                }
            }
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::KnownFormatDetector;
    use crate::detect::{Detector, Preset, SecretKind};

    #[test]
    fn missing_stripe_separators_do_not_bypass_the_prefilter() {
        for prefix in ["sklive", "rkIive", "sktest", "rktest"] {
            let text = format!("{prefix}FakeStripeKey000000");
            let found = KnownFormatDetector.detect(&text, Preset::Minimal);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].span, 0..text.len());
        }
    }

    #[test]
    fn detects_documented_fake_cloud_and_saas_secrets() {
        let det = KnownFormatDetector;
        // Assemble hex-only synthetic tokens at runtime so GitHub push protection never
        // flags test fixtures as real Supabase (`sbp_`) or DigitalOcean (`dop_v1_`) secrets.
        let fake_supabase_pat = format!("{}_{}", "sbp", "0123456789abcdef0123456789abcdef01234567");
        let fake_do_token = format!("{}_{}", "dop_v1", "0123456789abcdef".repeat(4));
        let samples: Vec<(&str, SecretKind)> = vec![
            ("aws=AKIAIOSFODNN7EXAMPLE", SecretKind::ApiKey),
            (
                "ghp_1234567890abcdefghijklmnopqrstuvwx12",
                SecretKind::Token,
            ),
            (
                "github_pat_11AAAAAA0123456789_abcdef0123456789ABCDEF",
                SecretKind::Token,
            ),
            ("glpat-AbCdEfGhIjKlMnOpQrSt12", SecretKind::Token),
            (
                "xoxb-12345678901-123456789012-fakeSlackToken",
                SecretKind::Token,
            ),
            ("sk_live_51FakeStripeKey000000000000", SecretKind::ApiKey),
            ("sk_test_51FakeStripeTestKey0000000000", SecretKind::ApiKey),
            ("whsec_0123456789abcdefFakeWebhookSecret", SecretKind::Token),
            (
                "sk-ant-api03-FakeAnthropicKey0123456789abcdef",
                SecretKind::ApiKey,
            ),
            (
                "sk-proj-FakeOpenAiProjectKey0123456789abcdef",
                SecretKind::ApiKey,
            ),
            (
                "xai-FakeXaiGrokApiKey0123456789abcdefghijkl",
                SecretKind::ApiKey,
            ),
            (
                "gsk_FakeGroqApiKey0123456789abcdefghijklmnop",
                SecretKind::ApiKey,
            ),
            ("re_FakeResendApiKey0123456789abcd", SecretKind::ApiKey),
            (fake_supabase_pat.as_str(), SecretKind::ApiKey),
            (
                "sb_secret_FakeSupabaseSecretKey0123456789abcd",
                SecretKind::ApiKey,
            ),
            (
                "lin_api_FakeLinearApiKey0123456789abcdefghij",
                SecretKind::ApiKey,
            ),
            (
                "pypi-AgEIcHlwaS5vcmcFakePypiToken0123456789abcdef",
                SecretKind::Token,
            ),
            (fake_do_token.as_str(), SecretKind::Token),
            (
                "AIzaSyFakeGoogleApiKey01234567890123456",
                SecretKind::ApiKey,
            ),
            ("GOCSPX-FakeGoogleOAuthSecret012345678", SecretKind::Token),
            (
                "ya29.a0FakeGoogleOAuthAccessToken0123456789abcdef",
                SecretKind::Token,
            ),
            ("hf_FakeHuggingFaceToken0123456789abcd", SecretKind::Token),
            (
                "npm_FakeNpmAccessToken0123456789abcdef12",
                SecretKind::Token,
            ),
            (
                "SG.FakeSendGridPartOne123.FakeSendGridPartTwo0123456789abcdefghijklm",
                SecretKind::ApiKey,
            ),
            ("SK0123456789abcdef0123456789abcdef", SecretKind::ApiKey),
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.FakeSignature12345",
                SecretKind::Token,
            ),
        ];

        for (sample, expected_kind) in samples {
            let found = det.detect(sample, Preset::Minimal);
            assert!(
                found.iter().any(|m| m.kind == expected_kind),
                "expected {expected_kind:?} for sample `{sample}`, got {found:?}"
            );
        }
    }

    #[test]
    fn labeled_fragments_survive_ocr_gaps_and_damaged_prefixes() {
        let det = KnownFormatDetector;
        for (value, marker) in [
            ("AKIA IOSF ODNN", " . . ."),
            ("AK IAIO SFODNN", ""),
            ("AK|AIOSFODNN", "⋯"),
            ("AX1A1OSF0DNN", "..."),
            ("AKIAIOSFODN", "…"),
        ] {
            let row = format!("Key: {value}{marker}\nOther: normaltext");
            let found = det.detect(&row, Preset::Minimal);
            assert_eq!(found.len(), 1, "{row}");
            assert_eq!(&row[found[0].span.clone()], value);
        }
        for row in [
            "Key: normal text...",
            "Key: placeholder...",
            "Key: PLACEHOLDER...",
            "Key: AK IA...",
            "Key: \nAKIAIOSFODNN",
            "Sort key: ABCDEFGHIJK...",
            "Key: ABCDEFGHIJK",
        ] {
            assert_eq!(det.detect(row, Preset::Minimal), Vec::new(), "{row}");
        }
    }

    #[test]
    fn truncated_credentials_need_evidence_and_headers_stop_before_unrelated_lines() {
        let det = KnownFormatDetector;
        for marker in ["...", "…", " ···", " ...", ""] {
            let line = format!("Key: AKIAIOSFODNN{marker}");
            let matches = det.detect(&line, Preset::Minimal);
            assert_eq!(matches.len(), 1);
            assert_eq!(&line[matches[0].span.clone()], "AKIAIOSFODNN");
        }
        for value in ["AK1AIOSFODNN", "AKlAIOSFODNN", "AKIAiOSFODNN"] {
            let line = format!("Key: {value} …");
            let found = det.detect(&line, Preset::Minimal);
            assert_eq!(&line[found[0].span.clone()], value);
        }
        for line in [
            "AKIAIOSFODNN",
            "AKIAIOSF...",
            "Authorization: Bearer example",
            "X-API-Key: placeholder",
            "Bearer fake864",
            "Authorization: Bearer ${TOKEN}",
        ] {
            assert_eq!(det.detect(line, Preset::Balanced), Vec::new());
        }
        for after in [
            "Content-Type: application/json",
            "PUBLIC_PORT=8080",
            "some normal text",
            "\nextraLine99999",
        ] {
            let text = format!("Authorization: Bearer fake864\r\n  fakeContinuation5678\n{after}");
            let found = det.detect(&text, Preset::Minimal);
            assert_eq!(found.len(), 1);
            assert_eq!(
                &text[found[0].span.clone()],
                "fake864\r\n  fakeContinuation5678"
            );
        }
    }

    #[test]
    fn auth_schemes_keep_the_header_name_and_scheme() {
        for (header, value) in [
            ("Authorization: Basic", "ZmFrZTph"),
            ("Proxy-Authorization: Basic", "RmFrZTpmYWtlMTIz=="),
            ("AUTHORIZATION: Token", "fake1234.token+value"),
            ("Authorization: ApiKey", "fake?credential987"),
            ("X-API-Key:", "demo!#%$*@1234"),
        ] {
            let text = format!("{header} {value}\nContent-Type: text/plain");
            let got = KnownFormatDetector.detect(&text, Preset::Minimal);
            assert_eq!(got.len(), 1);
            assert_eq!(&text[got[0].span.clone()], value);
        }
    }

    #[test]
    fn split_prefix_needs_a_complete_known_format() {
        let text = "demo: AKIAIOSFOD\r\n  NN7EXAMPLE\nSettings";
        let matches = KnownFormatDetector.detect(text, Preset::Minimal);
        assert_eq!(matches.len(), 1);
        assert_eq!(&text[matches[0].span.clone()], "AKIAIOSFOD\r\n  NN7EXAMPLE");
        for bad in [
            "AKIAIOSFOD\nPUBLIC_PORT=8080",
            "AKIAIOSFOD\n\nNN7EXAMPLE",
            "ghp_fake\nSettings",
        ] {
            assert_eq!(KnownFormatDetector.detect(bad, Preset::Minimal), Vec::new());
        }
    }

    #[test]
    fn bearer_redacts_only_token_value() {
        let det = KnownFormatDetector;
        let line = "Authorization: Bearer super_secret_bearer_token_999";
        let found = det.detect(line, Preset::Minimal);
        assert_eq!(found.len(), 1);
        assert_eq!(
            &line[found[0].span.clone()],
            "super_secret_bearer_token_999"
        );
    }

    #[test]
    fn pem_private_key_block_detected_across_lines() {
        let det = KnownFormatDetector;
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEAfakekeydata1234567890\n-----END RSA PRIVATE KEY-----";
        let found = det.detect(pem, Preset::Minimal);
        assert!(found.iter().any(|m| m.kind == SecretKind::PrivateKey));
    }

    #[test]
    fn webhook_headers_and_azure_redact_secret_segment_only() {
        let det = KnownFormatDetector;

        let slack =
            "https://hooks.slack.com/services/T00000000/B00000000/FakeSlackWebhookSecret1234";
        let found = det.detect(slack, Preset::Minimal);
        assert_eq!(found.len(), 1);
        assert_eq!(
            &slack[found[0].span.clone()],
            "T00000000/B00000000/FakeSlackWebhookSecret1234"
        );

        let discord = "https://discord.com/api/webhooks/123456789012345678/FakeDiscordWebhookToken0123456789abcdefghijklmnop";
        let found = det.detect(discord, Preset::Minimal);
        assert_eq!(found.len(), 1);
        assert_eq!(
            &discord[found[0].span.clone()],
            "FakeDiscordWebhookToken0123456789abcdefghijklmnop"
        );

        let header = "X-API-Key: fake_header_api_key_987654321";
        let found = det.detect(header, Preset::Minimal);
        assert_eq!(found.len(), 1);
        assert_eq!(
            &header[found[0].span.clone()],
            "fake_header_api_key_987654321"
        );

        let azure = "DefaultEndpointsProtocol=https;AccountName=demo;AccountKey=RmFrZUF6dXJlU3RvcmFnZUFjY291bnRLZXkxMjM0NTY3ODkw==;";
        let found = det.detect(azure, Preset::Minimal);
        assert_eq!(found.len(), 1);
        assert_eq!(
            &azure[found[0].span.clone()],
            "RmFrZUF6dXJlU3RvcmFnZUFjY291bnRLZXkxMjM0NTY3ODkw=="
        );

        // Supabase publishable key must not be flagged as a secret.
        assert_eq!(
            det.detect(
                "sb_publishable_PublicKey0123456789abcdefghijkl",
                Preset::Minimal
            ),
            Vec::new()
        );
    }

    #[test]
    fn ignores_benign_text() {
        let det = KnownFormatDetector;
        assert_eq!(
            det.detect("hello world from ashfade rust 1.100", Preset::Minimal),
            Vec::new()
        );
    }
}
