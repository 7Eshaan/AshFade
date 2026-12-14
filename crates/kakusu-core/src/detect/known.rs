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
        "ASIA",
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
        "sk_",
        "rk_",
        "sk ",
        "rk ",
        "sk-ant-",
        "sk-proj-",
        "sk-svcacct-",
        "sk-",
        "AIza",
        "hf_",
        "npm_",
        "SG.",
        "SK",
        "eyJ",
        "BEGIN ",
        "Bearer ",
        "bearer ",
    ])
    .expect("valid static prefilter patterns")
});

static RULES: LazyLock<Vec<KnownRule>> = LazyLock::new(|| {
    let defs: &[(&str, SecretKind, Confidence, &str, usize)] = &[
        // AWS Access Key ID
        (
            r"\b((?:AKIA|ASIA)[0-9A-Z]{16})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "AWS access key ID (`AKIA`/`ASIA` + 16 chars)",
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
        // Google API keys
        (
            r"\b(AIza[0-9A-Za-z_-]{35})\b",
            SecretKind::ApiKey,
            Confidence::High,
            "Google API key (`AIza` + 35 chars)",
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
            r"\b(SG\.[A-Za-z0-9_-]{16,32}\.[A-Za-z0-9_-]{32,64})\b",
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
        // Discord bot tokens
        (
            r"\b([MN][A-Za-z0-9]{23,27}\.[A-Za-z0-9_-]{6}\.[A-Za-z0-9_-]{25,40})\b",
            SecretKind::Token,
            Confidence::High,
            "Discord bot token",
            1,
        ),
        // JSON Web Tokens (JWT)
        (
            r"\b(eyJ[A-Za-z0-9_-]{6,}\.eyJ[A-Za-z0-9_-]{6,}\.[A-Za-z0-9_-]{6,})\b",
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
        // Authorization: Bearer <token> — redact only the token value
        (
            r"(?i)\bAuthorization\s*:\s*Bearer\s+([A-Za-z0-9._~+/=-]{12,})",
            SecretKind::Token,
            Confidence::High,
            "HTTP `Authorization: Bearer` token",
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

/// Detects well-known secret formats (cloud keys, `SaaS` tokens, JWTs, PEM blocks, Bearer headers).
#[derive(Debug, Default, Clone, Copy)]
pub struct KnownFormatDetector;

impl Detector for KnownFormatDetector {
    fn name(&self) -> &'static str {
        "known_formats"
    }

    fn detect(&self, text: &str, _preset: Preset) -> Vec<TextMatch> {
        // Discord tokens don't share a fixed prefix, so check prefilter OR dot-separated base64.
        let has_prefix = PREFILTER.find(text).is_some();
        let maybe_discord = text.contains('.');
        if !has_prefix && !maybe_discord {
            return Vec::new();
        }

        let mut matches = Vec::new();
        for rule in RULES.iter() {
            for caps in rule.regex.captures_iter(text) {
                if let Some(m) = caps.get(rule.capture_group) {
                    matches.push(TextMatch {
                        span: m.start()..m.end(),
                        kind: rule.kind,
                        confidence: rule.confidence,
                        reason: rule.reason.to_string(),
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
    fn detects_documented_fake_cloud_and_saas_secrets() {
        let det = KnownFormatDetector;
        let samples = [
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
            (
                "sk-ant-api03-FakeAnthropicKey0123456789abcdef",
                SecretKind::ApiKey,
            ),
            (
                "sk-proj-FakeOpenAiProjectKey0123456789abcdef",
                SecretKind::ApiKey,
            ),
            (
                "AIzaSyFakeGoogleApiKey01234567890123456",
                SecretKind::ApiKey,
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
    fn ignores_benign_text() {
        let det = KnownFormatDetector;
        assert_eq!(
            det.detect("hello world from kakusu rust 1.100", Preset::Minimal),
            Vec::new()
        );
    }
}
