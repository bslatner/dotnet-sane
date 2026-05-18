# dotnet-sane

`dotnet-sane` is a minimal Rust console app that will grow into a Windows-safe source patching tool.

## Commands

- `patch insert --file <PATH> (--after <ANCHOR> | --before <ANCHOR>) (--content <TEXT> | --content-file <PATH>) [--occurrence <N>]`
- `patch diff --file <PATH> (--diff-file <PATH> | --diff <TEXT>)`
- `verify --file <PATH>`
- `inspect --file <PATH>`
- `version`

`patch insert` performs a conservative parser-free line insertion. It finds lines containing the exact case-sensitive anchor substring and inserts complete lines before or after the selected match.

`--content-file` is preferred for agents and multi-line inserts. `--content` is intended for small one-line edits and tests because shell quoting is fragile on Windows.

`patch diff` applies one unified diff to one existing target file. It preserves the target file's existing UTF-8 BOM state, supported line ending style, and final-newline state, and rejects unsupported or unsafe patch shapes.

`--diff-file` is preferred for unified diffs. `--diff` is intended for small inline diffs and tests.

`replace-symbol` is intentionally not implemented yet.

## Build

```powershell
cargo build
```

## Run

```powershell
cargo run -- patch insert --file Foo.cs --after "class Bar" --content-file method.txt
cargo run -- patch insert --file Foo.cs --before "public void Save" --occurrence 2 --content "    // inserted"
cargo run -- patch diff --file Foo.cs --diff-file Foo.patch
cargo run -- patch diff --file Foo.cs --diff "@@ -1,1 +1,1 @@`n-old`n+new"
cargo run -- verify --file example.cs
cargo run -- inspect --file example.cs
cargo run -- version
```
