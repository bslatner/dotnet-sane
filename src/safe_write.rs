use crate::Result;
use crate::file_style::{FileStyle, LineEnding};
use crate::text_file::TextFile;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn write_text_file_preserving_style(path: &Path, text_file: &TextFile) -> Result<()> {
    if text_file.style.line_ending == LineEnding::Mixed {
        return Err("unsupported mixed line endings for safe write".into());
    }

    let encoded = text_file.encode_preserving_style()?;
    let encoded_style = FileStyle::detect(&encoded);
    if encoded_style != text_file.style {
        return Err(format!(
            "encoded text style does not match requested style: expected {:?}, got {:?}",
            text_file.style, encoded_style
        )
        .into());
    }

    let temp_path = temp_sibling_path(path)?;

    let write_result = write_temp_then_replace(path, &temp_path, &encoded);
    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_result?;

    let written_bytes =
        fs::read(path).map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let written_style = FileStyle::detect(&written_bytes);
    if written_style != text_file.style {
        return Err(format!(
            "post-write style verification failed for {}: expected {:?}, got {:?}",
            path.display(),
            text_file.style,
            written_style
        )
        .into());
    }

    Ok(())
}

fn write_temp_then_replace(path: &Path, temp_path: &Path, encoded: &[u8]) -> Result<()> {
    let mut temp_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp_path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!("temporary file already exists: {}", temp_path.display())
            } else {
                format!(
                    "failed to create temporary file {}: {error}",
                    temp_path.display()
                )
            }
        })?;

    temp_file.write_all(encoded).map_err(|error| {
        format!(
            "failed to write temporary file {}: {error}",
            temp_path.display()
        )
    })?;
    temp_file.flush().map_err(|error| {
        format!(
            "failed to flush temporary file {}: {error}",
            temp_path.display()
        )
    })?;
    temp_file.sync_all().map_err(|error| {
        format!(
            "failed to sync temporary file {}: {error}",
            temp_path.display()
        )
    })?;
    drop(temp_file);

    fs::rename(temp_path, path).map_err(|error| {
        format!(
            "failed to replace {} with {}: {error}",
            path.display(),
            temp_path.display()
        )
    })?;

    Ok(())
}

fn temp_sibling_path(path: &Path) -> Result<PathBuf> {
    let file_name = path
        .file_name()
        .ok_or_else(|| format!("path has no file name: {}", path.display()))?
        .to_string_lossy();
    let temp_name = format!("{file_name}.dotnet-sane.{}.tmp", std::process::id());

    Ok(path.with_file_name(temp_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_style::LineEnding;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_test_dir(test_name: &str) -> Result<PathBuf> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after Unix epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "dotnet-sane-{test_name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir(&dir)
            .map_err(|error| format!("failed to create test dir {}: {error}", dir.display()))?;
        Ok(dir)
    }

    #[test]
    fn write_preserves_utf8_bom() -> Result<()> {
        let dir = unique_test_dir("bom")?;
        let path = dir.join("example.txt");
        let original = [0xEF, 0xBB, 0xBF, b'a', b'\n'];
        fs::write(&path, original)?;

        let mut text_file = TextFile::read_from_path(&path)?;
        text_file.text = "b\n".to_owned();
        write_text_file_preserving_style(&path, &text_file)?;

        assert_eq!(fs::read(&path)?, [0xEF, 0xBB, 0xBF, b'b', b'\n']);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn write_preserves_crlf() -> Result<()> {
        let dir = unique_test_dir("crlf")?;
        let path = dir.join("example.txt");
        fs::write(&path, b"a\r\n")?;

        let mut text_file = TextFile::read_from_path(&path)?;
        text_file.text = "b\r\n".to_owned();
        write_text_file_preserving_style(&path, &text_file)?;

        let written = TextFile::read_from_path(&path)?;
        assert_eq!(written.style.line_ending, LineEnding::Crlf);
        assert_eq!(fs::read(&path)?, b"b\r\n");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn write_preserves_no_final_newline() -> Result<()> {
        let dir = unique_test_dir("no-final-newline")?;
        let path = dir.join("example.txt");
        fs::write(&path, b"a")?;

        let mut text_file = TextFile::read_from_path(&path)?;
        text_file.text = "b".to_owned();
        write_text_file_preserving_style(&path, &text_file)?;

        let written = TextFile::read_from_path(&path)?;
        assert!(!written.style.has_final_newline);
        assert_eq!(fs::read(&path)?, b"b");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn write_fails_when_temp_path_exists() -> Result<()> {
        let dir = unique_test_dir("temp-exists")?;
        let path = dir.join("example.txt");
        fs::write(&path, b"a")?;
        let temp_path = temp_sibling_path(&path)?;
        fs::write(&temp_path, b"occupied")?;

        let text_file = TextFile::read_from_path(&path)?;
        let error = write_text_file_preserving_style(&path, &text_file)
            .expect_err("existing temp file should fail");

        assert!(error.to_string().contains("temporary file already exists"));
        assert_eq!(fs::read(&path)?, b"a");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn write_rejects_style_mismatch_before_replacing_target() -> Result<()> {
        let dir = unique_test_dir("style-mismatch")?;
        let path = dir.join("example.txt");
        fs::write(&path, b"a\r\n")?;

        let mut text_file = TextFile::read_from_path(&path)?;
        text_file.text = "b\n".to_owned();
        let error = write_text_file_preserving_style(&path, &text_file)
            .expect_err("style mismatch should fail before writing");

        assert!(
            error
                .to_string()
                .contains("encoded text style does not match requested style")
        );
        assert_eq!(fs::read(&path)?, b"a\r\n");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
