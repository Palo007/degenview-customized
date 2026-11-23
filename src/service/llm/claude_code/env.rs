//! The environment the CLI runs with. The child starts from nothing and gets an allowlist, so
//! a variable of the app's own (or of a parent Claude Code session) never changes which account
//! the CLI bills: everything that points it at an API key, a gateway or a cloud provider is
//! dropped, and only the subscription login (and an OAuth token the user set) is left.

/// Windows variables the CLI and its Git Bash lookup need (keep `PATHEXT` and `SYSTEMROOT`).
const WINDOWS: [&str; 14] = [
    "APPDATA",
    "COMSPEC",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "PATH",
    "PATHEXT",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];

const POSIX: [&str; 8] = [
    "HOME", "LOGNAME", "PATH", "SHELL", "TERM", "USER", "LANG", "LC_ALL",
];

/// Everything else that is passed on: the CLI's own config directory, proxies and certificates.
const NAMED: [&str; 11] = [
    "TMPDIR",
    "CLAUDE_CONFIG_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// Set whatever the app inherited.
const FORCED: [(&str, &str); 4] = [
    // The app owns tool timeouts.
    ("MCP_TOOL_TIMEOUT", "7200000"),
    // A background agent's result would seal the child early.
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("CLAUDE_CODE_ENTRYPOINT", "degenview"),
];

/// The variable that carries the run's MCP credential to the CLI. The config the CLI is given
/// names it (`${DEGENVIEW_MCP_TOKEN}`), so the token is never on the command line, where any
/// process of the user could read it.
pub const TOKEN_VAR: &str = "DEGENVIEW_MCP_TOKEN";

/// A variable's name as compared: Windows ignores case, other systems do not.
fn key(name: &str) -> String {
    if cfg!(windows) {
        name.to_ascii_uppercase()
    } else {
        name.to_owned()
    }
}

fn allowed(name: &str) -> bool {
    let name = key(name);
    // A parent session's variables, and every switch to an API key, gateway or cloud provider.
    // Only the OAuth token passes (the user's own, from `claude setup-token`).
    if name.starts_with("CLAUDE_CODE_") || name == "CLAUDECODE" {
        return name == "CLAUDE_CODE_OAUTH_TOKEN";
    }
    if name.starts_with("ANTHROPIC_") {
        return false;
    }
    name.starts_with("CLAUDE_")
        || WINDOWS
            .iter()
            .chain(&POSIX)
            .chain(&NAMED)
            .any(|listed| key(listed) == name)
}

/// What `inherited` leaves for the child, plus the forced variables. Values that start with
/// `()` (exported shell functions) are dropped.
#[cfg(test)]
pub fn child_env(inherited: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    child_env_with(inherited, &[])
}

/// [`child_env`] plus `extra` variables set on this child only. They win over anything inherited
/// with the same name.
pub fn child_env_with(
    inherited: impl IntoIterator<Item = (String, String)>,
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    let forced: Vec<String> = FORCED
        .iter()
        .map(|(name, _)| key(name))
        .chain(extra.iter().map(|(name, _)| key(name)))
        .collect();
    let mut env: Vec<(String, String)> = inherited
        .into_iter()
        .filter(|(name, value)| {
            allowed(name) && !value.starts_with("()") && !forced.contains(&key(name))
        })
        .collect();
    env.extend(
        FORCED
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    env.extend(extra.iter().cloned());
    env
}

/// The app's own environment, the part that is valid text.
pub fn inherited() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}
