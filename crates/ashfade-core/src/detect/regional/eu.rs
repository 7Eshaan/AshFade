//! EU regional PII pack: per-country EU VAT identification numbers.

use std::sync::LazyLock;

use regex::Regex;

use crate::detect::{Confidence, SecretKind, TextMatch};

/// Exact per-country EU VAT number formats across EU member states (avoids cross-prefix false
/// positives like `ITEM123456789` or `PORT123456789`).
static EU_VAT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(",
        r"ATU\d{8}|",
        r"BE[01]\d{9}|",
        r"BG\d{9,10}|",
        r"CY\d{8}[A-Z]|",
        r"CZ\d{8,10}|",
        r"DE\d{9}|",
        r"DK\d{8}|",
        r"EE\d{9}|",
        r"EL\d{9}|",
        r"ES[A-Z0-9]\d{7}[A-Z0-9]|",
        r"FI\d{8}|",
        r"FR[A-HJ-NP-Z0-9]{2}\d{9}|",
        r"HR\d{11}|",
        r"HU\d{8}|",
        r"IE\d[A-Z0-9+*]\d{5}[A-Z]{1,2}|",
        r"IT\d{11}|",
        r"LT(?:\d{9}|\d{12})|",
        r"LU\d{8}|",
        r"LV\d{11}|",
        r"MT\d{8}|",
        r"NL\d{9}B\d{2}|",
        r"PL\d{10}|",
        r"PT\d{9}|",
        r"RO\d{2,10}|",
        r"SE\d{12}|",
        r"SI\d{8}|",
        r"SK\d{10}",
        r")\b",
    ))
    .expect("eu vat regex")
});

pub(super) fn detect(text: &str) -> Vec<TextMatch> {
    let mut matches = Vec::new();
    for caps in EU_VAT_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            matches.push(TextMatch {
                span: m.start()..m.end(),
                kind: SecretKind::GovernmentId,
                confidence: Confidence::Medium,
                reason: "EU VAT identification number".into(),
            });
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::detect;

    #[test]
    fn detects_eu_vat_numbers() {
        assert_eq!(
            detect("VAT: DE123456789 and ATU12345678 and NL123456789B01").len(),
            3
        );
        assert_eq!(
            detect("Not a VAT: XX123456789 ITEM123456789 PORT123456789 FILE123456789"),
            Vec::new()
        );
    }
}
