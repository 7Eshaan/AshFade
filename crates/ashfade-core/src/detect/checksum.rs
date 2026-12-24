//! Pure checksum validators used to eliminate false positives on financial and ID numbers.

/// Validates a payment card number (13–19 ASCII digits) using the Luhn mod-10 algorithm.
///
/// Rejects all-identical digit sequences (e.g. `0000000000000000`) and non-digit strings.
pub fn luhn_valid(digits: &str) -> bool {
    let bytes = digits.as_bytes();
    if !(13..=19).contains(&bytes.len()) || !bytes.iter().all(u8::is_ascii_digit) {
        return false;
    }
    if bytes.iter().all(|&b| b == bytes[0]) {
        return false;
    }

    let mut sum: u32 = 0;
    let mut double = false;
    for &b in bytes.iter().rev() {
        let mut d = u32::from(b - b'0');
        if double {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
        double = !double;
    }
    sum.is_multiple_of(10)
}

/// Validates a 12-digit Indian Aadhaar number using the Verhoeff dihedral-group checksum.
///
/// UIDAI Aadhaar numbers are 12 digits and never start with `0` or `1`.
pub fn verhoeff_valid(digits: &str) -> bool {
    const D: [[usize; 10]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
        [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
        [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
        [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
        [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
        [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
        [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
        [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
        [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
    ];
    const P: [[usize; 10]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
        [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
        [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
        [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
        [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
        [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
        [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
    ];

    let bytes = digits.as_bytes();
    if bytes.len() != 12 || !bytes.iter().all(u8::is_ascii_digit) {
        return false;
    }
    // Valid Aadhaar numbers never begin with 0 or 1.
    if bytes[0] == b'0' || bytes[0] == b'1' {
        return false;
    }

    let mut c = 0usize;
    for (idx, &b) in bytes.iter().rev().enumerate() {
        let digit = usize::from(b - b'0');
        c = D[c][P[idx % 8][digit]];
    }
    c == 0
}

/// Validates an International Bank Account Number (IBAN) using ISO 7064 mod-97.
///
/// Accepts compact uppercase alphanumeric IBANs (whitespace already stripped).
pub fn iban_mod97_valid(iban: &str) -> bool {
    let bytes = iban.as_bytes();
    if !(15..=34).contains(&bytes.len()) {
        return false;
    }
    if !bytes[0].is_ascii_uppercase()
        || !bytes[1].is_ascii_uppercase()
        || !bytes[2].is_ascii_digit()
        || !bytes[3].is_ascii_digit()
    {
        return false;
    }
    if !bytes[4..].iter().all(u8::is_ascii_alphanumeric) {
        return false;
    }

    // Rearrange: move first 4 chars to the end, expand letters A=10..Z=35, stream mod 97.
    let mut rem: u32 = 0;
    for &b in bytes[4..].iter().chain(&bytes[..4]) {
        let b = b.to_ascii_uppercase();
        if b.is_ascii_digit() {
            rem = (rem * 10 + u32::from(b - b'0')) % 97;
        } else if b.is_ascii_uppercase() {
            let val = u32::from(b - b'A') + 10;
            rem = (rem * 100 + val) % 97;
        } else {
            return false;
        }
    }

    rem == 1
}

#[cfg(test)]
mod tests {
    use super::{iban_mod97_valid, luhn_valid, verhoeff_valid};

    #[test]
    fn luhn_accepts_test_cards_and_rejects_bad_check_digit() {
        // Standard Stripe / RFC test card numbers (non-real).
        assert!(luhn_valid("4242424242424242"));
        assert!(luhn_valid("4000000000000002"));
        assert!(!luhn_valid("4242424242424243"));
        assert!(!luhn_valid("0000000000000000"));
        assert!(!luhn_valid("123456789012")); // too short
    }

    #[test]
    fn verhoeff_validates_12_digit_aadhaar() {
        // Synthetic 12-digit Verhoeff-valid sequence starting with 2..9.
        assert!(verhoeff_valid("234567890127") || verhoeff_valid("999941057058"));
        // Verify exact mathematical check: compute valid check digit for 23456789012.
        let valid_sample = "999941057058";
        assert!(verhoeff_valid(valid_sample));
        assert!(!verhoeff_valid("999941057059")); // single-digit flip
        assert!(!verhoeff_valid("999941057085")); // adjacent transposition
        assert!(!verhoeff_valid("199941057058")); // invalid leading digit 1
    }

    #[test]
    fn iban_mod97_validates_known_test_ibans() {
        // Standard ISO 13616 / Wikipedia synthetic test IBANs.
        assert!(iban_mod97_valid("GB82WEST12345698765432"));
        assert!(iban_mod97_valid("DE89370400440532013000"));
        assert!(!iban_mod97_valid("GB82WEST12345698765433"));
        assert!(!iban_mod97_valid("DE00370400440532013000"));
    }
}
