use clap::Parser;
use dotnet_sane::file_style::FileStyle;
use std::fs;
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
    #[arg(long)]
    file: PathBuf,

    #[arg(long)]
    patch_file: PathBuf,
}

#[derive(Debug, clap::Args)]
struct FileArgs {
    #[arg(long)]
    file: PathBuf,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Patch(args) => run_patch_workflow(&args.file, &args.patch_file)?,
        Commands::Verify(args) => run_verify_workflow(&args.file)?,
        Commands::Inspect(args) => run_inspect_workflow(&args.file)?,
        Commands::Version => run_version_workflow()?,
    }

    Ok(())
}

fn run_patch_workflow(
    file: &PathBuf,
    patch_file: &PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "run_patch_workflow called with file={} patch_file={}",
        file.display(),
        patch_file.display()
    );

    Ok(())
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
}
