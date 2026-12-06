@echo off
rem Uses the GNU (MinGW) toolchain set up in BUILDING-WINDOWS-GNU.md.
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.tools\w64devkit\bin;%USERPROFILE%\.cargo\bin;%PATH%"
set "RUSTFLAGS=-L native=%USERPROFILE%/.tools/mingw-shim"
echo Building DegenView (release). The first build takes about 8 minutes.
cargo build --release --locked --bin degenview
if errorlevel 1 (
  echo.
  echo BUILD FAILED. Close degenview.exe if it is running, then try again.
) else (
  echo.
  echo Done: %~dp0target\release\degenview.exe
)
pause
