# Building DegenView on Windows without Visual Studio

This is a local guide for building DegenView on this PC with the **GNU (MinGW) toolchain**
instead of Microsoft's. The official guide ([BUILDING.md](BUILDING.md)) assumes the Visual Studio
C++ Build Tools (about 5–7 GB). The upstream project does not test this route. Upstream CI and
releases build only with MSVC. It works here as of `v0.6.0-rc.30` (November 2026).

## What is needed

| Component | Where | Notes |
|---|---|---|
| Rust, `stable-x86_64-pc-windows-gnu` | `%USERPROFILE%\.cargo`, `%USERPROFILE%\.rustup` | Installed with rustup. It is the default toolchain. The MSVC toolchain was removed. |
| w64devkit (GCC 16.2, `windres`, `ar`, …) | `%USERPROFILE%\.tools\w64devkit` | Portable, no installer. GCC compiles SQLite and `ring`. `windres` puts the app icon into the exe. |
| `libgcc_eh.a` stand-in | `%USERPROFILE%\.tools\mingw-shim\libgcc_eh.a` | An **empty** archive. See below. |
| Git | already installed | `build.rs` reads the commit hash for the build id. |

Visual Studio and the Windows SDK are **not** needed.

### Why the empty `libgcc_eh.a`

Rust's `windows-gnu` target always links with `-lgcc_eh`. w64devkit's GCC does not ship a separate
`libgcc_eh.a`, because its unwinder (`_Unwind_Resume` and the rest) is already inside `libgcc.a`.
Without the stand-in, every link fails with:

```
ld.exe: cannot find -lgcc_eh: No such file or directory
```

An empty archive satisfies the linker, and the real symbols come from `libgcc.a`. It lives in its
own folder, so w64devkit itself is unchanged. To recreate it:

```powershell
New-Item -ItemType Directory -Force $env:USERPROFILE\.tools\mingw-shim
```

```powershell
& "$env:USERPROFILE\.tools\w64devkit\bin\ar.exe" rcs $env:USERPROFILE\.tools\mingw-shim\libgcc_eh.a
```

## One-time setup (already done on this PC)

```powershell
winget install --id Rustlang.Rustup -e
```

Open a new terminal, then:

```powershell
rustup set default-host x86_64-pc-windows-gnu
```

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal
```

```powershell
rustup default stable-x86_64-pc-windows-gnu
```

```powershell
rustup toolchain uninstall stable-x86_64-pc-windows-msvc
```

## Build

Run from this folder (the repo root). The two environment variables last
only for that terminal session:

```powershell
$env:PATH = "$env:USERPROFILE\.tools\w64devkit\bin;$env:USERPROFILE\.cargo\bin;$env:PATH"; $env:RUSTFLAGS = "-L native=$env:USERPROFILE/.tools/mingw-shim"; cargo build --release
```

- The output is `target\release\degenview.exe` (about 55 MB).
- The first build takes about 8 minutes. After a code change only DegenView itself recompiles,
  which takes a few minutes in release mode.
- Close the app before rebuilding. Windows will not let the linker overwrite a running `.exe`.
- To build and start it in one step, use `cargo run --release` instead of `cargo build --release`.
- Run the tests with `cargo test` and the same environment.

The finished exe needs only DLLs that ship with Windows (`KERNEL32`, `USER32`, `msvcrt`, `opengl32`,
`dxgi`, …), and no MinGW or GCC runtime DLLs. Check it with:

```powershell
& "$env:USERPROFILE\.tools\w64devkit\bin\objdump.exe" -p target\release\degenview.exe | Select-String "DLL Name"
```

## Expected warnings

These are harmless:

- A few `function ... is never used` warnings in `src\model\webhook` and `src\service\update`.
- `unused dependency: tar` in the manifest.

## Disk space

The `target\` folder is about 2 GB after a release build. If space runs low, `cargo clean` removes it.
The next build is then a full build again.

## Things to know when using your own build

- **Your data is shared with the official app.** Both use `%APPDATA%\es.nico.degenview`
  (SQLite database, scripts, settings). Run only one of the two at a time.
- **Do not accept the in-app update in your own build.** The updater replaces the running exe with
  the official release, which does not have the local changes below. Rebuild from source instead
  (`git pull`, then build).

## Local changes in this checkout

### Vertical zoom for indicator panes

Script panes (indicators drawn under the chart, `overlay=false`) used to always fit their value
axis to every output in view, with no way to zoom. They now work like the main price axis:

| Action | Where | Effect |
|---|---|---|
| Mouse wheel / trackpad pinch | Over the pane's value axis (right edge) | Zoom the pane's values in or out about the centre |
| Drag up / down | On the pane's value axis | Stretch (up) or squeeze (down) the pane's values |
| Drag | Inside a zoomed pane | Moves through time, and also moves the pane's values up and down |
| Double-click | On the pane's value axis | Back to the automatic fit |
| Escape during a drag | | Cancels the drag |
| Reset chart view | | Also resets every pane's zoom |

The zoom is relative to the automatic fit, so it keeps its effect as you scroll. Each pane has its
own zoom, and it is not saved between sessions.

### Resizable indicator panes

The split between the chart and its indicator panes used to be fixed: the panes always shared 30%
of the height. The line above each pane can now be dragged:

| Action | Where | Effect |
|---|---|---|
| Drag up / down | On the line above a pane (the cursor becomes ↕) | Moves height between the pane and the chart (or the pane) above it |
| Double-click | On that line | That pane and its neighbour go back to the default split |
| Escape during a drag | | Cancels the drag |

- The chart keeps at least 90 px and each pane at least 40 px.
- Lines next to a collapsed (folded) pane do not move, and none move while a pane is maximized.
- The height is stored with the indicator as a share of the chart's height (`pane_height` on the
  indicator), so it is **saved** and survives restarts and window resizing.

Files:
- `src/ui/chart/card/pane_scale.rs` (new): the zoom state and its maths, with unit tests.
- `src/model/chart/canvas/mod.rs`: `split_panes_sized`, the height split with per-pane shares (tests
  in `canvas/tests.rs`).
- `src/model/pine/instance.rs`: the saved `pane_height` field.
- `src/ui/chart/card/navigation.rs`: wheel, drag, double-click and cursor handling for the pane axis
  and the pane lines.
- `src/ui/chart/card/scripts.rs`, `frame.rs`, `body.rs`, `mod.rs`, `view.rs`: apply the zoom when a
  pane is drawn, and wire in the state.
