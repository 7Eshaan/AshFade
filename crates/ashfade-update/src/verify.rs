//! Cryptographic signature verification (Ed25519), SHA-256 checksum validation,
//! and strict SemVer/tag sanitization for AshFade release artifacts.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use ed25519_compact::{PublicKey, Signature};
use semver::Version;
use sha2::{Digest, Sha256};

/// Raw contents of the committed Ed25519 verifying public key file.
///
/// Empty (comments only) until `cargo xtask keygen` populates it with a 64-hex public key.
pub const RELEASE_PUBLIC_KEY_RAW: &str = include_str!("../release-public-key.hex");

/// Returns the embedded Ed25519 verifying key if configured, or `None` when unsigned mode
/// (check-only) is active.
pub fn embedded_public_key() -> Option<[u8; 32]> {
    parse_public_key_file(RELEASE_PUBLIC_KEY_RAW).ok().flatten()
}

/// Parses a `release-public-key.hex` file (ignoring blank lines and `#` comments).
///
/// Returns `Ok(None)` when no key is configured yet, `Ok(Some(bytes))` for a valid
/// 32-byte Ed25519 public key, or an error if the file contains malformed key material.
pub fn parse_public_key_file(raw: &str) -> Result<Option<[u8; 32]>> {
    let mut active_lines = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));

    let Some(hex_key) = active_lines.next() else {
        return Ok(None);
    };
    if active_lines.next().is_some() {
        bail!("release public key file must contain at most one key line");
    }

    let decoded = hex::decode(hex_key).context("release public key is not valid hex")?;
    let bytes: [u8; 32] = decoded
        .try_into()
        .map_err(|_| anyhow!("release public key must be exactly 32 bytes (64 hex characters)"))?;
    // Confirm the key decodes as a valid Ed25519 public key structure.
    let _ = PublicKey::from_slice(&bytes)
        .map_err(|err| anyhow!("invalid Ed25519 public key: {err}"))?;
    Ok(Some(bytes))
}

/// Validates and parses a GitHub release tag (`vX.Y.Z`) into a stable [`Version`].
///
/// Rejects path-traversal characters, non-`v` prefixes, and pre-release suffixes so
/// update URLs and staging paths can never be manipulated.
pub fn parse_release_tag(tag: &str) -> Result<Version> {
    if tag.is_empty()
        || tag.len() > 64
        || !tag.starts_with('v')
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
    {
        bail!("invalid release tag format");
    }
    let version = Version::parse(&tag[1..]).context("release tag is not valid SemVer")?;
    if !version.pre.is_empty() {
        bail!("pre-release versions are skipped by stable update checks");
    }
    Ok(version)
}

/// Validates a release asset filename before placing it in an HTTPS URL or local staging path.
pub fn validate_release_filename(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('.')
        || name.starts_with('-')
        || name.contains("..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        bail!("invalid release artifact filename");
    }
    Ok(())
}

/// Verifies a hex-encoded 64-byte RFC 8032 Ed25519 signature over the exact bytes of `SHA256SUMS.txt`.
pub fn verify_checksums_signature(
    sums_bytes: &[u8],
    sig_text: &str,
    public_key_bytes: &[u8; 32],
) -> Result<()> {
    let trimmed = sig_text.trim();
    let sig_raw = hex::decode(trimmed).context("release signature is not valid hex")?;
    let sig_arr: [u8; 64] = sig_raw
        .try_into()
        .map_err(|_| anyhow!("release signature must be exactly 64 bytes (128 hex characters)"))?;

    let pk = PublicKey::from_slice(public_key_bytes)
        .map_err(|err| anyhow!("invalid embedded Ed25519 public key: {err}"))?;
    let sig = Signature::from_slice(&sig_arr)
        .map_err(|err| anyhow!("malformed Ed25519 signature: {err}"))?;

    pk.verify(sums_bytes, &sig)
        .map_err(|_| anyhow!("Ed25519 signature verification failed for SHA256SUMS.txt"))
}

/// Looks up the exact SHA-256 digest for `archive_name` inside `SHA256SUMS.txt`.
///
/// Rejects duplicate entries and malformed digest lines.
pub fn lookup_sha256_entry(sums_text: &str, archive_name: &str) -> Result<[u8; 32]> {
    validate_release_filename(archive_name)?;

    let mut found: Option<[u8; 32]> = None;
    for raw_line in sums_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hex_digest) = parts.next() else {
            continue;
        };
        let Some(raw_file) = parts.next() else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        let file = raw_file.strip_prefix('*').unwrap_or(raw_file);
        if file != archive_name {
            continue;
        }
        let decoded = hex::decode(hex_digest)
            .with_context(|| format!("invalid hex SHA-256 digest for {archive_name}"))?;
        let digest: [u8; 32] = decoded
            .try_into()
            .map_err(|_| anyhow!("SHA-256 digest for {archive_name} must be 32 bytes"))?;
        if found.is_some() {
            bail!("duplicate SHA256SUMS.txt entry for {archive_name}");
        }
        found = Some(digest);
    }

    found.ok_or_else(|| anyhow!("checksum entry for {archive_name} not found in SHA256SUMS.txt"))
}

/// Computes the SHA-256 digest of `path` and verifies it matches `expected`.
///
/// Returns the lowercase hex digest on success.
pub fn verify_file_sha256(path: &Path, expected: &[u8; 32]) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut buf = [0u8; 16 * 1024];
    let mut hasher = Sha256::new();
    loop {
        let n = file
            .read(&mut buf)
            .with_context(|| format!("reading {}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual: [u8; 32] = hasher.finalize().into();
    if actual != *expected {
        bail!(
            "SHA-256 verification failed for downloaded archive (expected {}, got {})",
            hex::encode(expected),
            hex::encode(actual)
        );
    }
    Ok(hex::encode(actual))
}

#[cfg(test)]
mod tests {
    use ed25519_compact::KeyPair;

    use super::*;

    #[test]
    fn committed_public_key_file_is_always_valid_or_empty() {
        let parsed = parse_public_key_file(RELEASE_PUBLIC_KEY_RAW)
            .expect("committed release-public-key.hex must parse cleanly");
        if let Some(bytes) = parsed {
            assert_eq!(bytes.len(), 32);
        }
    }

    #[test]
    fn release_tag_validation_rejects_malformed_and_prerelease_tags() {
        assert_eq!(parse_release_tag("v0.8.0").unwrap(), Version::new(0, 8, 0));
        assert!(parse_release_tag("0.8.0").is_err());
        assert!(parse_release_tag("v0.8.0-rc.1").is_err());
        assert!(parse_release_tag("v0.8.0/../evil").is_err());
        assert!(parse_release_tag("v0.8.0;rm").is_err());
        assert!(parse_release_tag("").is_err());
    }

    #[test]
    fn ed25519_signature_round_trip_and_tamper_rejection() {
        let kp = KeyPair::generate();
        let pk_bytes: [u8; 32] = *kp.pk;
        let payload = b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  ashfade-v0.8.0-aarch64-apple-darwin.tar.gz\n";
        let sig_hex = hex::encode(kp.sk.sign(payload, None).as_ref());

        verify_checksums_signature(payload, &sig_hex, &pk_bytes).expect("valid signature");

        // Tampered payload must fail.
        let mut tampered = payload.to_vec();
        tampered[0] = b'b';
        assert!(verify_checksums_signature(&tampered, &sig_hex, &pk_bytes).is_err());

        // Wrong key must fail.
        let other = KeyPair::generate();
        let other_pk: [u8; 32] = *other.pk;
        assert!(verify_checksums_signature(payload, &sig_hex, &other_pk).is_err());
    }

    #[test]
    fn sha256sums_lookup_matches_exact_filename_and_rejects_duplicates() {
        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let sums = format!(
            "{digest}  ashfade-v0.8.0-aarch64-apple-darwin.tar.gz\n\
             ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff *ashfade-v0.8.0-x86_64-pc-windows-msvc.zip\n"
        );
        let got = lookup_sha256_entry(&sums, "ashfade-v0.8.0-aarch64-apple-darwin.tar.gz").unwrap();
        assert_eq!(hex::encode(got), digest);

        let win = lookup_sha256_entry(&sums, "ashfade-v0.8.0-x86_64-pc-windows-msvc.zip").unwrap();
        assert_eq!(win, [0xff; 32]);

        assert!(lookup_sha256_entry(&sums, "ashfade-v0.9.0-aarch64-apple-darwin.tar.gz").is_err());

        let dup = format!("{sums}{digest}  ashfade-v0.8.0-aarch64-apple-darwin.tar.gz\n");
        assert!(lookup_sha256_entry(&dup, "ashfade-v0.8.0-aarch64-apple-darwin.tar.gz").is_err());
    }
}
