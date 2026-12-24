//! Recover ambiguous connection-string punctuation with a focused second
//! observation. Never interpret a zero followed by a hostname as proof of @.

use ashfade_core::{BBox, OcrOutput, Word};
use image::RgbImage;

use super::{OcrsBackend, is_dark_mode_image};

impl OcrsBackend {
    pub(super) fn retry_url_punctuation(&self, image: &RgbImage, output: &mut OcrOutput) {
        // Bound extra inference on large logs. A skipped or unsuccessful retry
        // leaves the original sensitive assignment for conservative masking.
        for word in output
            .lines
            .iter_mut()
            .flat_map(|l| &mut l.words)
            .filter(|w| candidate(&w.text))
            .take(4)
        {
            let area = word
                .bbox
                .padded(word.bbox.height / 4, image.width(), image.height());
            if u64::from(area.width) * u64::from(area.height) > 250_000 {
                continue;
            }
            let crop = image::imageops::crop_imm(image, area.x, area.y, area.width, area.height)
                .to_image();
            // Do not recurse through adaptive preprocessing.
            let Ok(retry) = self.recognize_preprocessed(&crop, 1, is_dark_mode_image(&crop)) else {
                continue;
            };
            for observed in retry.lines.iter().flat_map(|line| &line.words) {
                if corroborate(word, observed, area) {
                    break;
                }
            }
        }
    }
}

fn candidate(text: &str) -> bool {
    let Some((_, rest)) = text.split_once(":/") else {
        return false;
    };
    let authority = rest
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    text.is_ascii()
        && !text.contains('@')
        && authority.split_once(':').is_some_and(|(user, tail)| {
            !user.is_empty() && tail.contains('0') && tail.contains('.')
        })
}

// Require the same scheme, username and entire password, a visible @ at the
// same glyph, and a dotted host. Keep the original host and path transcription.
fn corroborate(word: &mut Word, retry: &Word, area: BBox) -> bool {
    let Some((scheme, value)) = retry.text.split_once("://") else {
        return false;
    };
    let Some((credentials, suffix)) = value.split_once('@') else {
        return false;
    };
    let host = suffix
        .split([':', '/', '?', '#'])
        .next()
        .unwrap_or_default();
    if !retry.text.is_ascii()
        || !word.text.is_ascii()
        || retry.char_boxes.len() != retry.text.len()
        || word.char_boxes.len() != word.text.len()
        || suffix.contains('@')
        || !host.contains('.')
        || !host.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        || !credentials
            .split_once(':')
            .is_some_and(|(u, p)| !u.is_empty() && !p.is_empty())
        || credentials.contains(['/', '?', '#'])
    {
        return false;
    }
    let Some(original) = word
        .text
        .strip_prefix(scheme)
        .and_then(|s| s.strip_prefix(":/"))
    else {
        return false;
    };
    let missing_slash = !original.starts_with('/');
    let original = original.strip_prefix('/').unwrap_or(original);
    let Some(rest) = original
        .strip_prefix(credentials)
        .and_then(|s| s.strip_prefix('0'))
    else {
        return false;
    };
    // The last hostname glyph can vary between reads. Allow a single
    // substitution there, never a changed port, path, or host boundary.
    if rest.len() != suffix.len()
        || rest[host.len()..] != suffix[host.len()..]
        || rest.split('.').next() != host.split('.').next()
        || rest[..host.len()]
            .bytes()
            .zip(host.bytes())
            .filter(|(a, b)| a != b)
            .count()
            > 1
    {
        return false;
    }
    let at = retry.text.len() - suffix.len() - 1;
    let index = at - usize::from(missing_slash);
    let translate = |mut b: BBox| {
        b.x += area.x;
        b.y += area.y;
        b
    };
    let observed = translate(retry.char_boxes[at]);
    let original = word.char_boxes[index];
    if original.width == 0
        || original.height == 0
        || observed.width == 0
        || observed.height == 0
        || original.bottom().abs_diff(observed.bottom()) > original.height / 3
        || original.x.abs_diff(observed.x) > original.width / 3
        || original.y.abs_diff(observed.y) > original.height / 3
        || original.right().abs_diff(observed.right()) > original.width / 3
    {
        return false;
    }
    word.text.replace_range(index..=index, "@");
    if missing_slash {
        let slash = scheme.len() + 2;
        word.text.insert(slash, '/');
        word.char_boxes[slash - 1] = translate(retry.char_boxes[slash - 1]);
        word.char_boxes
            .insert(slash, translate(retry.char_boxes[slash]));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashfade_core::detect::{ContextDetector, Detector, Preset};

    const UNCERTAIN: &str = "DATABASE_URL=postgres://fake:fake990db.test:5432/demo";
    const CONFIRMED: &str = "DATABASE_URL=postgres://fake:fake99@db.test:5432/demo";

    fn observation(text: &str) -> Word {
        let bbox = BBox::new(0, 0, text.len() as u32 * 8, 18);
        Word {
            text: text.into(),
            bbox,
            char_boxes: (0..text.len() as u32)
                .map(|i| BBox::new(i * 8, 0, 8, 18))
                .collect(),
        }
    }

    #[test]
    fn ambiguous_zero_stays_fully_masked_without_independent_confirmation() {
        assert!(candidate(UNCERTAIN));
        assert!(!candidate(CONFIRMED));
        assert!(!candidate("https://db.test:8080/"));
        let base = observation(UNCERTAIN);
        for retry in [
            UNCERTAIN.to_owned(),
            CONFIRMED.replace("fake99", "fake98"),
            CONFIRMED.replace("db.test", "qa.test"),
            CONFIRMED.replace("5432", "1234"),
            CONFIRMED.replace("db.test", "db@test"),
            CONFIRMED.replace("db.test", "db"),
        ] {
            let mut word = base.clone();
            assert!(!corroborate(&mut word, &observation(&retry), base.bbox));
            assert_eq!(word, base);
            let matches = ContextDetector.detect(&word.text, Preset::Balanced);
            assert_eq!(
                &word.text[matches[0].span.clone()],
                UNCERTAIN.split_once('=').unwrap().1
            );
        }
    }

    #[test]
    fn corrected_url_requires_matching_geometry_and_only_masks_credentials() {
        let mut word = observation(UNCERTAIN);
        let retry = observation(CONFIRMED);
        assert!(!corroborate(&mut word, &retry, BBox::new(12, 0, 500, 18)));
        let mut missing = retry.clone();
        missing.char_boxes.pop();
        assert!(!corroborate(&mut word, &missing, retry.bbox));
        assert!(corroborate(&mut word, &retry, retry.bbox));
        assert_eq!(word, retry);
        let matches = ContextDetector.detect(&word.text, Preset::Balanced);
        assert_eq!(&word.text[matches[0].span.clone()], "fake:fake99");
    }
}
