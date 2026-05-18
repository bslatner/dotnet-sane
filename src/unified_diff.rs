use crate::Result;
use crate::file_style::LineEnding;
use crate::text_file::TextFile;

const NO_NEWLINE_MARKER: &str = "\\ No newline at end of file";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedDiff {
    pub old_file: Option<String>,
    pub new_file: Option<String>,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    Context(String),
    Remove(String),
    Add(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyDiffOutcome {
    pub hunks_applied: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    LeadingMetadata,
    HaveOldFileHeader,
    HaveFileHeaderPair,
    InHunk,
    AfterHunks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedHunkHeader {
    old_start: usize,
    old_count: usize,
    new_start: usize,
    new_count: usize,
}

pub fn parse_unified_diff(raw_diff: &str) -> Result<UnifiedDiff> {
    let normalized = normalize_diff_text(raw_diff);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut state = ParseState::LeadingMetadata;
    let mut old_file = None;
    let mut new_file = None;
    let mut hunks = Vec::new();
    let mut current_hunk: Option<DiffHunk> = None;
    let mut seen_file_header_pair_count = 0usize;
    let mut last_hunk_body_line = false;

    for line in lines {
        match state {
            ParseState::LeadingMetadata => {
                if line.is_empty() || is_supported_git_metadata(line) {
                    continue;
                }
                if let Some(path) = line.strip_prefix("--- ") {
                    old_file = Some(path.to_owned());
                    state = ParseState::HaveOldFileHeader;
                    continue;
                }
                if line.starts_with("@@ ") {
                    let header = parse_hunk_header(line)?;
                    current_hunk = Some(new_hunk(header));
                    state = ParseState::InHunk;
                    last_hunk_body_line = false;
                    continue;
                }
                return Err(
                    format!("unsupported unified diff line before file header: {line}").into(),
                );
            }
            ParseState::HaveOldFileHeader => {
                if let Some(path) = line.strip_prefix("+++ ") {
                    new_file = Some(path.to_owned());
                    seen_file_header_pair_count += 1;
                    state = ParseState::HaveFileHeaderPair;
                    continue;
                }
                return Err("expected +++ file header after --- file header".into());
            }
            ParseState::HaveFileHeaderPair => {
                if line.starts_with("@@ ") {
                    let header = parse_hunk_header(line)?;
                    current_hunk = Some(new_hunk(header));
                    state = ParseState::InHunk;
                    last_hunk_body_line = false;
                    continue;
                }
                if line.starts_with("--- ") || line.starts_with("diff --git ") {
                    return Err("unsupported multi-file unified diff".into());
                }
                if is_supported_git_metadata(line) {
                    continue;
                }
                return Err(format!("expected hunk header, got: {line}").into());
            }
            ParseState::InHunk => {
                if line.starts_with("@@ ") {
                    finalize_hunk(current_hunk.take(), &mut hunks)?;
                    let header = parse_hunk_header(line)?;
                    current_hunk = Some(new_hunk(header));
                    last_hunk_body_line = false;
                    continue;
                }
                if line.starts_with("--- ") || line.starts_with("diff --git ") {
                    return Err("unsupported multi-file unified diff".into());
                }
                if line == NO_NEWLINE_MARKER {
                    if !last_hunk_body_line {
                        return Err("no-newline marker must follow a hunk body line".into());
                    }
                    last_hunk_body_line = false;
                    continue;
                }
                if line.is_empty() {
                    finalize_hunk(current_hunk.take(), &mut hunks)?;
                    state = ParseState::AfterHunks;
                    continue;
                }

                let hunk = current_hunk
                    .as_mut()
                    .expect("in hunk state should have current hunk");
                let (prefix, text) = line.split_at(1);
                match prefix {
                    " " => hunk.lines.push(DiffLine::Context(text.to_owned())),
                    "-" => hunk.lines.push(DiffLine::Remove(text.to_owned())),
                    "+" => hunk.lines.push(DiffLine::Add(text.to_owned())),
                    _ => return Err(format!("unsupported hunk body line: {line}").into()),
                }
                last_hunk_body_line = true;
            }
            ParseState::AfterHunks => {
                if line.is_empty() {
                    continue;
                }
                return Err(format!("unexpected content after hunks: {line}").into());
            }
        }

        if seen_file_header_pair_count > 1 {
            return Err("unsupported multi-file unified diff".into());
        }
    }

    if let Some(hunk) = current_hunk.take() {
        validate_hunk_counts(&hunk)?;
        hunks.push(hunk);
    }

    Ok(UnifiedDiff {
        old_file,
        new_file,
        hunks,
    })
}

pub fn apply_unified_diff(
    text_file: &mut TextFile,
    diff: &UnifiedDiff,
) -> Result<ApplyDiffOutcome> {
    if diff.hunks.is_empty() {
        return Err("unified diff contains no hunks".into());
    }

    let target_eol = text_file.style.line_ending;
    line_ending_text(target_eol)?;

    let target_lines = split_logical_lines(&text_file.text);
    let mut source_index = 0usize;
    let mut output_lines = Vec::new();

    for hunk in &diff.hunks {
        let hunk_start_index = insertion_index(hunk.old_start, hunk.old_count, target_lines.len())?;
        if hunk_start_index < source_index {
            return Err("overlapping or out-of-order hunk".into());
        }
        if hunk_start_index > target_lines.len() {
            return Err("hunk starts beyond end of target".into());
        }

        output_lines.extend_from_slice(&target_lines[source_index..hunk_start_index]);
        let mut check_index = hunk_start_index;

        for line in &hunk.lines {
            match line {
                DiffLine::Context(expected) => {
                    require_target_line(&target_lines, check_index, expected, "context")?;
                    output_lines.push(expected.clone());
                    check_index += 1;
                }
                DiffLine::Remove(expected) => {
                    require_target_line(&target_lines, check_index, expected, "removal")?;
                    check_index += 1;
                }
                DiffLine::Add(text) => output_lines.push(text.clone()),
            }
        }

        source_index = check_index;
    }

    output_lines.extend_from_slice(&target_lines[source_index..]);
    if output_lines.is_empty() && text_file.style.has_final_newline {
        return Err(
            "unified diff would produce an empty file but original final newline must be preserved"
                .into(),
        );
    }
    let output = join_logical_lines(&output_lines, target_eol, text_file.style.has_final_newline)?;
    text_file.text = output;

    Ok(ApplyDiffOutcome {
        hunks_applied: diff.hunks.len(),
    })
}

fn normalize_diff_text(raw: &str) -> String {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut normalized = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                normalized.push('\n');
                index += 2;
            }
            b'\r' => {
                normalized.push('\n');
                index += 1;
            }
            _ => {
                let next = raw[index..]
                    .find('\r')
                    .map(|offset| index + offset)
                    .unwrap_or(raw.len());
                normalized.push_str(&raw[index..next]);
                index = next;
            }
        }
    }

    normalized
}

fn split_logical_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }

    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;

    while index < bytes.len() {
        match bytes[index] {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                lines.push(text[start..index].to_owned());
                index += 2;
                start = index;
            }
            b'\r' | b'\n' => {
                lines.push(text[start..index].to_owned());
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }

    if start < text.len() {
        lines.push(text[start..].to_owned());
    }

    lines
}

fn join_logical_lines(
    lines: &[String],
    line_ending: LineEnding,
    has_final_newline: bool,
) -> Result<String> {
    let eol = line_ending_text(line_ending)?;

    if lines.is_empty() {
        return Ok(if has_final_newline {
            eol.to_owned()
        } else {
            String::new()
        });
    }

    let mut text = lines.join(eol);
    if has_final_newline {
        text.push_str(eol);
    }
    Ok(text)
}

fn line_ending_text(line_ending: LineEnding) -> Result<&'static str> {
    match line_ending {
        LineEnding::Lf => Ok("\n"),
        LineEnding::Crlf => Ok("\r\n"),
        LineEnding::Cr => Ok("\r"),
        LineEnding::Mixed => Err("unsupported mixed line endings for unified diff".into()),
        LineEnding::None => Err("unsupported line ending style for unified diff: None".into()),
    }
}

fn parse_hunk_header(line: &str) -> Result<ParsedHunkHeader> {
    let body = line.strip_prefix("@@ ").ok_or("malformed hunk header")?;
    let header_end = body.find(" @@").ok_or("malformed hunk header")?;
    let range_text = &body[..header_end];
    let mut parts = range_text.split(' ');
    let old_range = parts.next().ok_or("malformed hunk header")?;
    let new_range = parts.next().ok_or("malformed hunk header")?;
    if parts.next().is_some() {
        return Err("malformed hunk header".into());
    }

    let (old_start, old_count) = parse_range(old_range, '-')?;
    let (new_start, new_count) = parse_range(new_range, '+')?;
    Ok(ParsedHunkHeader {
        old_start,
        old_count,
        new_start,
        new_count,
    })
}

fn insertion_index(old_start: usize, old_count: usize, target_len: usize) -> Result<usize> {
    let index = if old_count == 0 {
        old_start
    } else {
        old_start
            .checked_sub(1)
            .ok_or("old_start must be at least 1 for non-empty hunks")?
    };

    if index > target_len {
        return Err("hunk starts beyond end of target".into());
    }
    Ok(index)
}

fn parse_range(raw: &str, prefix: char) -> Result<(usize, usize)> {
    let raw = raw.strip_prefix(prefix).ok_or("malformed hunk header")?;
    let (start, count) = match raw.split_once(',') {
        Some((start, count)) => (start, count),
        None => (raw, "1"),
    };
    if start.is_empty() || count.is_empty() {
        return Err("malformed hunk header".into());
    }

    Ok((start.parse()?, count.parse()?))
}

fn new_hunk(header: ParsedHunkHeader) -> DiffHunk {
    DiffHunk {
        old_start: header.old_start,
        old_count: header.old_count,
        new_start: header.new_start,
        new_count: header.new_count,
        lines: Vec::new(),
    }
}

fn finalize_hunk(current_hunk: Option<DiffHunk>, hunks: &mut Vec<DiffHunk>) -> Result<()> {
    let hunk = current_hunk.ok_or("internal parser error: missing current hunk")?;
    validate_hunk_counts(&hunk)?;
    hunks.push(hunk);
    Ok(())
}

fn validate_hunk_counts(hunk: &DiffHunk) -> Result<()> {
    let old_count = hunk
        .lines
        .iter()
        .filter(|line| matches!(line, DiffLine::Context(_) | DiffLine::Remove(_)))
        .count();
    let new_count = hunk
        .lines
        .iter()
        .filter(|line| matches!(line, DiffLine::Context(_) | DiffLine::Add(_)))
        .count();

    if old_count != hunk.old_count {
        return Err(format!(
            "old hunk line count mismatch: expected {}, got {}",
            hunk.old_count, old_count
        )
        .into());
    }
    if new_count != hunk.new_count {
        return Err(format!(
            "new hunk line count mismatch: expected {}, got {}",
            hunk.new_count, new_count
        )
        .into());
    }
    Ok(())
}

fn is_supported_git_metadata(line: &str) -> bool {
    line.starts_with("diff --git ")
        || line.starts_with("index ")
        || line.starts_with("old mode ")
        || line.starts_with("new mode ")
        || line.starts_with("deleted file mode ")
        || line.starts_with("new file mode ")
}

fn require_target_line(
    target_lines: &[String],
    index: usize,
    expected: &str,
    line_kind: &str,
) -> Result<()> {
    match target_lines.get(index) {
        Some(actual) if actual == expected => Ok(()),
        Some(actual) => Err(format!(
            "{line_kind} mismatch at target line {}: expected {:?}, got {:?}",
            index + 1,
            expected,
            actual
        )
        .into()),
        None => Err(format!("{line_kind} line beyond end of target").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_style::LineEnding;

    fn text_file(bytes: &[u8]) -> TextFile {
        TextFile::from_bytes(bytes).expect("valid text file")
    }

    fn parse(raw: &str) -> UnifiedDiff {
        parse_unified_diff(raw).expect("diff should parse")
    }

    #[test]
    fn parses_file_header_pair_and_one_hunk() {
        let diff = parse("--- a/Foo.cs\n+++ b/Foo.cs\n@@ -1,1 +1,1 @@\n-old\n+new\n");

        assert_eq!(diff.old_file, Some("a/Foo.cs".to_owned()));
        assert_eq!(diff.new_file, Some("b/Foo.cs".to_owned()));
        assert_eq!(diff.hunks.len(), 1);
    }

    #[test]
    fn parses_headerless_one_hunk_diff() {
        let diff = parse("@@ -1,1 +1,1 @@\n-old\n+new\n");

        assert_eq!(diff.old_file, None);
        assert_eq!(diff.new_file, None);
        assert_eq!(diff.hunks.len(), 1);
    }

    #[test]
    fn parses_omitted_hunk_counts_as_one() {
        let diff = parse("@@ -2 +3 @@\n old\n");

        assert_eq!(diff.hunks[0].old_start, 2);
        assert_eq!(diff.hunks[0].old_count, 1);
        assert_eq!(diff.hunks[0].new_start, 3);
        assert_eq!(diff.hunks[0].new_count, 1);
    }

    #[test]
    fn parses_empty_context_remove_add_lines() {
        let diff = parse("@@ -1,2 +1,2 @@\n \n-\n+\n");

        assert_eq!(
            diff.hunks[0].lines,
            vec![
                DiffLine::Context(String::new()),
                DiffLine::Remove(String::new()),
                DiffLine::Add(String::new()),
            ]
        );
    }

    #[test]
    fn normalizes_crlf_diff_input() {
        let diff = parse("@@ -1,1 +1,1 @@\r\n-old\r\n+new\r\n");

        assert_eq!(diff.hunks.len(), 1);
    }

    #[test]
    fn normalizes_cr_diff_input() {
        let diff = parse("@@ -1,1 +1,1 @@\r-old\r+new\r");

        assert_eq!(diff.hunks.len(), 1);
    }

    #[test]
    fn accepts_no_newline_marker_after_context_remove_add_lines() {
        parse("@@ -1,1 +1,1 @@\n old\n\\ No newline at end of file\n");
        parse("@@ -1,1 +0,0 @@\n-old\n\\ No newline at end of file\n");
        parse("@@ -0,0 +1,1 @@\n+new\n\\ No newline at end of file\n");
    }

    #[test]
    fn rejects_no_newline_marker_without_preceding_hunk_body_line() {
        let error = parse_unified_diff("@@ -1,1 +1,1 @@\n\\ No newline at end of file\n")
            .expect_err("marker before body should fail");

        assert!(error.to_string().contains("no-newline marker"));
    }

    #[test]
    fn rejects_repeated_no_newline_markers() {
        let error = parse_unified_diff(
            "@@ -1,1 +1,1 @@\n old\n\\ No newline at end of file\n\\ No newline at end of file\n",
        )
        .expect_err("repeated marker should fail");

        assert!(error.to_string().contains("no-newline marker"));
    }

    #[test]
    fn rejects_malformed_hunk_header() {
        let error = parse_unified_diff("@@ nope @@\n").expect_err("bad header should fail");

        assert!(error.to_string().contains("malformed hunk header"));
    }

    #[test]
    fn rejects_old_count_mismatch() {
        let error = parse_unified_diff("@@ -1,2 +1,1 @@\n old\n")
            .expect_err("old count mismatch should fail");

        assert!(error.to_string().contains("old hunk line count mismatch"));
    }

    #[test]
    fn rejects_new_count_mismatch() {
        let error = parse_unified_diff("@@ -1,1 +1,2 @@\n old\n")
            .expect_err("new count mismatch should fail");

        assert!(error.to_string().contains("new hunk line count mismatch"));
    }

    #[test]
    fn rejects_second_file_header_pair() {
        let error = parse_unified_diff(
            "--- a\n+++ b\n@@ -1,1 +1,1 @@\n-a\n+b\n--- c\n+++ d\n@@ -1,1 +1,1 @@\n-c\n+d\n",
        )
        .expect_err("multi-file diff should fail");

        assert!(
            error
                .to_string()
                .contains("unsupported multi-file unified diff")
        );
    }

    #[test]
    fn rejects_diff_git_after_hunks_begin() {
        let error = parse_unified_diff("@@ -1,1 +1,1 @@\n-a\n+b\ndiff --git a/c b/c\n")
            .expect_err("diff metadata after hunk should fail");

        assert!(
            error
                .to_string()
                .contains("unsupported multi-file unified diff")
        );
    }

    #[test]
    fn rejects_unsupported_metadata_in_hunk_body() {
        let error = parse_unified_diff("@@ -1,1 +1,1 @@\nindex abc..def\n")
            .expect_err("metadata in hunk should fail");

        assert!(error.to_string().contains("unsupported hunk body line"));
    }

    #[test]
    fn allows_trailing_empty_parser_lines_only_after_hunks() {
        parse("@@ -1,1 +1,1 @@\n-a\n+b\n\n");

        let error = parse_unified_diff("@@ -1,1 +1,1 @@\n-a\n+b\n\nextra\n")
            .expect_err("non-empty trailing content should fail");
        assert!(error.to_string().contains("unexpected content after hunks"));
    }

    #[test]
    fn applies_simple_replacement() -> Result<()> {
        let mut file = text_file(b"old\n");
        let diff = parse("@@ -1,1 +1,1 @@\n-old\n+new\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "new\n");
        Ok(())
    }

    #[test]
    fn applies_insertion_at_beginning() -> Result<()> {
        let mut file = text_file(b"a\n");
        let diff = parse("@@ -0,0 +1,1 @@\n+x\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "x\na\n");
        Ok(())
    }

    #[test]
    fn applies_insertion_in_middle() -> Result<()> {
        let mut file = text_file(b"a\nb\n");
        let diff = parse("@@ -1,0 +2,1 @@\n+x\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "a\nx\nb\n");
        Ok(())
    }

    #[test]
    fn applies_insertion_at_end() -> Result<()> {
        let mut file = text_file(b"a\nb\n");
        let diff = parse("@@ -2,0 +3,1 @@\n+x\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "a\nb\nx\n");
        Ok(())
    }

    #[test]
    fn applies_insertion_into_empty_file() -> Result<()> {
        let mut file = text_file(b"\n");
        file.text = String::new();
        file.style.line_ending = LineEnding::Lf;
        file.style.has_final_newline = false;
        let diff = parse("@@ -0,0 +1,1 @@\n+x\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "x");
        Ok(())
    }

    #[test]
    fn applies_deletion_only_hunk() -> Result<()> {
        let mut file = text_file(b"a\nb\n");
        let diff = parse("@@ -1,1 +0,0 @@\n-a\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "b\n");
        Ok(())
    }

    #[test]
    fn rejects_delete_to_empty_when_final_newline_cannot_be_preserved() {
        let mut file = text_file(b"a\n");
        let original = file.text.clone();
        let diff = parse("@@ -1,1 +0,0 @@\n-a\n");

        let error = apply_unified_diff(&mut file, &diff)
            .expect_err("delete-to-empty with final newline should fail");

        assert!(error.to_string().contains("would produce an empty file"));
        assert_eq!(file.text, original);
    }

    #[test]
    fn applies_multiple_hunks_in_order() -> Result<()> {
        let mut file = text_file(b"a\nb\nc\nd\n");
        let diff = parse("@@ -1,1 +1,1 @@\n-a\n+A\n@@ -4,1 +4,1 @@\n-d\n+D\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "A\nb\nc\nD\n");
        Ok(())
    }

    #[test]
    fn rejects_context_mismatch_and_leaves_text_unchanged() {
        let mut file = text_file(b"a\n");
        let original = file.text.clone();
        let diff = parse("@@ -1,1 +1,1 @@\n b\n");

        let error = apply_unified_diff(&mut file, &diff).expect_err("context mismatch should fail");

        assert!(error.to_string().contains("context mismatch"));
        assert_eq!(file.text, original);
    }

    #[test]
    fn rejects_removal_mismatch_and_leaves_text_unchanged() {
        let mut file = text_file(b"a\n");
        let original = file.text.clone();
        let diff = parse("@@ -1,1 +0,0 @@\n-b\n");

        let error = apply_unified_diff(&mut file, &diff).expect_err("removal mismatch should fail");

        assert!(error.to_string().contains("removal mismatch"));
        assert_eq!(file.text, original);
    }

    #[test]
    fn rejects_hunk_beyond_eof() {
        let mut file = text_file(b"a\n");
        let diff = parse("@@ -3,0 +4,1 @@\n+x\n");

        let error = apply_unified_diff(&mut file, &diff).expect_err("hunk beyond EOF should fail");

        assert!(
            error
                .to_string()
                .contains("hunk starts beyond end of target")
        );
    }

    #[test]
    fn rejects_overlapping_out_of_order_hunks() {
        let mut file = text_file(b"a\nb\n");
        let diff = parse("@@ -2,1 +2,1 @@\n-b\n+B\n@@ -1,1 +1,1 @@\n-a\n+A\n");

        let error = apply_unified_diff(&mut file, &diff).expect_err("hunks should fail");

        assert!(error.to_string().contains("overlapping or out-of-order"));
    }

    #[test]
    fn applies_lf_diff_to_crlf_target_and_keeps_crlf() -> Result<()> {
        let mut file = text_file(b"a\r\n");
        let diff = parse("@@ -1,1 +1,1 @@\n-a\n+b\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "b\r\n");
        Ok(())
    }

    #[test]
    fn applies_crlf_diff_to_lf_target_and_keeps_lf() -> Result<()> {
        let mut file = text_file(b"a\n");
        let diff = parse("@@ -1,1 +1,1 @@\r\n-a\r\n+b\r\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "b\n");
        Ok(())
    }

    #[test]
    fn applies_lf_diff_to_cr_target_and_keeps_cr() -> Result<()> {
        let mut file = text_file(b"a\rb\r");
        let diff = parse("@@ -2,1 +2,1 @@\n-b\n+c\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "a\rc\r");
        Ok(())
    }

    #[test]
    fn preserves_target_final_newline_when_marker_says_no_newline() -> Result<()> {
        let mut file = text_file(b"a\n");
        let diff = parse("@@ -1,1 +1,1 @@\n-a\n+b\n\\ No newline at end of file\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "b\n");
        Ok(())
    }

    #[test]
    fn preserves_no_final_newline_target_when_marker_is_absent() -> Result<()> {
        let mut file = text_file(b"a\nb");
        let diff = parse("@@ -2,1 +2,1 @@\n-b\n+c\n");

        apply_unified_diff(&mut file, &diff)?;

        assert_eq!(file.text, "a\nc");
        Ok(())
    }

    #[test]
    fn rejects_mixed_line_ending_target() {
        let mut file = text_file(b"a\r\nb\n");
        let diff = parse("@@ -1,1 +1,1 @@\n-a\n+x\n");

        let error = apply_unified_diff(&mut file, &diff).expect_err("mixed target should fail");

        assert!(error.to_string().contains("unsupported mixed line endings"));
    }

    #[test]
    fn rejects_no_line_ending_target() {
        let mut file = text_file(b"abc");
        let diff = parse("@@ -1,1 +1,1 @@\n-abc\n+x\n");

        let error = apply_unified_diff(&mut file, &diff).expect_err("none target should fail");

        assert!(
            error
                .to_string()
                .contains("unsupported line ending style for unified diff: None")
        );
    }

    #[test]
    fn round_trips_split_and_join_logical_lines() -> Result<()> {
        assert_eq!(split_logical_lines(""), Vec::<String>::new());
        assert_eq!(join_logical_lines(&[], LineEnding::Lf, false)?, "");
        assert_eq!(join_logical_lines(&[], LineEnding::Lf, true)?, "\n");
        assert_eq!(split_logical_lines("a"), vec!["a"]);
        assert_eq!(
            join_logical_lines(&["a".to_owned()], LineEnding::Lf, false)?,
            "a"
        );
        assert_eq!(
            join_logical_lines(&["a".to_owned()], LineEnding::Lf, true)?,
            "a\n"
        );
        assert_eq!(split_logical_lines("a\n"), vec!["a"]);
        assert_eq!(split_logical_lines("\n"), vec![""]);
        assert_eq!(split_logical_lines("\n\n"), vec!["", ""]);
        assert_eq!(
            join_logical_lines(&["a".to_owned(), "b".to_owned()], LineEnding::Crlf, true)?,
            "a\r\nb\r\n"
        );
        assert_eq!(
            join_logical_lines(&["a".to_owned(), "b".to_owned()], LineEnding::Cr, false)?,
            "a\rb"
        );
        assert_eq!(
            join_logical_lines(&["".to_owned()], LineEnding::Lf, true)?,
            "\n"
        );
        assert_eq!(
            join_logical_lines(&["".to_owned()], LineEnding::Lf, false)?,
            ""
        );
        Ok(())
    }
}
