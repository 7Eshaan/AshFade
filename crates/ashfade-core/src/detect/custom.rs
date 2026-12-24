//! User-defined custom regex rules loaded from TOML configuration (`config.toml` or `.ashfade.toml`).

use regex::Regex;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::detect::{Confidence, Detector, Preset, SecretKind, TextMatch};

/// A user-defined secret detection rule expressed in TOML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRule {
    /// Short identifier for the rule (e.g., `"acme_internal_token"`).
    pub name: String,
    /// Rust regular expression pattern (linear-time, `ReDoS`-safe).
    pub pattern: String,
    /// Secret category chip shown in overlays and reports (defaults to [`SecretKind::EnvSecret`]).
    #[serde(default = "default_custom_kind")]
    pub kind: SecretKind,
    /// Confidence tier (defaults to [`Confidence::High`]).
    #[serde(default = "default_custom_confidence")]
    pub confidence: Confidence,
    /// Optional human-readable explanation shown on hover and in JSON reports.
    #[serde(default)]
    pub reason: Option<String>,
    /// Optional capture group index to redact instead of the full match (defaults to `0`).
    #[serde(default)]
    pub capture_group: usize,
}

const fn default_custom_kind() -> SecretKind {
    SecretKind::EnvSecret
}

const fn default_custom_confidence() -> Confidence {
    Confidence::High
}

/// Errors produced when compiling user-defined [`CustomRule`] patterns.
#[derive(Debug, Error)]
pub enum CustomRuleError {
    /// A custom regex pattern failed to compile.
    #[error("invalid regex in custom rule `{name}`: {source}")]
    InvalidRegex {
        /// Rule name from config.
        name: String,
        /// Underlying regex syntax error.
        #[source]
        source: regex::Error,
    },
    /// The requested group does not exist in the compiled expression.
    #[error("missing capture group {group} in custom rule `{name}`")]
    MissingGroup {
        /// Rule name from config.
        name: String,
        /// Requested group index.
        group: usize,
    },
}

struct CompiledCustomRule {
    kind: SecretKind,
    confidence: Confidence,
    reason: String,
    capture_group: usize,
    regex: Regex,
}

impl CompiledCustomRule {
    fn compile(rule: &CustomRule) -> Result<Self, CustomRuleError> {
        let regex = Regex::new(&rule.pattern).map_err(|source| CustomRuleError::InvalidRegex {
            name: rule.name.clone(),
            source,
        })?;
        if rule.capture_group >= regex.captures_len() {
            return Err(CustomRuleError::MissingGroup {
                name: rule.name.clone(),
                group: rule.capture_group,
            });
        }
        Ok(Self {
            kind: rule.kind,
            confidence: rule.confidence,
            reason: rule
                .reason
                .clone()
                .unwrap_or_else(|| format!("Custom rule `{}`", rule.name)),
            capture_group: rule.capture_group,
            regex,
        })
    }
}

/// Detector executing user-defined TOML regex rules across all presets.
#[derive(Default)]
pub struct CustomRulesDetector {
    rules: Vec<CompiledCustomRule>,
}

impl CustomRulesDetector {
    /// Compiles a slice of [`CustomRule`] definitions into a runnable detector.
    pub fn compile(rules: &[CustomRule]) -> Result<Self, CustomRuleError> {
        Ok(Self {
            rules: rules
                .iter()
                .map(CompiledCustomRule::compile)
                .collect::<Result<_, _>>()?,
        })
    }

    /// Compiles valid rules while skipping broken ones for resilient GUI config loading.
    pub fn compile_lossy(rules: &[CustomRule]) -> Self {
        Self {
            rules: rules
                .iter()
                .filter_map(|rule| CompiledCustomRule::compile(rule).ok())
                .collect(),
        }
    }

    /// Returns the number of compiled custom rules.
    pub const fn len(&self) -> usize {
        self.rules.len()
    }

    /// Returns `true` when no custom rules are active.
    pub const fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

impl Detector for CustomRulesDetector {
    fn name(&self) -> &'static str {
        "custom_rules"
    }

    fn detect(&self, text: &str, _preset: Preset) -> Vec<TextMatch> {
        let mut matches = Vec::new();
        for rule in &self.rules {
            for caps in rule.regex.captures_iter(text) {
                if let Some(m) = caps.get(rule.capture_group) {
                    matches.push(TextMatch {
                        span: m.start()..m.end(),
                        kind: rule.kind,
                        confidence: rule.confidence,
                        reason: rule.reason.clone(),
                    });
                }
            }
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::{CustomRule, CustomRulesDetector};
    use crate::detect::{Confidence, Detector, Preset, SecretKind};

    #[test]
    fn custom_rule_matches_and_respects_capture_group() {
        let rules = vec![CustomRule {
            name: "acme_token".into(),
            pattern: r"ACME_TOK=([A-Z0-9]{12})".into(),
            kind: SecretKind::Token,
            confidence: Confidence::High,
            reason: Some("Internal Acme token".into()),
            capture_group: 1,
        }];
        let det = CustomRulesDetector::compile(&rules).expect("compiles cleanly");
        assert_eq!(det.len(), 1);
        assert!(!det.is_empty());

        let text = "header ACME_TOK=ABCD1234EFGH footer";
        let found = det.detect(text, Preset::Minimal);
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].span.clone()], "ABCD1234EFGH");
        assert_eq!(found[0].reason, "Internal Acme token");
    }

    #[test]
    fn invalid_regex_returns_error() {
        let rules = vec![CustomRule {
            name: "broken".into(),
            pattern: "[unclosed".into(),
            kind: SecretKind::Token,
            confidence: Confidence::High,
            reason: None,
            capture_group: 0,
        }];
        assert!(CustomRulesDetector::compile(&rules).is_err());
    }
}
