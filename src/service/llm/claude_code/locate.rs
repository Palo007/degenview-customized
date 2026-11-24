//! Finds the `claude` executable. Only a real executable counts: the npm shim `claude.cmd` is
//! never spawned.

use crate::service::llm::LlmError;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Where to look, as plain values so a test can give its own.
#[derive(Clone, Debug, Default)]
pub struct Search {
    /// The path chosen in the AI preferences.
    pub configured: Option<String>,
    pub path: Option<OsString>,
    pub home: Option<PathBuf>,
    /// `%APPDATA%` (Windows only).
    pub app_data: Option<PathBuf>,
}

impl Search {
    pub fn from_env(configured: Option<&str>) -> Self {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        Self {
            configured: configured.map(str::to_owned),
            path: std::env::var_os("PATH"),
            home,
            app_data: std::env::var_os("APPDATA").map(PathBuf::from),
        }
    }
}

/// The file name of the executable on this system.
fn exe_name() -> &'static str {
    if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    }
}

/// The executable to run: the configured path, else the first `claude` on `PATH`, else the
/// places the installers put it. [LlmError::NotInstalled] when there is none.
pub fn locate(configured: Option<&str>) -> Result<PathBuf, LlmError> {
    locate_in(&Search::from_env(configured))
}

pub fn locate_in(search: &Search) -> Result<PathBuf, LlmError> {
    if let Some(configured) = search
        .configured
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        let path = Path::new(configured);
        return if path.is_absolute() && path.is_file() {
            Ok(path.to_path_buf())
        } else {
            Err(LlmError::Config(format!(
                "The Claude Code path in the AI settings is not a file: {configured}"
            )))
        };
    }
    let on_path = search
        .path
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(exe_name()));
    let installed = search
        .app_data
        .iter()
        .map(|dir| {
            dir.join("npm")
                .join("node_modules")
                .join("@anthropic-ai")
                .join("claude-code")
                .join("bin")
                .join(exe_name())
        })
        .chain(
            search
                .home
                .iter()
                .map(|home| home.join(".local").join("bin").join(exe_name())),
        )
        .chain(
            search
                .home
                .iter()
                .map(|home| home.join(".claude").join("local").join(exe_name())),
        );
    on_path
        .chain(installed)
        .find(|candidate| candidate.is_file())
        .ok_or(LlmError::NotInstalled)
}
