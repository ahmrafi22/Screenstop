# Screenstop (Rust)

The Rust port of Screenstop. It is a single exe with no runtime to install.

## Build

Needs stable Rust with the MSVC toolchain.

```powershell
cargo test --release
cargo build --release
```

The app lands at `target\release\screenstop.exe`.

To draw every window to PNG files and check them without using the app:

```powershell
.\target\release\screenstop.exe --self-test shots
```

## Installer

Needs [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
Copy-Item target\release\screenstop.exe installer\dist\Screenstop.exe
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\Screenstop.iss
```

Create `installer\dist` first if it does not exist.

## Layout

| Crate | Contents |
| --- | --- |
| `crates/core` | settings, geometry, annotation and background models |
| `crates/capture` | screen and window capture, clipboard |
| `crates/render` | annotation, background and text rendering |
| `crates/app` | windows, tray, hotkeys, editor, settings |

It keeps its settings in `%APPDATA%\Screenstop-rs`, so it can be installed next to the C# app.
