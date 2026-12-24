//! Cross-document terminal username & hostname consistency detector.
//!
//! When a screenshot contains an unambiguous identity anchor — such as a shell prompt
//! (`jdoe@prod-bastion-07:~/app$`) or a home directory path (`/Users/jdoe/...`) —
//! this detector consistently redacts every other whole-token occurrence of that
//! personal username or hostname anywhere else in the image (e.g., `whoami` output,
//! `ls -la` ownership columns, `git log` headers, or log lines).

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::detect::{Confidence, Detector, Preset, SecretKind, TextMatch};

/// Matches `/Users/<name>/...`, `/home/<name>/...`, or `C:\Users\<name>\...`.
static HOME_USER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:/(?:Users|home)/|[A-Za-z]:[/\\]Users[/\\])([A-Za-z0-9._-]{4,32})(?:[/\\"'\s,;)]|$)"#)
        .expect("valid home path regex")
});

/// Matches shell prompt `<user>@<hostname>:~` / `:/` / `$` / `%` / `#` (excluding package specs
/// like `react@latest` and emails with `.tld`).
static PROMPT_PAIR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?m)(?:^|[ \t])([a-z_][a-z0-9._-]{1,31})@([a-zA-Z0-9][a-zA-Z0-9-]{1,62})(?::(?:~|/|\S*[$#%])|[ \t]*[$#%]|[ \t]+~)",
    )
    .expect("valid prompt identity regex")
});

// Some terminals show the output inline. OCR can confuse the first glyph
// of a username with another letter, defeating exact identity propagation.
static WHOAMI_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^[ \t]*whoami[ \t]*:[ \t]*([a-z_][a-z0-9._-]{3,31})(?:\s|$)")
        .expect("valid inline whoami regex")
});

/// Propagates discovered terminal usernames and hostnames consistently across a screenshot.
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityConsistencyDetector;

impl Detector for IdentityConsistencyDetector {
    fn name(&self) -> &'static str {
        "identity-consistency"
    }

    fn detect(&self, text: &str, preset: Preset) -> Vec<TextMatch> {
        if preset == Preset::Minimal {
            return Vec::new();
        }

        let mut usernames: Vec<String> = Vec::new();
        let mut hostnames: Vec<String> = Vec::new();
        let mut seen_users: HashSet<String> = HashSet::new();
        let mut seen_hosts: HashSet<String> = HashSet::new();

        for caps in HOME_USER_RE.captures_iter(text) {
            if let Some(m) = caps.get(1) {
                let candidate = m.as_str();
                if is_personal_identity(candidate) && seen_users.insert(candidate.to_owned()) {
                    usernames.push(candidate.to_owned());
                }
            }
        }

        for caps in PROMPT_PAIR_RE.captures_iter(text) {
            if let (Some(u), Some(h)) = (caps.get(1), caps.get(2)) {
                // If hostname is immediately followed by `.tld`, it's an email, not a prompt.
                let after_host = &text[h.end()..];
                if after_host.starts_with('.') {
                    continue;
                }
                let user = u.as_str();
                let host = h.as_str();
                if is_personal_identity(user) && seen_users.insert(user.to_owned()) {
                    usernames.push(user.to_owned());
                }
                if is_personal_identity(host) && seen_hosts.insert(host.to_ascii_lowercase()) {
                    hostnames.push(host.to_owned());
                }
            }
        }

        if usernames.is_empty() && hostnames.is_empty() {
            return Vec::new();
        }

        let mut matches = Vec::new();
        for caps in WHOAMI_RE.captures_iter(text) {
            let Some(value) = caps.get(1) else { continue };
            if usernames.iter().any(|user| {
                user.len() == value.len()
                    && user
                        .bytes()
                        .zip(value.as_str().bytes())
                        .filter(|(a, b)| !a.eq_ignore_ascii_case(b))
                        .count()
                        == 1
            }) {
                matches.push(TextMatch {
                    span: value.range(),
                    kind: SecretKind::HostPath,
                    confidence: Confidence::Medium,
                    reason: "Username in whoami output resembles a terminal identity".into(),
                });
            }
        }
        for user in &usernames {
            find_whole_tokens(
                text,
                user,
                "Consistent username redaction (matches terminal/path identity)",
                &mut matches,
            );
        }

        let folded = if hostnames.is_empty() {
            String::new()
        } else {
            text.to_ascii_lowercase()
        };
        for host in &hostnames {
            find_whole_tokens(
                &folded,
                &host.to_ascii_lowercase(),
                "Consistent hostname redaction (matches terminal prompt)",
                &mut matches,
            );
        }

        matches
    }
}

fn is_personal_identity(token: &str) -> bool {
    if token.len() < 4 {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "root"
            | "admin"
            | "administrator"
            | "user"
            | "users"
            | "ubuntu"
            | "debian"
            | "centos"
            | "fedora"
            | "alpine"
            | "arch"
            | "runner"
            | "guest"
            | "shared"
            | "public"
            | "default"
            | "localhost"
            | "local"
            | "localdomain"
            | "docker"
            | "container"
            | "builder"
            | "vagrant"
            | "ec2-user"
            | "nobody"
            | "daemon"
            | "systemd"
            | "wheel"
            | "staff"
            | "home"
            | "test"
            | "demo"
            | "example"
            | "server"
            | "client"
            | "host"
            | "node"
            | "master"
            | "main"
            | "prod"
            | "stage"
            | "staging"
            | "devel"
            | "work"
            | "latest"
            | "next"
            | "beta"
            | "alpha"
            | "nightly"
            | "stable"
            | "canary"
            | "sha256"
            | "path"
            | "redacted"
    ) && !lower.bytes().all(|b| b.is_ascii_digit())
}

fn find_whole_tokens(text: &str, needle: &str, reason: &str, out: &mut Vec<TextMatch>) {
    if needle.is_empty() {
        return;
    }

    let bytes = text.as_bytes();
    let needle_len = needle.len();

    let mut offset = 0usize;
    while let Some(rel) = text[offset..].find(needle) {
        let start = offset + rel;
        let end = start + needle_len;

        let left_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_ident_byte(bytes[end]);

        if left_ok && right_ok {
            out.push(TextMatch {
                span: start..end,
                kind: SecretKind::HostPath,
                confidence: Confidence::Medium,
                reason: reason.into(),
            });
            offset = end;
        } else {
            offset = start + 1;
            while offset < text.len() && !text.is_char_boundary(offset) {
                offset += 1;
            }
        }
    }
}

const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

#[cfg(test)]
mod tests {
    use super::IdentityConsistencyDetector;
    use crate::detect::{Detector, Preset, SecretKind};

    #[test]
    fn fuzzy_username_requires_a_matching_anchor_and_explicit_whoami_label() {
        let text = "/Users/jdoe/app\nwhoami: idoe\nwhoami: joel\nowner: idoe";
        let matches = IdentityConsistencyDetector.detect(text, Preset::Balanced);
        let variants: Vec<_> = matches
            .iter()
            .filter(|m| &text[m.span.clone()] == "idoe")
            .collect();
        assert_eq!(variants.len(), 1);
        assert_eq!(variants[0].span.start, text.find("idoe").unwrap());
        assert!(!matches.iter().any(|m| &text[m.span.clone()] == "joel"));
        assert_eq!(
            IdentityConsistencyDetector.detect("whoami: idoe", Preset::Balanced),
            Vec::new()
        );
    }

    #[test]
    fn propagates_username_and_hostname_across_lines() {
        let det = IdentityConsistencyDetector;
        let text = "\
jdoe@prod-bastion-07:~/deploy$ whoami
jdoe
Host: prod-bastion-07
drwx------ 4 jdoe staff 128 Dec 14 /Users/jdoe/.ssh
unrelated: myjdoefile
";
        let found = det.detect(text, Preset::Balanced);
        let matched: Vec<&str> = found.iter().map(|m| &text[m.span.clone()]).collect();

        // `jdoe` appears 4 times as a whole token (NOT inside `myjdoefile`).
        assert_eq!(matched.iter().filter(|&&s| s == "jdoe").count(), 4);
        // `prod-bastion-07` appears twice.
        assert_eq!(
            matched.iter().filter(|&&s| s == "prod-bastion-07").count(),
            2
        );
        assert!(found.iter().all(|m| m.kind == SecretKind::HostPath));
    }

    #[test]
    fn ignores_generic_system_names_and_minimal_preset() {
        let det = IdentityConsistencyDetector;
        let generic = "root@localhost:/home/runner$ echo root localhost runner";
        assert_eq!(det.detect(generic, Preset::Balanced), Vec::new());

        let personal = "jdoe@prod-bastion-07:~$ whoami\njdoe";
        assert_eq!(det.detect(personal, Preset::Minimal), Vec::new());

        let packages = "npm install react@latest vite@beta node@20\nusing react on latest build";
        assert_eq!(det.detect(packages, Preset::Balanced), Vec::new());
    }
}
