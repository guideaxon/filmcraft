# Building and running FilmCraft on Windows

These are the steps used to build the `filmcraft` executable from a clean checkout and launch it without VS Code.

## Prerequisites

- Rust toolchain (stable, edition 2024 support) installed through `rustup`, with `cargo` on `PATH`.
- The MSVC build tools (Visual Studio Build Tools, "Desktop development with C++"), which the Rust MSVC target needs for linking.
- Optional: `ffmpeg`, only for `cargo xtask fixtures`. It is not needed to build or run the editor.

## Build

From the repository root (`D:\GAXON\filmcraft`):

```powershell
cargo build --release -p filmcraft
```

- The first release build compiles the whole dependency tree. It took longer than 10 minutes here, so run it in a terminal that does not time out.
- Output: `target\release\filmcraft.exe` (about 90 MB).
- For a faster build with debug info, use `cargo build -p filmcraft`. The output is `target\debug\filmcraft.exe`.

Optional checks (see `AGENTS.md` for the full list): `cargo fmt --check`, `cargo clippy -p filmcraft --all-targets -- -D warnings`, `cargo nextest run -p filmcraft`.

## Run

From a terminal:

```powershell
.\target\release\filmcraft.exe
```

Or build and run in one step, with the control channel enabled (see `docs/control-protocol.md`):

```powershell
cargo run -p filmcraft -- --control 9886
```

## Desktop shortcut (run without VS Code)

Create a shortcut that points at the built executable. Run this in PowerShell:

```powershell
$desk = [Environment]::GetFolderPath('Desktop')
$ws = New-Object -ComObject WScript.Shell
$s = $ws.CreateShortcut("$desk\FilmCraft.lnk")
$s.TargetPath = "D:\GAXON\filmcraft\target\release\filmcraft.exe"
$s.WorkingDirectory = "D:\GAXON\filmcraft"
$s.Description = "FilmCraft video editor"
$s.Save()
```

Double-click **FilmCraft** on the desktop to start the editor.

## Notes

- The shortcut points at the build output in `target\`. `cargo clean` deletes the exe, so rebuild before using the shortcut.
- After pulling new changes, rerun the build command to update the exe. The shortcut needs no change.
- `CRAFT_FONTS_DIR` is optional. Unset, the build uses bundled and system fonts.
