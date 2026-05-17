#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteOrderMark {
    None,
    Utf8,
    Utf16Le,
    Utf16Be,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    Crlf,
    Cr,
    Mixed,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStyle {
    pub bom: ByteOrderMark,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
    pub has_final_newline: bool,
}

impl FileStyle {
    pub fn detect(bytes: &[u8]) -> Self {
        let bom = detect_bom(bytes);
        let encoding = match bom {
            ByteOrderMark::None => TextEncoding::Utf8,
            ByteOrderMark::Utf8 => TextEncoding::Utf8Bom,
            ByteOrderMark::Utf16Le => TextEncoding::Utf16Le,
            ByteOrderMark::Utf16Be => TextEncoding::Utf16Be,
        };

        Self {
            bom,
            encoding,
            line_ending: detect_line_ending_for_encoding(bytes, encoding),
            has_final_newline: has_final_newline_for_encoding(bytes, encoding),
        }
    }
}

pub fn detect_bom(bytes: &[u8]) -> ByteOrderMark {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        ByteOrderMark::Utf8
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        ByteOrderMark::Utf16Le
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        ByteOrderMark::Utf16Be
    } else {
        ByteOrderMark::None
    }
}

pub fn detect_line_ending(bytes: &[u8]) -> LineEnding {
    detect_line_ending_from_units(bytes.iter().map(|byte| u16::from(*byte)))
}

fn detect_line_ending_for_encoding(bytes: &[u8], encoding: TextEncoding) -> LineEnding {
    match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => detect_line_ending(bytes),
        TextEncoding::Utf16Le => detect_line_ending_from_units(utf16_units(bytes, Endian::Little)),
        TextEncoding::Utf16Be => detect_line_ending_from_units(utf16_units(bytes, Endian::Big)),
    }
}

fn detect_line_ending_from_units<I>(units: I) -> LineEnding
where
    I: IntoIterator<Item = u16>,
{
    let mut has_lf = false;
    let mut has_crlf = false;
    let mut has_cr = false;
    let mut iter = units.into_iter().peekable();

    while let Some(unit) = iter.next() {
        match unit {
            0x000D if iter.peek() == Some(&0x000A) => {
                has_crlf = true;
                iter.next();
            }
            0x000D => {
                has_cr = true;
            }
            0x000A => {
                has_lf = true;
            }
            _ => {}
        }
    }

    match (has_lf, has_crlf, has_cr) {
        (false, false, false) => LineEnding::None,
        (true, false, false) => LineEnding::Lf,
        (false, true, false) => LineEnding::Crlf,
        (false, false, true) => LineEnding::Cr,
        _ => LineEnding::Mixed,
    }
}

pub fn has_final_newline(bytes: &[u8]) -> bool {
    bytes.ends_with(b"\n") || bytes.ends_with(b"\r")
}

fn has_final_newline_for_encoding(bytes: &[u8], encoding: TextEncoding) -> bool {
    match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => has_final_newline(bytes),
        TextEncoding::Utf16Le => bytes.ends_with(&[0x0A, 0x00]) || bytes.ends_with(&[0x0D, 0x00]),
        TextEncoding::Utf16Be => bytes.ends_with(&[0x00, 0x0A]) || bytes.ends_with(&[0x00, 0x0D]),
    }
}

#[derive(Debug, Clone, Copy)]
enum Endian {
    Little,
    Big,
}

fn utf16_units(bytes: &[u8], endian: Endian) -> impl Iterator<Item = u16> + '_ {
    let body = if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        &bytes[2..]
    } else {
        bytes
    };

    body.chunks_exact(2).map(move |chunk| match endian {
        Endian::Little => u16::from_le_bytes([chunk[0], chunk[1]]),
        Endian::Big => u16::from_be_bytes([chunk[0], chunk[1]]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_bom_status() {
        assert_eq!(detect_bom(b"hello"), ByteOrderMark::None);
        assert_eq!(detect_bom(&[0xEF, 0xBB, 0xBF, b'h']), ByteOrderMark::Utf8);
        assert_eq!(detect_bom(&[0xFF, 0xFE, b'h', 0]), ByteOrderMark::Utf16Le);
        assert_eq!(detect_bom(&[0xFE, 0xFF, 0, b'h']), ByteOrderMark::Utf16Be);
    }

    #[test]
    fn detects_line_endings() {
        assert_eq!(detect_line_ending(b"a\nb\n"), LineEnding::Lf);
        assert_eq!(detect_line_ending(b"a\r\nb\r\n"), LineEnding::Crlf);
        assert_eq!(detect_line_ending(b"a\rb\r"), LineEnding::Cr);
        assert_eq!(detect_line_ending(b"a\r\nb\n"), LineEnding::Mixed);
        assert_eq!(detect_line_ending(b"abc"), LineEnding::None);
        assert_eq!(detect_line_ending(b""), LineEnding::None);
    }

    #[test]
    fn detects_utf16_line_endings() {
        let utf16le_crlf = [
            0xFF, 0xFE, b'a', 0x00, 0x0D, 0x00, 0x0A, 0x00, b'b', 0x00, 0x0D, 0x00, 0x0A, 0x00,
        ];
        let utf16be_lf = [0xFE, 0xFF, 0x00, b'a', 0x00, 0x0A, 0x00, b'b', 0x00, 0x0A];

        assert_eq!(
            FileStyle::detect(&utf16le_crlf).line_ending,
            LineEnding::Crlf
        );
        assert!(FileStyle::detect(&utf16le_crlf).has_final_newline);
        assert_eq!(FileStyle::detect(&utf16be_lf).line_ending, LineEnding::Lf);
        assert!(FileStyle::detect(&utf16be_lf).has_final_newline);
    }

    #[test]
    fn detects_final_newline() {
        assert!(has_final_newline(b"a\n"));
        assert!(has_final_newline(b"a\r\n"));
        assert!(!has_final_newline(b"a"));
        assert!(!has_final_newline(b""));
    }
}
