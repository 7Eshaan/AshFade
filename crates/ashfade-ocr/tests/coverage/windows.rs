//! Evaluation only. Requires a Windows installation with English OCR available.
//! Use the same pixel checks as the shipping backends. Never fetch language packs.
use ashfade_core::{BBox, OcrBackend, OcrError, OcrOutput, TextLine, Word};
use image::RgbImage;
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    core::{HSTRING, Result},
};

struct Native(OcrEngine);

impl Native {
    fn read(&self, image: &RgbImage) -> Result<OcrOutput> {
        let gray = image::imageops::grayscale(image);
        let writer = DataWriter::new()?;
        writer.WriteBytes(gray.as_raw())?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Gray8,
            i32::try_from(image.width()).unwrap(),
            i32::try_from(image.height()).unwrap(),
        )?;
        let result = self.0.RecognizeAsync(&bitmap)?.join()?;
        let mut lines = Vec::new();
        let rows = result.Lines()?;
        for i in 0..rows.Size()? {
            let items = rows.GetAt(i)?.Words()?;
            let mut words = Vec::new();
            for j in 0..items.Size()? {
                let word = items.GetAt(j)?;
                let bounds = word.BoundingRect()?;
                let left = bounds.X.floor() as u32;
                let top = bounds.Y.floor() as u32;
                let right = ((bounds.X + bounds.Width).ceil() as u32).min(image.width());
                let bottom = ((bounds.Y + bounds.Height).ceil() as u32).min(image.height());
                if right > left && bottom > top {
                    words.push(Word::new(
                        word.Text()?.to_string(),
                        BBox::new(left, top, right - left, bottom - top),
                    ));
                }
            }
            if let Some(bbox) = words.iter().map(|word| word.bbox).reduce(BBox::union) {
                lines.push(TextLine { words, bbox });
            }
        }
        Ok(OcrOutput { lines })
    }
}

impl OcrBackend for Native {
    fn name(&self) -> &'static str {
        "windows-media-ocr"
    }
    fn recognize(&self, image: &RgbImage) -> std::result::Result<OcrOutput, OcrError> {
        self.read(image)
            .map_err(|e| OcrError::Backend(format!("Windows OCR failed ({:?})", e.code())))
    }
}

#[test]
#[ignore = "evaluation only, requires Windows English OCR support"]
fn native_windows_coverage() {
    let language = Language::CreateLanguage(&HSTRING::from("en-US")).unwrap();
    let engine =
        OcrEngine::TryCreateFromLanguage(&language).expect("Windows English OCR unavailable");
    super::evaluate(Native(engine));
}
