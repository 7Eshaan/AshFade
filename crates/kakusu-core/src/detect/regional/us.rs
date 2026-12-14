//! US regional PII pack: Social Security Numbers (SSA-validated area/group/serial ranges).

use std::sync::LazyLock;

use regex::Regex;

use crate::detect::{Confidence, SecretKind, TextMatch};

static SSN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(\d{3})-(\d{2})-(\d{4})\b").expect("ssn regex"));

pub(super) fn detect(text: &str) -> Vec<TextMatch> {
    let mut matches = Vec::new();
    for caps in SSN_RE.captures_iter(text) {
        let (Some(full), Some(area), Some(group), Some(serial)) =
            (caps.get(0), caps.get(1), caps.get(2), caps.get(3))
        else {
            continue;
        };

        let a: u16 = area.as_str().parse().unwrap_or(0);
        let g: u16 = group.as_str().parse().unwrap_or(0);
        let s: u16 = serial.as_str().parse().unwrap_or(0);

        // SSA rules: area != 000, 666, 900-999; group != 00; serial != 0000.
        if a == 0 || a == 666 || a >= 900 || g == 0 || s == 0 {
            continue;
        }

        matches.push(TextMatch {
            span: full.start()..full.end(),
            kind: SecretKind::GovernmentId,
            confidence: Confidence::High,
            reason: "US Social Security Number (SSN)".into(),
        });
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::detect;

    #[test]
    fn validates_ssa_ranges() {
        assert_eq!(detect("SSN: 123-45-6789").len(), 1);
        assert_eq!(
            detect("Invalid: 000-45-6789 666-45-6789 901-45-6789"),
            Vec::new()
        );
    }
}
