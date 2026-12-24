//! Shannon-entropy fallback detector for unknown secrets (active in [`Preset::Paranoid`]).

use crate::detect::{Confidence, Detector, Preset, SecretKind, TextMatch};

/// Computes the Shannon entropy (bits per byte) of `token`.
pub fn shannon_entropy(token: &str) -> f64 {
    if token.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    let len = token.len() as f64;
    for &b in token.as_bytes() {
        counts[usize::from(b)] += 1;
    }

    let mut entropy = 0.0;
    for &count in &counts {
        if count > 0 {
            let p = f64::from(count) / len;
            entropy -= p * p.log2();
        }
    }
    entropy
}

/// Detects high-entropy tokens that lack a recognized secret prefix.
#[derive(Debug, Clone, Copy)]
pub struct EntropyDetector {
    /// Minimum token length in ASCII bytes.
    pub min_len: usize,
    /// Minimum Shannon entropy in bits per character.
    pub min_entropy: f64,
}

impl Default for EntropyDetector {
    fn default() -> Self {
        Self {
            min_len: 20,
            min_entropy: 4.1,
        }
    }
}

impl Detector for EntropyDetector {
    fn name(&self) -> &'static str {
        "entropy"
    }

    fn detect(&self, text: &str, preset: Preset) -> Vec<TextMatch> {
        if preset != Preset::Paranoid {
            return Vec::new();
        }

        let mut matches = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0;

        while i < bytes.len() {
            if !is_token_byte(bytes[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && is_token_byte(bytes[i]) {
                i += 1;
            }
            let end = i;
            let token = &text[start..end];

            if token.len() < self.min_len || looks_benign_token(token) {
                continue;
            }

            if !has_mixed_charset(token) {
                continue;
            }

            let h = shannon_entropy(token);
            if h >= self.min_entropy {
                matches.push(TextMatch {
                    span: start..end,
                    kind: SecretKind::HighEntropy,
                    confidence: Confidence::Low,
                    reason: format!(
                        "High-entropy token ({h:.2} bits/char, {} chars)",
                        token.len()
                    ),
                });
            }
        }

        matches
    }
}

const fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'/' | b'=')
}

fn has_mixed_charset(token: &str) -> bool {
    let mut has_upper = false;
    let mut has_lower = false;
    let mut has_digit = false;
    for &b in token.as_bytes() {
        has_upper |= b.is_ascii_uppercase();
        has_lower |= b.is_ascii_lowercase();
        has_digit |= b.is_ascii_digit();
    }
    // Require at least two classes including digits, OR all three classes.
    (has_digit && (has_upper || has_lower)) || (has_upper && has_lower && token.len() >= 28)
}

fn looks_benign_token(token: &str) -> bool {
    // Skip file paths with leading or repeated slashes.
    if token.starts_with('/') {
        return true;
    }
    let slash_count = token.bytes().filter(|&b| b == b'/').count();
    slash_count >= 3 && !token.ends_with('=')
}

#[cfg(test)]
mod tests {
    use super::{EntropyDetector, shannon_entropy};
    use crate::detect::{Detector, Preset};

    #[test]
    fn entropy_counts_non_token_bytes_too() {
        assert_eq!(super::shannon_entropy("!!~~"), 1.0);
    }

    #[test]
    fn catches_random_secret_only_in_paranoid_mode() {
        let det = EntropyDetector::default();
        let line = "mystery_val = 9xK4mP2qR7vL0wN8bT5cY1zH3jF6";
        assert_eq!(det.detect(line, Preset::Balanced), Vec::new());

        let found = det.detect(line, Preset::Paranoid);
        assert_eq!(found.len(), 1);
        assert_eq!(&line[found[0].span.clone()], "9xK4mP2qR7vL0wN8bT5cY1zH3jF6");
    }

    #[test]
    fn ignores_low_entropy_or_plain_words() {
        let det = EntropyDetector::default();
        assert!(shannon_entropy("aaaaaaaaaaaaaaaaaaaaaaaa") < 0.01);
        assert_eq!(
            det.detect(
                "aaaaaaaaaaaaaaaaaaaaaaaa configuration_handler_module",
                Preset::Paranoid
            ),
            Vec::new()
        );
    }
}
