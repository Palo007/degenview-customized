@echo off
rem Uses the GNU (MinGW) toolchain set up in BUILDING-WINDOWS-GNU.md.
cd /d "%~dp0"
set "PATH=C:\Users\user\.tools\w64devkit\bin;%USERPROFILE%\.cargo\bin;%PATH%"
set "RUSTFLAGS=-L native=C:/Users/user/.tools/mingw-shim"
echo Starting DegenView (release). It builds first if the code changed.
cargo run --release --locked --bin degenview
if errorlevel 1 (
  echo.
  echo FAILED. Close degenview.exe if it is running, then try again.
  pause
)
