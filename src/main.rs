use clap::{ArgGroup, Parser};
use dotnet_sane::file_style::{ByteOrderMark, FileStyle, detect_bom};
use dotnet_sane::safe_write::write_text_file_preserving_style;
use dotnet_sane::targeted_edit::{InsertEdit, InsertOutcome, InsertPlacement, apply_insert};
use dotnet_sane::text_file::TextFile;
use dotnet_sane::unified_diff::{ApplyDiffOutcome, apply_unified_diff, parse_unified_diff};
use std::fs;
use std::num::NonZeroUsize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "dotnet-sane")]
#[command(about = "A future Windows-safe source patching tool.")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, clap::Subcommand)]
enum Commands {
    Patch(PatchArgs),
    Verify(FileArgs),
    Inspect(FileArgs),
    Version,
}

#[derive(Debug, clap::Args)]
struct PatchArgs {
    #[command(subcommand)]
    command: PatchCommands,
}

#[derive(Debug, clap::Subcommand)]
enum PatchCommands {
    Insert(InsertArgs),
    Diff(DiffArgs),
}

#[derive(Debug, clap::Args)]
struct InsertArgs {
    #[arg(long)]
    file: PathBuf,

    #[arg(long, conflicts_with = "before")]
    after: Option<String>,

    #[arg(long, conflicts_with = "after")]
    before: Option<String>,

    #[arg(long)]
    occurrence: Option<NonZeroUsize>,

    #[arg(long, conflicts_with = "content_file")]
    content: Option<String>,

    #[arg(long = "content-file", conflicts_with = "content")]
    content_file: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
#[command(group(
    ArgGroup::new("diff_source")
        .required(true)
        .args(["diff_file", "diff"])
))]
struct DiffArgs {
    #[arg(long)]
    file: PathBuf,

    #[arg(long = "diff-file", conflicts_with = "diff")]
    diff_file: Option<PathBuf>,

    #[arg(long, conflicts_with = "diff_file")]
    diff: Option<String>,
}

#[derive(Debug, clap::Args)]
struct FileArgs {
    #[arg(long)]
    file: PathBuf,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Patch(args) => run_patch_workflow(args)?,
        Commands::Verify(args) => run_verify_workflow(&args.file)?,
        Commands::Inspect(args) => run_inspect_workflow(&args.file)?,
        Commands::Version => run_version_workflow()?,
    }

    Ok(())
}

fn run_patch_workflow(args: PatchArgs) -> Result<(), Box<dyn std::error::Error>> {
    match args.command {
        PatchCommands::Insert(args) => {
            let outcome = run_patch_insert_workflow(args)?;
            println!(
                "inserted into {} {} occurrence {}",
                outcome.file.display(),
                outcome.placement_text,
                outcome.selected_occurrence
            );
            Ok(())
        }
        PatchCommands::Diff(args) => {
            let outcome = run_patch_diff_workflow(args)?;
            println!("applied unified diff to {}", outcome.file.display());
            Ok(())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PatchInsertWorkflowOutcome {
    file: PathBuf,
    placement_text: &'static str,
    selected_occurrence: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PatchDiffWorkflowOutcome {
    file: PathBuf,
    hunks_applied: usize,
}

fn run_patch_insert_workflow(
    args: InsertArgs,
) -> Result<PatchInsertWorkflowOutcome, Box<dyn std::error::Error>> {
    let (anchor, placement, placement_text) = match (args.after, args.before) {
        (Some(anchor), None) => (anchor, InsertPlacement::After, "after"),
        (None, Some(anchor)) => (anchor, InsertPlacement::Before, "before"),
        _ => return Err("exactly one of --after or --before is required".into()),
    };
    if anchor.is_empty() {
        return Err("anchor must not be empty".into());
    }

    let content = match (args.content, args.content_file) {
        (Some(content), None) => content,
        (None, Some(content_file)) => fs::read_to_string(&content_file)
            .map_err(|error| format!("failed to read {}: {error}", content_file.display()))?,
        _ => return Err("exactly one of --content or --content-file is required".into()),
    };
    if content.is_empty() {
        return Err("content must not be empty".into());
    }

    let mut text_file = TextFile::read_from_path(&args.file)?;
    let edit = InsertEdit {
        anchor,
        placement,
        occurrence: args.occurrence,
        content,
    };
    let InsertOutcome {
        selected_occurrence,
    } = apply_insert(&mut text_file, &edit)?;
    write_text_file_preserving_style(&args.file, &text_file)?;

    Ok(PatchInsertWorkflowOutcome {
        file: args.file,
        placement_text,
        selected_occurrence,
    })
}

fn run_patch_diff_workflow(
    args: DiffArgs,
) -> Result<PatchDiffWorkflowOutcome, Box<dyn std::error::Error>> {
    let diff_text = match (args.diff_file, args.diff) {
        (Some(diff_file), None) => read_diff_file(&diff_file)?,
        (None, Some(diff)) => diff,
        _ => return Err("exactly one of --diff-file or --diff is required".into()),
    };
    if diff_text.is_empty() {
        return Err("diff must not be empty".into());
    }

    let mut text_file = TextFile::read_from_path(&args.file)?;
    let diff = parse_unified_diff(&diff_text)?;
    let ApplyDiffOutcome { hunks_applied } = apply_unified_diff(&mut text_file, &diff)?;
    write_text_file_preserving_style(&args.file, &text_file)?;

    Ok(PatchDiffWorkflowOutcome {
        file: args.file,
        hunks_applied,
    })
}

fn read_diff_file(diff_file: &PathBuf) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = fs::read(diff_file)
        .map_err(|error| format!("failed to read {}: {error}", diff_file.display()))?;
    let text_bytes = match detect_bom(&bytes) {
        ByteOrderMark::None => bytes.as_slice(),
        ByteOrderMark::Utf8 => &bytes[3..],
        ByteOrderMark::Utf16Le | ByteOrderMark::Utf16Be => {
            return Err(format!("unsupported diff file encoding: {}", diff_file.display()).into());
        }
    };
    let text = std::str::from_utf8(text_bytes)
        .map_err(|error| {
            format!(
                "invalid UTF-8 diff text in {}: {error}",
                diff_file.display()
            )
        })?
        .to_owned();

    Ok(text)
}

fn run_verify_workflow(file: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    println!("run_verify_workflow called with file={}", file.display());

    Ok(())
}

fn run_inspect_workflow(file: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let bytes =
        fs::read(file).map_err(|error| format!("failed to read {}: {error}", file.display()))?;
    let style = FileStyle::detect(&bytes);

    println!("file={}", file.display());
    println!("bom={:?}", style.bom);
    println!("encoding={:?}", style.encoding);
    println!("line_ending={:?}", style.line_ending);
    println!("has_final_newline={}", style.has_final_newline);

    Ok(())
}

fn run_version_workflow() -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "run_version_workflow called for dotnet-sane {}",
        env!("CARGO_PKG_VERSION")
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_accepts_valid_inspect_command() {
        let cli = Cli::try_parse_from(["dotnet-sane", "inspect", "--file", "example.cs"])
            .expect("inspect command should parse");

        match cli.command {
            Commands::Inspect(args) => {
                assert_eq!(args.file, PathBuf::from("example.cs"));
            }
            other => panic!("expected inspect command, got {other:?}"),
        }
    }

    #[test]
    fn parser_accepts_patch_insert_after_with_content() {
        let cli = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "insert",
            "--file",
            "Foo.cs",
            "--after",
            "class Bar",
            "--content",
            "x",
        ])
        .expect("patch insert command should parse");

        match cli.command {
            Commands::Patch(PatchArgs {
                command: PatchCommands::Insert(args),
            }) => {
                assert_eq!(args.file, PathBuf::from("Foo.cs"));
                assert_eq!(args.after, Some("class Bar".to_owned()));
                assert_eq!(args.content, Some("x".to_owned()));
            }
            other => panic!("expected patch insert command, got {other:?}"),
        }
    }

    #[test]
    fn parser_accepts_patch_insert_before_with_content_file() {
        let cli = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "insert",
            "--file",
            "Foo.cs",
            "--before",
            "class Bar",
            "--content-file",
            "method.txt",
        ])
        .expect("patch insert command should parse");

        match cli.command {
            Commands::Patch(PatchArgs {
                command: PatchCommands::Insert(args),
            }) => {
                assert_eq!(args.file, PathBuf::from("Foo.cs"));
                assert_eq!(args.before, Some("class Bar".to_owned()));
                assert_eq!(args.content_file, Some(PathBuf::from("method.txt")));
            }
            other => panic!("expected patch insert command, got {other:?}"),
        }
    }

    #[test]
    fn parser_accepts_patch_insert_occurrence() {
        let cli = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "insert",
            "--file",
            "Foo.cs",
            "--after",
            "class Bar",
            "--occurrence",
            "2",
            "--content",
            "x",
        ])
        .expect("patch insert command should parse");

        match cli.command {
            Commands::Patch(PatchArgs {
                command: PatchCommands::Insert(args),
            }) => {
                assert_eq!(args.occurrence.map(NonZeroUsize::get), Some(2));
            }
            other => panic!("expected patch insert command, got {other:?}"),
        }
    }

    #[test]
    fn parser_rejects_zero_occurrence() {
        let error = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "insert",
            "--file",
            "Foo.cs",
            "--after",
            "class Bar",
            "--occurrence",
            "0",
            "--content",
            "x",
        ])
        .expect_err("zero occurrence should be rejected");

        assert_eq!(error.kind(), clap::error::ErrorKind::ValueValidation);
    }

    #[test]
    fn parser_rejects_after_and_before_together() {
        let error = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "insert",
            "--file",
            "Foo.cs",
            "--after",
            "class Bar",
            "--before",
            "class Baz",
            "--content",
            "x",
        ])
        .expect_err("conflicting anchors should be rejected");

        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn parser_rejects_content_and_content_file_together() {
        let error = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "insert",
            "--file",
            "Foo.cs",
            "--after",
            "class Bar",
            "--content",
            "x",
            "--content-file",
            "method.txt",
        ])
        .expect_err("conflicting content sources should be rejected");

        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn parser_accepts_patch_diff_with_diff_file() {
        let cli = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "diff",
            "--file",
            "Foo.cs",
            "--diff-file",
            "Foo.patch",
        ])
        .expect("patch diff command should parse");

        match cli.command {
            Commands::Patch(PatchArgs {
                command: PatchCommands::Diff(args),
            }) => {
                assert_eq!(args.file, PathBuf::from("Foo.cs"));
                assert_eq!(args.diff_file, Some(PathBuf::from("Foo.patch")));
                assert_eq!(args.diff, None);
            }
            other => panic!("expected patch diff command, got {other:?}"),
        }
    }

    #[test]
    fn parser_accepts_patch_diff_with_inline_diff() {
        let cli = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "diff",
            "--file",
            "Foo.cs",
            "--diff",
            "@@ -1,1 +1,1 @@\n-a\n+b\n",
        ])
        .expect("patch diff command should parse");

        match cli.command {
            Commands::Patch(PatchArgs {
                command: PatchCommands::Diff(args),
            }) => {
                assert_eq!(args.file, PathBuf::from("Foo.cs"));
                assert_eq!(args.diff, Some("@@ -1,1 +1,1 @@\n-a\n+b\n".to_owned()));
                assert_eq!(args.diff_file, None);
            }
            other => panic!("expected patch diff command, got {other:?}"),
        }
    }

    #[test]
    fn parser_rejects_patch_diff_sources_together() {
        let error = Cli::try_parse_from([
            "dotnet-sane",
            "patch",
            "diff",
            "--file",
            "Foo.cs",
            "--diff-file",
            "Foo.patch",
            "--diff",
            "x",
        ])
        .expect_err("conflicting diff sources should be rejected");

        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn parser_rejects_patch_diff_missing_source() {
        let error = Cli::try_parse_from(["dotnet-sane", "patch", "diff", "--file", "Foo.cs"])
            .expect_err("missing diff source should be rejected");

        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
    }

    #[test]
    fn patch_insert_workflow_preserves_crlf_utf8_bom_and_reports_occurrence()
    -> dotnet_sane::Result<()> {
        let dir = unique_test_dir("patch-insert")?;
        let file = dir.join("Foo.cs");
        let content_file = dir.join("method.txt");
        fs::write(
            &file,
            [
                0xEF, 0xBB, 0xBF, b'c', b'l', b'a', b's', b's', b' ', b'B', b'a', b'r', b'\r',
                b'\n', b'c', b'l', b'a', b's', b's', b' ', b'B', b'a', b'r', b'\r', b'\n',
            ],
        )?;
        fs::write(&content_file, b"    void Save() {}\n")?;

        let outcome = run_patch_insert_workflow(InsertArgs {
            file: file.clone(),
            after: Some("class Bar".to_owned()),
            before: None,
            occurrence: NonZeroUsize::new(2),
            content: None,
            content_file: Some(content_file),
        })?;

        let bytes = fs::read(&file)?;
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(
            bytes,
            [
                0xEF, 0xBB, 0xBF, b'c', b'l', b'a', b's', b's', b' ', b'B', b'a', b'r', b'\r',
                b'\n', b'c', b'l', b'a', b's', b's', b' ', b'B', b'a', b'r', b'\r', b'\n', b' ',
                b' ', b' ', b' ', b'v', b'o', b'i', b'd', b' ', b'S', b'a', b'v', b'e', b'(', b')',
                b' ', b'{', b'}', b'\r', b'\n',
            ]
        );
        assert_eq!(outcome.selected_occurrence, 2);
        assert_eq!(outcome.placement_text, "after");

        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn patch_diff_workflow_preserves_utf8_bom_and_crlf_while_applying_lf_diff()
    -> dotnet_sane::Result<()> {
        let dir = unique_test_dir("patch-diff-bom-crlf")?;
        let file = dir.join("Foo.cs");
        fs::write(
            &file,
            [
                0xEF, 0xBB, 0xBF, b'o', b'l', b'd', b'\r', b'\n', b'k', b'e', b'e', b'p', b'\r',
                b'\n',
            ],
        )?;

        let outcome = run_patch_diff_workflow(DiffArgs {
            file: file.clone(),
            diff_file: None,
            diff: Some("@@ -1,1 +1,1 @@\n-old\n+new\n".to_owned()),
        })?;

        assert_eq!(outcome.hunks_applied, 1);
        assert_eq!(
            fs::read(&file)?,
            [
                0xEF, 0xBB, 0xBF, b'n', b'e', b'w', b'\r', b'\n', b'k', b'e', b'e', b'p', b'\r',
                b'\n',
            ]
        );
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn failed_patch_diff_context_mismatch_leaves_file_bytes_unchanged() -> dotnet_sane::Result<()> {
        let dir = unique_test_dir("patch-diff-mismatch")?;
        let file = dir.join("Foo.cs");
        let original = b"actual\n".to_vec();
        fs::write(&file, &original)?;

        let error = run_patch_diff_workflow(DiffArgs {
            file: file.clone(),
            diff_file: None,
            diff: Some("@@ -1,1 +1,1 @@\n-expected\n+new\n".to_owned()),
        })
        .expect_err("context mismatch should fail");

        assert!(error.to_string().contains("removal mismatch"));
        assert_eq!(fs::read(&file)?, original);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn utf8_bom_diff_file_parses_and_applies() -> dotnet_sane::Result<()> {
        let dir = unique_test_dir("patch-diff-file-bom")?;
        let file = dir.join("Foo.cs");
        let diff_file = dir.join("Foo.patch");
        fs::write(&file, b"old\n")?;
        fs::write(
            &diff_file,
            [
                0xEF, 0xBB, 0xBF, b'@', b'@', b' ', b'-', b'1', b',', b'1', b' ', b'+', b'1', b',',
                b'1', b' ', b'@', b'@', b'\n', b'-', b'o', b'l', b'd', b'\n', b'+', b'n', b'e',
                b'w', b'\n',
            ],
        )?;

        run_patch_diff_workflow(DiffArgs {
            file: file.clone(),
            diff_file: Some(diff_file),
            diff: None,
        })?;

        assert_eq!(fs::read(&file)?, b"new\n");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn mixed_line_ending_target_fails_before_write_and_leaves_file_unchanged()
    -> dotnet_sane::Result<()> {
        let dir = unique_test_dir("patch-diff-mixed")?;
        let file = dir.join("Foo.cs");
        let original = b"a\r\nb\n".to_vec();
        fs::write(&file, &original)?;

        let error = run_patch_diff_workflow(DiffArgs {
            file: file.clone(),
            diff_file: None,
            diff: Some("@@ -1,1 +1,1 @@\n-a\n+x\n".to_owned()),
        })
        .expect_err("mixed line endings should fail");

        assert!(error.to_string().contains("unsupported mixed line endings"));
        assert_eq!(fs::read(&file)?, original);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    fn unique_test_dir(test_name: &str) -> dotnet_sane::Result<PathBuf> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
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
}
