# dotnet-sane

`dotnet-sane` is a minimal Rust console app that will grow into a Windows-safe source patching tool.

The project does not implement patching yet. Current commands only print placeholder messages showing which workflow was called and which arguments were received.

## Commands

- `patch --file <PATH> --patch-file <PATH>`
- `verify --file <PATH>`
- `inspect --file <PATH>`
- `version`

## Build

```powershell
cargo build
```

## Run

```powershell
cargo run -- patch --file example.cs --patch-file example.patch
cargo run -- verify --file example.cs
cargo run -- inspect --file example.cs
cargo run -- version
```
