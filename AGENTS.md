# AGENTS.md

## Project

`dotnet-sane` is a Rust command-line tool intended to make coding-agent workflows safer and more predictable on Windows.

The long-term goal is to provide a deterministic mutation layer for source files, especially for agent-generated patches. The tool should preserve existing file invariants such as:

- line endings
- byte order marks
- text encoding
- trailing newline behavior
- Windows path behavior

This project should favor boring correctness over cleverness.

## Current status

This is an early-stage Rust console application.

Do not over-architect it yet.

The initial command surface is expected to include workflows such as:

- `patch`
- `verify`
- `inspect`
- `version`

Each workflow should have an obvious entry point function.

## Development principles

### Prefer clarity

Use simple, explicit code.

Avoid clever abstractions unless there is a concrete need.

A reader opening `main.rs` should be able to quickly see:

- how command-line arguments are parsed
- where each command branches
- which function owns each workflow

### Preserve file invariants

When editing files, always preserve the existing file style unless the user explicitly asks otherwise.

Important invariants include:

- CRLF vs LF line endings
- UTF-8 BOM presence or absence
- UTF-16 BOMs
- final newline presence or absence
- exact byte-level behavior where practical

Never casually rewrite a whole file with default encoding behavior.

Do not assume UTF-8 without checking.

Do not add a BOM to a file that did not already have one.

Do not remove a BOM from a file that already had one.

Do not normalize line endings unless explicitly requested.

### Treat files as bytes first

For source patching logic, prefer this model:

```text
raw bytes -> detect style -> decode text -> apply edit -> re-encode with original style -> verify
```

Avoid APIs that silently choose encoding or newline behavior.

Windows compatibility matters

This project is specifically motivated by Windows developer pain.

Be careful with:

CRLF line endings
BOM handling
case-insensitive paths
long paths
file locks
atomic writes
dotnet sandbox behavior
PowerShell quoting weirdness

Do not assume POSIX semantics.

### Keep dependencies minimal

Do not add dependencies casually.

Current expected dependency:

- `clap`

Before adding another crate, justify why the standard library is insufficient.

### No async unless necessary

Do not introduce async runtime dependencies.

This is a CLI filesystem tool. Keep it synchronous unless there is a strong reason not to.

## Rust style

Run before finishing work:

```bash
cargo fmt
cargo check
cargo test
```

Prefer:

```rust
Result<(), Box<dyn std::error::Error>>
```

for early workflow functions unless a more precise error type becomes clearly useful.

Use `PathBuf` for command-line file path arguments.

## Command workflow style

Command branching should remain direct and readable.

Preferred shape:

```rust
match cli.command {
    Commands::Patch(args) => run_patch_workflow(args),
    Commands::Verify(args) => run_verify_workflow(args),
    Commands::Inspect(args) => run_inspect_workflow(args),
    Commands::Version => run_version_workflow(),
}
```

Each workflow function should be clearly named:

```rust
run_patch_workflow(...)
run_verify_workflow(...)
run_inspect_workflow(...)
run_version_workflow(...)
```

Avoid hiding command dispatch behind traits, registries, macros, or dynamic lookup.

## Testing expectations

Add small tests as behavior appears.

Useful early tests:

- command-line parsing accepts valid commands
- command-line parsing rejects invalid commands
- file inspection detects BOM status correctly
- file inspection detects newline style correctly
- rewrite operations preserve BOM status
- rewrite operations preserve newline style
- patch operations do not introduce mixed line endings

Prefer targeted tests over broad integration tests at this stage.

## Things not to do yet

Do not implement a large module tree prematurely.

Do not build a plugin system.

Do not introduce async.

Do not normalize every file to LF.

Do not normalize every file to UTF-8 without BOM.

Do not silently fix encoding or newline problems unless the command explicitly says to do that.

Do not use PowerShell scripts as core patching logic.

PowerShell may be useful for local diagnostics, but the actual patching behavior belongs in Rust.

## Design intent

The important idea is that this tool is a safe write barrier between an unreliable code-generating agent and the filesystem.

Agents may produce approximate or messy edits.

dotnet-sane should apply those edits deterministically, preserve file invariants, and fail loudly when it cannot do so safely.