use crate::Result;
use crate::file_style::LineEnding;
use crate::text_file::TextFile;
use std::num::NonZeroUsize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertPlacement {
    Before,
    After,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertEdit {
    pub anchor: String,
    pub placement: InsertPlacement,
    pub occurrence: Option<NonZeroUsize>,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertOutcome {
    pub selected_occurrence: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineSpan {
    content_start: usize,
    content_end: usize,
    terminator_start: usize,
    terminator_end: usize,
}

pub fn apply_insert(text_file: &mut TextFile, edit: &InsertEdit) -> Result<InsertOutcome> {
    if edit.anchor.is_empty() {
        return Err("anchor must not be empty".into());
    }

    let target_eol = text_file.style.line_ending;
    let normalized_content = normalize_insert_content(&edit.content, target_eol)?;
    let spans = scan_line_spans(&text_file.text);
    let matches = matching_lines(&text_file.text, &spans, &edit.anchor);
    let selected_occurrence = select_occurrence(matches.len(), edit.occurrence)?;
    let selected_span = matches[selected_occurrence - 1];
    let eol = line_ending_text(target_eol)?;
    let insert_text = build_insert_text(edit.placement, selected_span, &normalized_content, eol);
    let insert_at = match edit.placement {
        InsertPlacement::Before => selected_span.content_start,
        InsertPlacement::After => {
            if selected_span.terminator_start == selected_span.terminator_end {
                selected_span.content_end
            } else {
                selected_span.terminator_end
            }
        }
    };

    text_file.text.insert_str(insert_at, &insert_text);

    Ok(InsertOutcome {
        selected_occurrence,
    })
}

pub fn normalize_insert_content(raw: &str, target_eol: LineEnding) -> Result<String> {
    let eol = line_ending_text(target_eol)?;
    let without_trailing_terminators = trim_trailing_line_terminators(raw);
    if without_trailing_terminators.is_empty() {
        return Err("content must not be empty".into());
    }

    Ok(normalize_line_terminators(
        without_trailing_terminators,
        eol,
    ))
}

fn line_ending_text(line_ending: LineEnding) -> Result<&'static str> {
    match line_ending {
        LineEnding::Lf => Ok("\n"),
        LineEnding::Crlf => Ok("\r\n"),
        LineEnding::Cr => Ok("\r"),
        LineEnding::Mixed => Err("unsupported line ending style for insert: Mixed".into()),
        LineEnding::None => Err("unsupported line ending style for insert: None".into()),
    }
}

fn trim_trailing_line_terminators(raw: &str) -> &str {
    let mut end = raw.len();
    while end > 0 {
        let bytes = raw.as_bytes();
        match bytes[end - 1] {
            b'\n' => {
                end -= 1;
                if end > 0 && bytes[end - 1] == b'\r' {
                    end -= 1;
                }
            }
            b'\r' => end -= 1,
            _ => break,
        }
    }

    &raw[..end]
}

fn normalize_line_terminators(raw: &str, target_eol: &str) -> String {
    let mut normalized = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                normalized.push_str(target_eol);
                index += 2;
            }
            b'\r' | b'\n' => {
                normalized.push_str(target_eol);
                index += 1;
            }
            _ => {
                let next = raw[index..]
                    .find(['\r', '\n'])
                    .map(|offset| index + offset)
                    .unwrap_or(raw.len());
                normalized.push_str(&raw[index..next]);
                index = next;
            }
        }
    }

    normalized
}

fn scan_line_spans(text: &str) -> Vec<LineSpan> {
    if text.is_empty() {
        return vec![LineSpan {
            content_start: 0,
            content_end: 0,
            terminator_start: 0,
            terminator_end: 0,
        }];
    }

    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut content_start = 0;
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                spans.push(LineSpan {
                    content_start,
                    content_end: index,
                    terminator_start: index,
                    terminator_end: index + 2,
                });
                index += 2;
                content_start = index;
            }
            b'\r' | b'\n' => {
                spans.push(LineSpan {
                    content_start,
                    content_end: index,
                    terminator_start: index,
                    terminator_end: index + 1,
                });
                index += 1;
                content_start = index;
            }
            _ => index += 1,
        }
    }

    spans.push(LineSpan {
        content_start,
        content_end: text.len(),
        terminator_start: text.len(),
        terminator_end: text.len(),
    });

    spans
}

fn matching_lines<'a>(text: &'a str, spans: &'a [LineSpan], anchor: &str) -> Vec<&'a LineSpan> {
    spans
        .iter()
        .filter(|span| text[span.content_start..span.content_end].contains(anchor))
        .collect()
}

fn select_occurrence(match_count: usize, occurrence: Option<NonZeroUsize>) -> Result<usize> {
    match (match_count, occurrence) {
        (0, Some(requested)) => Err(format!(
            "anchor occurrence {} was requested, but only 0 matches were found",
            requested
        )
        .into()),
        (0, None) => Err("anchor matched 0 lines".into()),
        (1, None) => Ok(1),
        (count, None) => {
            Err(format!("anchor matched {count} lines; pass --occurrence N to choose one").into())
        }
        (count, Some(requested)) if requested.get() <= count => Ok(requested.get()),
        (count, Some(requested)) => Err(format!(
            "anchor occurrence {} was requested, but only {} matches were found",
            requested, count
        )
        .into()),
    }
}

fn build_insert_text(
    placement: InsertPlacement,
    selected_span: &LineSpan,
    normalized_content: &str,
    eol: &str,
) -> String {
    match placement {
        InsertPlacement::Before => format!("{normalized_content}{eol}"),
        InsertPlacement::After
            if selected_span.terminator_start == selected_span.terminator_end =>
        {
            format!("{eol}{normalized_content}")
        }
        InsertPlacement::After => format!("{normalized_content}{eol}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_style::LineEnding;

    fn text_file(text: &str) -> TextFile {
        TextFile::from_bytes(text.as_bytes()).expect("valid text file")
    }

    fn occurrence(n: usize) -> Option<NonZeroUsize> {
        Some(NonZeroUsize::new(n).expect("non-zero occurrence"))
    }

    fn insert(anchor: &str, placement: InsertPlacement, content: &str) -> InsertEdit {
        InsertEdit {
            anchor: anchor.to_owned(),
            placement,
            occurrence: None,
            content: content.to_owned(),
        }
    }

    #[test]
    fn after_inserts_after_unique_substring_line_match() -> Result<()> {
        let mut file = text_file("one\npublic class Bar\nthree\n");

        let outcome = apply_insert(
            &mut file,
            &insert("class Bar", InsertPlacement::After, "    void Save() {}"),
        )?;

        assert_eq!(outcome.selected_occurrence, 1);
        assert_eq!(
            file.text,
            "one\npublic class Bar\n    void Save() {}\nthree\n"
        );
        Ok(())
    }

    #[test]
    fn before_inserts_before_unique_substring_line_match() -> Result<()> {
        let mut file = text_file("one\npublic void Save()\nthree\n");

        apply_insert(
            &mut file,
            &insert("public void Save", InsertPlacement::Before, "    // TODO"),
        )?;

        assert_eq!(file.text, "one\n    // TODO\npublic void Save()\nthree\n");
        Ok(())
    }

    #[test]
    fn matching_is_case_sensitive() {
        let mut file = text_file("public class bar\n");
        let original = file.text.clone();
        let error = apply_insert(
            &mut file,
            &insert("class Bar", InsertPlacement::After, "inserted"),
        )
        .expect_err("case mismatch should fail");

        assert!(error.to_string().contains("anchor matched 0 lines"));
        assert_eq!(file.text, original);
    }

    #[test]
    fn zero_matches_fails() {
        let mut file = text_file("one\ntwo\n");
        let error = apply_insert(
            &mut file,
            &insert("missing", InsertPlacement::After, "inserted"),
        )
        .expect_err("missing anchor should fail");

        assert!(error.to_string().contains("anchor matched 0 lines"));
    }

    #[test]
    fn multiple_matches_without_occurrence_fails() {
        let mut file = text_file("class Bar\nclass Bar\n");
        let error = apply_insert(
            &mut file,
            &insert("class Bar", InsertPlacement::After, "inserted"),
        )
        .expect_err("ambiguous anchor should fail");

        assert!(
            error
                .to_string()
                .contains("anchor matched 2 lines; pass --occurrence N to choose one")
        );
    }

    #[test]
    fn multiple_matches_with_occurrence_one_patches_first() -> Result<()> {
        let mut file = text_file("class Bar\nclass Bar\n");
        let mut edit = insert("class Bar", InsertPlacement::After, "inserted");
        edit.occurrence = occurrence(1);

        let outcome = apply_insert(&mut file, &edit)?;

        assert_eq!(outcome.selected_occurrence, 1);
        assert_eq!(file.text, "class Bar\ninserted\nclass Bar\n");
        Ok(())
    }

    #[test]
    fn multiple_matches_with_occurrence_two_patches_second() -> Result<()> {
        let mut file = text_file("class Bar\nclass Bar\n");
        let mut edit = insert("class Bar", InsertPlacement::After, "inserted");
        edit.occurrence = occurrence(2);

        let outcome = apply_insert(&mut file, &edit)?;

        assert_eq!(outcome.selected_occurrence, 2);
        assert_eq!(file.text, "class Bar\nclass Bar\ninserted\n");
        Ok(())
    }

    #[test]
    fn out_of_range_occurrence_fails() {
        let mut file = text_file("class Bar\nclass Bar\n");
        let mut edit = insert("class Bar", InsertPlacement::After, "inserted");
        edit.occurrence = occurrence(4);

        let error = apply_insert(&mut file, &edit).expect_err("out of range should fail");

        assert!(
            error
                .to_string()
                .contains("anchor occurrence 4 was requested, but only 2 matches were found")
        );
    }

    #[test]
    fn failed_insert_leaves_text_unchanged() {
        let mut file = text_file("class Bar\n");
        let original = file.text.clone();

        let error = apply_insert(&mut file, &insert("missing", InsertPlacement::After, "x"))
            .expect_err("insert should fail");

        assert!(error.to_string().contains("anchor matched 0 lines"));
        assert_eq!(file.text, original);
    }

    #[test]
    fn scans_a_blank_line_between_lines_and_final_empty_line() {
        let spans = scan_line_spans("a\n\nb\n");

        assert_eq!(
            spans,
            vec![
                LineSpan {
                    content_start: 0,
                    content_end: 1,
                    terminator_start: 1,
                    terminator_end: 2,
                },
                LineSpan {
                    content_start: 2,
                    content_end: 2,
                    terminator_start: 2,
                    terminator_end: 3,
                },
                LineSpan {
                    content_start: 3,
                    content_end: 4,
                    terminator_start: 4,
                    terminator_end: 5,
                },
                LineSpan {
                    content_start: 5,
                    content_end: 5,
                    terminator_start: 5,
                    terminator_end: 5,
                },
            ]
        );
    }

    #[test]
    fn scans_trailing_final_empty_line() {
        let spans = scan_line_spans("a\n");

        assert_eq!(
            spans,
            vec![
                LineSpan {
                    content_start: 0,
                    content_end: 1,
                    terminator_start: 1,
                    terminator_end: 2,
                },
                LineSpan {
                    content_start: 2,
                    content_end: 2,
                    terminator_start: 2,
                    terminator_end: 2,
                },
            ]
        );
    }

    #[test]
    fn scans_single_empty_terminated_line() {
        let spans = scan_line_spans("\n");

        assert_eq!(
            spans,
            vec![
                LineSpan {
                    content_start: 0,
                    content_end: 0,
                    terminator_start: 0,
                    terminator_end: 1,
                },
                LineSpan {
                    content_start: 1,
                    content_end: 1,
                    terminator_start: 1,
                    terminator_end: 1,
                },
            ]
        );
    }

    #[test]
    fn scans_empty_text() {
        let spans = scan_line_spans("");

        assert_eq!(
            spans,
            vec![LineSpan {
                content_start: 0,
                content_end: 0,
                terminator_start: 0,
                terminator_end: 0,
            }]
        );
    }

    #[test]
    fn normalizes_lf_input_to_lf_target() -> Result<()> {
        assert_eq!(
            normalize_insert_content("a\n\nb", LineEnding::Lf)?,
            "a\n\nb"
        );
        Ok(())
    }

    #[test]
    fn normalizes_lf_input_to_crlf_target() -> Result<()> {
        assert_eq!(
            normalize_insert_content("a\nb", LineEnding::Crlf)?,
            "a\r\nb"
        );
        Ok(())
    }

    #[test]
    fn normalizes_crlf_input_to_lf_target() -> Result<()> {
        assert_eq!(normalize_insert_content("a\r\nb", LineEnding::Lf)?, "a\nb");
        Ok(())
    }

    #[test]
    fn normalizes_cr_input_to_crlf_target() -> Result<()> {
        assert_eq!(
            normalize_insert_content("a\rb", LineEnding::Crlf)?,
            "a\r\nb"
        );
        Ok(())
    }

    #[test]
    fn removes_trailing_single_terminator() -> Result<()> {
        assert_eq!(normalize_insert_content("a\n", LineEnding::Lf)?, "a");
        Ok(())
    }

    #[test]
    fn removes_trailing_multiple_terminators() -> Result<()> {
        assert_eq!(normalize_insert_content("a\n\n", LineEnding::Lf)?, "a");
        Ok(())
    }

    #[test]
    fn preserves_internal_blank_lines() -> Result<()> {
        assert_eq!(
            normalize_insert_content("a\n\n\nb", LineEnding::Lf)?,
            "a\n\n\nb"
        );
        Ok(())
    }

    #[test]
    fn preserves_leading_blank_lines() -> Result<()> {
        assert_eq!(normalize_insert_content("\n\na", LineEnding::Lf)?, "\n\na");
        Ok(())
    }

    #[test]
    fn all_newline_content_fails_as_empty() {
        let error = normalize_insert_content("\r\n\n\r", LineEnding::Lf)
            .expect_err("all terminators should be empty");

        assert!(error.to_string().contains("content must not be empty"));
    }

    #[test]
    fn empty_content_fails() {
        let error =
            normalize_insert_content("", LineEnding::Lf).expect_err("empty content should fail");

        assert!(error.to_string().contains("content must not be empty"));
    }

    #[test]
    fn mixed_target_line_ending_fails() {
        let error =
            normalize_insert_content("a", LineEnding::Mixed).expect_err("mixed target should fail");

        assert!(
            error
                .to_string()
                .contains("unsupported line ending style for insert: Mixed")
        );
    }

    #[test]
    fn no_line_ending_target_style_fails_normalization() {
        let error =
            normalize_insert_content("a", LineEnding::None).expect_err("none target should fail");

        assert!(
            error
                .to_string()
                .contains("unsupported line ending style for insert: None")
        );
    }

    #[test]
    fn lf_target_remains_lf() -> Result<()> {
        let mut file = text_file("a\nb\n");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x"))?;

        assert_eq!(file.style.line_ending, LineEnding::Lf);
        assert_eq!(file.text, "a\nx\nb\n");
        Ok(())
    }

    #[test]
    fn crlf_target_remains_crlf() -> Result<()> {
        let mut file = TextFile::from_bytes(b"a\r\nb\r\n")?;

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x"))?;

        assert_eq!(file.style.line_ending, LineEnding::Crlf);
        assert_eq!(file.text, "a\r\nx\r\nb\r\n");
        Ok(())
    }

    #[test]
    fn cr_target_remains_cr() -> Result<()> {
        let mut file = TextFile::from_bytes(b"a\rb\r")?;

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x"))?;

        assert_eq!(file.style.line_ending, LineEnding::Cr);
        assert_eq!(file.text, "a\rx\rb\r");
        Ok(())
    }

    #[test]
    fn lf_content_inserted_into_crlf_target_becomes_crlf() -> Result<()> {
        let mut file = TextFile::from_bytes(b"a\r\nb\r\n")?;

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x\ny"))?;

        assert_eq!(file.text, "a\r\nx\r\ny\r\nb\r\n");
        Ok(())
    }

    #[test]
    fn crlf_content_inserted_into_lf_target_becomes_lf() -> Result<()> {
        let mut file = text_file("a\nb\n");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x\r\ny"))?;

        assert_eq!(file.text, "a\nx\ny\nb\n");
        Ok(())
    }

    #[test]
    fn mixed_target_line_endings_fail() {
        let mut file = TextFile::from_bytes(b"a\r\nb\n").expect("mixed UTF-8 file loads");
        let original = file.text.clone();

        let error = apply_insert(&mut file, &insert("a", InsertPlacement::After, "x"))
            .expect_err("mixed target should fail");

        assert!(
            error
                .to_string()
                .contains("unsupported line ending style for insert: Mixed")
        );
        assert_eq!(file.text, original);
    }

    #[test]
    fn no_line_ending_target_fails() {
        let mut file = text_file("abc");
        let original = file.text.clone();

        let error = apply_insert(&mut file, &insert("abc", InsertPlacement::After, "x"))
            .expect_err("no line ending target should fail");

        assert!(
            error
                .to_string()
                .contains("unsupported line ending style for insert: None")
        );
        assert_eq!(file.text, original);
    }

    #[test]
    fn file_with_final_newline_keeps_final_newline() -> Result<()> {
        let mut file = text_file("a\nb\n");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x"))?;

        assert!(file.text.ends_with('\n'));
        assert_eq!(file.style.has_final_newline, true);
        Ok(())
    }

    #[test]
    fn file_without_final_newline_keeps_no_final_newline() -> Result<()> {
        let mut file = text_file("a\nb");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x"))?;

        assert!(!file.text.ends_with('\n'));
        assert_eq!(file.text, "a\nx\nb");
        Ok(())
    }

    #[test]
    fn after_final_unterminated_line_adds_separator_but_no_final_eol() -> Result<()> {
        let mut file = text_file("a\nmatch");

        apply_insert(
            &mut file,
            &insert("match", InsertPlacement::After, "inserted"),
        )?;

        assert_eq!(file.text, "a\nmatch\ninserted");
        assert!(!file.text.ends_with('\n'));
        Ok(())
    }

    #[test]
    fn before_final_unterminated_line_preserves_no_final_eol() -> Result<()> {
        let mut file = text_file("a\nmatch");

        apply_insert(
            &mut file,
            &insert("match", InsertPlacement::Before, "inserted"),
        )?;

        assert_eq!(file.text, "a\ninserted\nmatch");
        assert!(!file.text.ends_with('\n'));
        Ok(())
    }

    #[test]
    fn content_with_no_trailing_newline_inserts_as_complete_block() -> Result<()> {
        let mut file = text_file("a\nb\n");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x\ny"))?;

        assert_eq!(file.text, "a\nx\ny\nb\n");
        Ok(())
    }

    #[test]
    fn content_with_one_trailing_newline_does_not_create_extra_blank_line() -> Result<()> {
        let mut file = text_file("a\nb\n");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x\n"))?;

        assert_eq!(file.text, "a\nx\nb\n");
        Ok(())
    }

    #[test]
    fn content_with_multiple_trailing_newlines_does_not_create_extra_blank_lines() -> Result<()> {
        let mut file = text_file("a\nb\n");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x\n\n"))?;

        assert_eq!(file.text, "a\nx\nb\n");
        Ok(())
    }

    #[test]
    fn content_with_multiple_internal_blank_lines_preserves_them() -> Result<()> {
        let mut file = text_file("a\nb\n");

        apply_insert(&mut file, &insert("a", InsertPlacement::After, "x\n\n\ny"))?;

        assert_eq!(file.text, "a\nx\n\n\ny\nb\n");
        Ok(())
    }

    #[test]
    fn content_that_becomes_empty_after_trimming_fails() {
        let mut file = text_file("a\n");

        let error = apply_insert(&mut file, &insert("a", InsertPlacement::After, "\n\n"))
            .expect_err("empty effective content should fail");

        assert!(error.to_string().contains("content must not be empty"));
    }
}
