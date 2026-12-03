//! The CLI as a child process: a reader thread per pipe, the writer on the caller's thread, and a
//! guard that kills the whole tree when it goes out of scope.

use super::env;
use super::protocol::Inbound;
use super::runlog::RunLog;
use crate::service::llm::LlmError;
use degenview_market_core::lock::lock;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// How much of what the CLI wrote to stderr is kept for an error message.
const STDERR_KEEP: usize = 8 * 1024;
/// How long to wait for the CLI to exit before reading its stderr.
const EXIT_GRACE: Duration = Duration::from_millis(300);

/// A command for the CLI with the environment [env::child_env] allows and no console window.
pub fn command(exe: &Path) -> Command {
    command_with(exe, &[])
}

/// [`command`] with `extra` variables on this child only.
pub fn command_with(exe: &Path, extra: &[(String, String)]) -> Command {
    let mut command = Command::new(exe);
    command
        .env_clear()
        .envs(env::child_env_with(env::inherited(), extra));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Process {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Inbound>,
    stderr: Arc<Mutex<Vec<u8>>>,
    stderr_reader: Option<JoinHandle<()>>,
    log: Option<Arc<RunLog>>,
    exit: Option<std::process::ExitStatus>,
}

impl Process {
    pub fn spawn(
        exe: &Path,
        args: &[String],
        env: &[(String, String)],
        cwd: &Path,
        log: Option<Arc<RunLog>>,
    ) -> Result<Self, LlmError> {
        if let Some(log) = &log {
            log.argv(exe, args);
        }
        let mut child = command_with(exe, env)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => LlmError::NotInstalled,
                _ => LlmError::Protocol(format!("Could not start Claude Code: {error}")),
            })?;
        let stdin = child.stdin.take();
        let (sender, lines) = mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            let log = log.clone();
            std::thread::Builder::new()
                .name("claude-code-stdout".to_owned())
                .spawn(move || {
                    for line in BufReader::new(stdout).split(b'\n') {
                        let Ok(line) = line else { break };
                        if let Some(log) = &log {
                            log.inbound(&line);
                        }
                        // A line that is not a message we know the shape of is not ours to judge.
                        if let Ok(message) = serde_json::from_slice::<Inbound>(&line)
                            && sender.send(message).is_err()
                        {
                            break;
                        }
                    }
                })
                .map_err(|error| {
                    LlmError::Protocol(format!("Could not read Claude Code: {error}"))
                })?;
        }
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let stderr_reader = child.stderr.take().and_then(|mut pipe| {
            let tail = stderr.clone();
            std::thread::Builder::new()
                .name("claude-code-stderr".to_owned())
                .spawn(move || {
                    let mut chunk = [0u8; 1024];
                    while let Ok(read @ 1..) = pipe.read(&mut chunk) {
                        let mut kept = lock(&tail);
                        kept.extend_from_slice(&chunk[..read]);
                        if kept.len() > STDERR_KEEP {
                            let excess = kept.len() - STDERR_KEEP;
                            kept.drain(..excess);
                        }
                    }
                })
                .ok()
        });
        Ok(Self {
            child,
            stdin,
            lines,
            stderr,
            stderr_reader,
            log,
            exit: None,
        })
    }

    /// Writes one line and flushes it. stdin stays open until the process is dropped.
    pub fn send(&mut self, line: &str) -> std::io::Result<()> {
        if let Some(log) = &self.log {
            log.outbound(line);
        }
        let stdin = self.stdin.as_mut().ok_or(std::io::ErrorKind::BrokenPipe)?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    }

    pub fn recv(&self, timeout: Duration) -> Result<Inbound, RecvTimeoutError> {
        self.lines.recv_timeout(timeout)
    }

    /// The end of what the CLI wrote to stderr, once it has had a moment to exit.
    pub fn stderr_tail(&mut self) -> String {
        let deadline = std::time::Instant::now() + EXIT_GRACE;
        while matches!(self.child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if matches!(self.child.try_wait(), Ok(Some(_)))
            && let Some(reader) = self.stderr_reader.take()
        {
            let _ = reader.join();
        }
        String::from_utf8_lossy(&lock(&self.stderr))
            .trim()
            .to_owned()
    }

    /// Kills the CLI and everything it started, and waits for it.
    pub fn kill(&mut self) {
        self.stdin = None;
        if matches!(self.child.try_wait(), Ok(None)) {
            kill_tree(self.child.id());
            let _ = self.child.kill();
        }
        self.exit = self.child.wait().ok();
    }

    /// Ends the run's log with how it went: the CLI is stopped first, so `code` is of that.
    pub fn log_exit(&mut self, outcome: &str) {
        let stderr = self.stderr_tail();
        self.kill();
        if let Some(log) = &self.log {
            log.exit(outcome, self.exit.and_then(|status| status.code()), &stderr);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(windows)]
pub(super) fn kill_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(unix)]
pub(super) fn kill_tree(pid: u32) {
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
