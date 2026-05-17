use crate::Result;
use crate::file_style::{ByteOrderMark, FileStyle, TextEncoding};
use std::fs;
use std::path::Path;

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    pub style: FileStyle,
    pub text: String,
}

impl TextFile {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let style = FileStyle::detect(bytes);
        let text_bytes = match style.bom {
            ByteOrderMark::None => bytes,
            ByteOrderMark::Utf8 => &bytes[UTF8_BOM.len()..],
            ByteOrderMark::Utf16Le | ByteOrderMark::Utf16Be => {
                return Err(format!("unsupported text encoding: {:?}", style.encoding).into());
            }
        };

        let text = std::str::from_utf8(text_bytes)
            .map_err(|error| format!("invalid UTF-8 text: {error}"))?
            .to_owned();

        Ok(Self { style, text })
    }

    pub fn read_from_path(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)
            .map_err(|error| format!("failed to read {}: {error}", path.display()))?;

        Self::from_bytes(&bytes)
    }

    pub fn encode_preserving_style(&self) -> Result<Vec<u8>> {
        match self.style.encoding {
            TextEncoding::Utf8 => Ok(self.text.as_bytes().to_vec()),
            TextEncoding::Utf8Bom => {
                let mut bytes = Vec::with_capacity(UTF8_BOM.len() + self.text.len());
                bytes.extend_from_slice(UTF8_BOM);
                bytes.extend_from_slice(self.text.as_bytes());
                Ok(bytes)
            }
            TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
                Err(format!("unsupported text encoding: {:?}", self.style.encoding).into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_style::{ByteOrderMark, LineEnding};

    fn round_trips(bytes: &[u8]) {
        let text_file = TextFile::from_bytes(bytes).expect("text file should decode");
        let encoded = text_file
            .encode_preserving_style()
            .expect("text file should encode");

        assert_eq!(encoded, bytes);
    }

    #[test]
    fn utf8_without_bom_round_trips_exactly() {
        round_trips(b"hello\nworld\n");
    }

    #[test]
    fn utf8_with_bom_round_trips_exactly() {
        round_trips(&[0xEF, 0xBB, 0xBF, b'h', b'e', b'l', b'l', b'o']);
    }

    #[test]
    fn line_endings_round_trip_exactly() {
        round_trips(b"a\nb\n");
        round_trips(b"a\r\nb\r\n");
        round_trips(b"a");
    }

    #[test]
    fn utf8_bom_is_not_in_text() {
        let text_file = TextFile::from_bytes(&[0xEF, 0xBB, 0xBF, b'h']).expect("valid UTF-8 BOM");

        assert_eq!(text_file.style.bom, ByteOrderMark::Utf8);
        assert_eq!(text_file.text, "h");
    }

    #[test]
    fn detects_style_before_decoding() {
        let text_file = TextFile::from_bytes(b"a\r\nb\r\n").expect("valid UTF-8");

        assert_eq!(text_file.style.line_ending, LineEnding::Crlf);
        assert!(text_file.style.has_final_newline);
    }

    #[test]
    fn rejects_unsupported_utf16() {
        let error = TextFile::from_bytes(&[0xFF, 0xFE, b'h', 0])
            .expect_err("UTF-16 should be detected but unsupported");

        assert!(error.to_string().contains("unsupported text encoding"));
    }
}
