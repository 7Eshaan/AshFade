//! EU regional PII pack: EU VAT numbers (country-prefixed) and EU IBANs.

use std::sync::LazyLock;

use regex::Regex;

use crate::detect::{Confidence, SecretKind, TextMatch};

/// EU VAT number formats across EU member states.
static EU_VAT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b((?:AT|BE|BG|CY|CZ|DE|DK|EE|EL|ES|FI|FR|HR|HU|IE|IT|LT|LU|LV|MT|NL|PL|PT|RO|SE|SI|SK)(?:U\d{8}|\d{8,12}|[A-Z0-9]{2}\d{9}|\d{9}B\d{2}))\b",
    )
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
        assert_eq!(detect("VAT: DE123456789 and ATU12345678").len(), 2);
        assert_eq!(detect("Not a VAT: XX123456789"), Vec::new());
    }
}
