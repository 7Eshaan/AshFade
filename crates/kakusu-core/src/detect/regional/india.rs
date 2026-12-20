//! India regional PII pack: Aadhaar (Verhoeff-validated), PAN, and `+91` phone numbers.

use std::sync::LazyLock;

use regex::Regex;

use crate::detect::checksum::verhoeff_valid;
use crate::detect::{Confidence, SecretKind, TextMatch};

/// 12-digit Aadhaar number with optional spaces or hyphens (`XXXX XXXX XXXX`).
static AADHAAR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([2-9]\d{3}[ \t-]?\d{4}[ \t-]?\d{4})\b").expect("aadhaar regex")
});

/// Indian Permanent Account Number (`ABCDE1234F`, 4th char indicates holder type).
static PAN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([A-Z]{3}[ABCFGHLJPT][A-Z]\d{4}[A-Z])\b").expect("pan regex"));

/// Indian mobile numbers with `+91` country code.
static IN_PHONE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[ \t(:=])(\+91[ \t-]?[6-9]\d{4}[ \t-]?\d{5})\b").expect("in phone regex")
});

pub(super) fn detect(text: &str) -> Vec<TextMatch> {
    let mut matches = Vec::new();

    for caps in AADHAAR_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let digits: String = m.as_str().chars().filter(char::is_ascii_digit).collect();
            if verhoeff_valid(&digits) {
                matches.push(TextMatch {
                    span: m.start()..m.end(),
                    kind: SecretKind::GovernmentId,
                    confidence: Confidence::High,
                    reason: "India Aadhaar number (Verhoeff-validated)".into(),
                });
            }
        }
    }

    for caps in PAN_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            matches.push(TextMatch {
                span: m.start()..m.end(),
                kind: SecretKind::GovernmentId,
                confidence: Confidence::High,
                reason: "India PAN card number".into(),
            });
        }
    }

    for caps in IN_PHONE_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            matches.push(TextMatch {
                span: m.start()..m.end(),
                kind: SecretKind::Phone,
                confidence: Confidence::High,
                reason: "India +91 mobile number".into(),
            });
        }
    }

    matches
}

#[cfg(test)]
mod tests {
    use super::detect;
    use crate::detect::SecretKind;

    #[test]
    fn detects_valid_aadhaar_pan_and_in_phone() {
        let text = "Aadhaar: 9999 4105 7058 | PAN: ABCPE1234F | Mobile: +91 98765 43210";
        let found = detect(text);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].kind, SecretKind::GovernmentId);
        assert_eq!(found[1].kind, SecretKind::GovernmentId);
        assert_eq!(found[2].kind, SecretKind::Phone);
    }

    #[test]
    fn rejects_invalid_aadhaar_checksum() {
        let found = detect("Aadhaar: 9999 4105 7059");
        assert_eq!(found, Vec::new());
    }
}
