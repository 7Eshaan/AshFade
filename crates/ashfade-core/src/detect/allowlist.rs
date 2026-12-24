//! Allowlist rules for values that should never be redacted (e.g., `localhost`, `127.0.0.1`, `example.com`).

use super::SecretKind;
use serde::{Deserialize, Serialize};

/// Exact and domain-suffix allowlist applied after detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowlist {
    /// Exact case-insensitive tokens to ignore (e.g., `127.0.0.1`, `localhost`).
    #[serde(default)]
    pub exact: Vec<String>,
    /// Email / host domain suffixes to ignore (e.g., `example.com`).
    #[serde(default)]
    pub domains: Vec<String>,
}

impl Default for Allowlist {
    fn default() -> Self {
        Self {
            exact: vec![
                "127.0.0.1".into(),
                "0.0.0.0".into(),
                "::1".into(),
                "localhost".into(),
            ],
            domains: vec![
                "example.com".into(),
                "example.org".into(),
                "example.net".into(),
            ],
        }
    }
}

impl Allowlist {
    /// Creates an empty allowlist with no built-in exceptions.
    pub const fn empty() -> Self {
        Self {
            exact: Vec::new(),
            domains: Vec::new(),
        }
    }

    /// Adds an exact case-insensitive value to ignore.
    pub fn allow_exact(&mut self, value: impl Into<String>) {
        self.exact.push(value.into());
    }

    /// Adds a domain suffix (e.g., `mycompany.com`) to ignore in emails and hosts.
    pub fn allow_domain(&mut self, domain: impl Into<String>) {
        self.domains.push(domain.into());
    }

    /// Returns `true` if `matched_text` is covered by this allowlist.
    pub fn is_allowed(&self, matched_text: &str) -> bool {
        self.allows_match(matched_text, SecretKind::Email)
    }

    pub(crate) fn allows_match(&self, matched_text: &str, kind: SecretKind) -> bool {
        let trimmed = matched_text.trim();
        if self
            .exact
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(trimmed))
        {
            return true;
        }

        // A credential can itself end in an allowed domain.
        if !matches!(
            kind,
            SecretKind::Email | SecretKind::HostPath | SecretKind::NetworkAddress
        ) {
            return false;
        }

        // Check domain suffix on emails (`user@domain`) or bare hosts.
        let candidate_host = trimmed
            .rsplit_once('@')
            .map_or(trimmed, |(_, host)| host)
            .trim_end_matches('.');
        self.domains.iter().any(|domain| {
            let domain = domain.trim().trim_matches('.');
            let Some(start) = candidate_host.len().checked_sub(domain.len()) else {
                return false;
            };
            !domain.is_empty()
                && (start == 0 || candidate_host.as_bytes()[start - 1] == b'.')
                && candidate_host.as_bytes()[start..].eq_ignore_ascii_case(domain.as_bytes())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Allowlist;

    #[test]
    fn default_allowlist_ignores_loopback_and_example_domains() {
        let al = Allowlist::default();
        assert!(al.is_allowed("127.0.0.1"));
        assert!(al.is_allowed("LOCALHOST"));
        assert!(al.is_allowed("dev@Sub.EXAMPLE.com."));
        assert!(!al.is_allowed("dev@notexample.com"));
        assert!(!al.allows_match("fakePass@example.com", super::SecretKind::EnvSecret));
        assert!(al.is_allowed("alice@example.com"));
        assert!(al.is_allowed("bob@sub.example.org"));
        assert!(!al.is_allowed("alice@realcompany.io"));
        assert!(!al.is_allowed("192.168.1.42"));
    }
}
