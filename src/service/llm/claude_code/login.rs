//! Signing in from the app: `claude auth login` run as a child, its output shown to the person
//! (it prints the page to open) and a code they paste written back to it. The CLI stores the
//! login itself; the app never sees a token. The output is kept in memory only, bounded, and
//! never logged.

use super::process::kill_tree;
use degenview_market_core::lock::lock;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How much of the output is kept: the end of it.
const KEEP: usize = 32 * 1024;
/// The longest code that is sent.
pub const MAX_CODE: usize = 4096;
/// How long a sign-in may take before it is ended.
const DEADLINE: Duration = Duration::from_secs(15 * 60);
/// How long the readers get to finish after the CLI has exited.
const READERS_GRACE: Duration = Duration::from_millis(500);

/// Variables that would sign the CLI in some other way than the login this is asking for.
const DROPPED: [&str; 2] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoginEnd {
    /// The CLI exited with this code (`None`: ended by a signal).
    Exited(Option<i32>),
    TimedOut,
    Cancelled,
}

impl LoginEnd {
    /// Signed in: the CLI exited with 0.
    pub fn succeeded(self) -> bool {
        self == Self::Exited(Some(0))
    }
}

pub struct LoginJob {
    pid: u32,
    stdin: Option<ChildStdin>,
    output: Arc<Mutex<String>>,
    ended: Receiver<LoginEnd>,
    end: Option<LoginEnd>,
    finished: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl LoginJob {
    /// Starts `<exe> auth login`. `wake` is called whenever the output or the state changed,
    /// from another thread, to ask for a frame.
    pub fn start(exe: &Path, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        let mut command = Command::new(exe);
        command.args(["auth", "login"]);
        Self::spawn(command, wake)
    }

    /// Runs `command` as the login: the host's whole environment (the CLI needs its home and its
    /// config folder) less the API key variables, with the auto-updater off.
    fn spawn(
        mut command: Command,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        for name in DROPPED {
            command.env_remove(name);
        }
        command
            .env("DISABLE_AUTOUPDATER", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let output = Arc::new(Mutex::new(String::new()));
        let open_readers = Arc::new(AtomicUsize::new(0));
        if let Some(pipe) = child.stdout.take() {
            read_into(pipe, &output, &open_readers, &wake);
        }
        if let Some(pipe) = child.stderr.take() {
            read_into(pipe, &output, &open_readers, &wake);
        }
        let finished = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::new(AtomicBool::new(false));
        let (sender, ended) = mpsc::channel();
        let waiter = (finished.clone(), cancelled.clone());
        std::thread::Builder::new()
            .name("claude-code-login".to_owned())
            .spawn(move || {
                let (finished, cancelled) = waiter;
                let started = Instant::now();
                let end = loop {
                    match child.try_wait() {
                        Ok(Some(status)) => break LoginEnd::Exited(status.code()),
                        Ok(None) if started.elapsed() > DEADLINE => {
                            kill_tree(pid);
                            let _ = child.kill();
                            let _ = child.wait();
                            break LoginEnd::TimedOut;
                        }
                        Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                        Err(_) => break LoginEnd::Exited(None),
                    }
                };
                finished.store(true, Ordering::SeqCst);
                let grace = Instant::now();
                while open_readers.load(Ordering::SeqCst) > 0 && grace.elapsed() < READERS_GRACE {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let end = if cancelled.load(Ordering::SeqCst) {
                    LoginEnd::Cancelled
                } else {
                    end
                };
                let _ = sender.send(end);
                wake();
            })?;
        Ok(Self {
            pid,
            stdin,
            output,
            ended,
            end: None,
            finished,
            cancelled,
        })
    }

    /// What the CLI has written so far, without escape codes: the last 32 KiB.
    pub fn output(&self) -> String {
        lock(&self.output).clone()
    }

    /// How the sign-in ended, once it has.
    pub fn poll(&mut self) -> Option<LoginEnd> {
        if self.end.is_none() {
            self.end = self.ended.try_recv().ok();
        }
        self.end
    }

    /// Writes what the person pasted, trimmed, and a newline. Only this text reaches the CLI.
    pub fn send_code(&mut self, code: &str) -> std::io::Result<()> {
        let code = code.trim();
        if code.is_empty() || code.chars().count() > MAX_CODE {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let stdin = self.stdin.as_mut().ok_or(std::io::ErrorKind::BrokenPipe)?;
        stdin.write_all(code.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    }

    /// Ends the sign-in: the CLI and everything it started.
    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.stdin = None;
        self.stop();
    }

    fn stop(&self) {
        if !self.finished.load(Ordering::SeqCst) {
            kill_tree(self.pid);
        }
    }
}

impl Drop for LoginJob {
    fn drop(&mut self) {
        self.stdin = None;
        self.stop();
    }
}

fn read_into(
    mut pipe: impl Read + Send + 'static,
    output: &Arc<Mutex<String>>,
    open_readers: &Arc<AtomicUsize>,
    wake: &Arc<dyn Fn() + Send + Sync>,
) {
    let (output, open, wake) = (output.clone(), open_readers.clone(), wake.clone());
    open.fetch_add(1, Ordering::SeqCst);
    let spawned = std::thread::Builder::new()
        .name("claude-code-login-output".to_owned())
        .spawn({
            let open = open.clone();
            move || {
                let mut text = Utf8Chunks::default();
                let mut ansi = AnsiStripper::default();
                let mut chunk = [0u8; 2048];
                while let Ok(read @ 1..) = pipe.read(&mut chunk) {
                    let clean = ansi.push(&text.push(&chunk[..read]));
                    if !clean.is_empty() {
                        append(&mut lock(&output), &clean);
                        wake();
                    }
                }
                open.fetch_sub(1, Ordering::SeqCst);
            }
        });
    if spawned.is_err() {
        open.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Appends `text` and keeps only the last [KEEP] bytes, cut at a character.
fn append(output: &mut String, text: &str) {
    output.push_str(text);
    if output.len() > KEEP {
        let mut cut = output.len() - KEEP;
        while !output.is_char_boundary(cut) {
            cut += 1;
        }
        output.drain(..cut);
    }
}

/// Bytes to text across reads: a character split between two reads is joined.
#[derive(Default)]
struct Utf8Chunks {
    carry: Vec<u8>,
}

impl Utf8Chunks {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.carry.extend_from_slice(bytes);
        let mut text = String::new();
        loop {
            match std::str::from_utf8(&self.carry) {
                Ok(valid) => {
                    text.push_str(valid);
                    self.carry.clear();
                    return text;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    text.push_str(&String::from_utf8_lossy(&self.carry[..valid]));
                    match error.error_len() {
                        // The end of a character that the next read finishes.
                        None => {
                            self.carry.drain(..valid);
                            return text;
                        }
                        Some(bad) => {
                            text.push('\u{FFFD}');
                            self.carry.drain(..valid + bad);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Escape {
    #[default]
    Text,
    /// After ESC.
    Start,
    /// ESC [ ... until a final byte 0x40-0x7E.
    Csi,
    /// ESC ] ... until BEL or ESC \.
    Osc,
    OscClosing,
}

/// Removes terminal escape sequences (colours, cursor moves, window titles) and carriage
/// returns, across reads.
#[derive(Default)]
struct AnsiStripper {
    state: Escape,
}

impl AnsiStripper {
    fn push(&mut self, text: &str) -> String {
        let mut clean = String::with_capacity(text.len());
        for ch in text.chars() {
            self.state = match (self.state, ch) {
                (Escape::Text, '\u{1b}') => Escape::Start,
                (Escape::Text, '\r') => Escape::Text,
                (Escape::Text, ch) => {
                    clean.push(ch);
                    Escape::Text
                }
                (Escape::Start, '[') => Escape::Csi,
                (Escape::Start, ']') => Escape::Osc,
                // A two-character sequence such as ESC =.
                (Escape::Start, _) => Escape::Text,
                (Escape::Csi, '\u{40}'..='\u{7e}') => Escape::Text,
                (Escape::Csi, _) => Escape::Csi,
                (Escape::Osc, '\u{7}') => Escape::Text,
                (Escape::Osc, '\u{1b}') => Escape::OscClosing,
                (Escape::Osc, _) => Escape::Osc,
                (Escape::OscClosing, '\\') => Escape::Text,
                (Escape::OscClosing, _) => Escape::Osc,
            };
        }
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for `claude auth login`: prints a page to open, reads one line (the code) and
    /// ends with exit code 3. The real command opens a browser and changes the real login.
    fn fake_login() -> Command {
        #[cfg(windows)]
        {
            let mut command = Command::new("powershell");
            command.args([
                "-NoProfile",
                "-Command",
                "Write-Host 'Open https://example.test/auth'; $c = [Console]::In.ReadLine(); Write-Host ('got ' + $c); exit 3",
            ]);
            command
        }
        #[cfg(not(windows))]
        {
            let mut command = Command::new("sh");
            command.args([
                "-c",
                "echo 'Open https://example.test/auth'; read c; echo \"got $c\"; exit 3",
            ]);
            command
        }
    }

    fn wait(job: &mut LoginJob) -> LoginEnd {
        let started = Instant::now();
        loop {
            if let Some(end) = job.poll() {
                return end;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the job never ended"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for_output(job: &LoginJob, needle: &str) {
        let started = Instant::now();
        while !job.output().contains(needle) {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "no {needle:?} in {:?}",
                job.output()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_output_is_shown_a_pasted_code_is_written_and_the_exit_code_comes_back() {
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = woken.clone();
        let mut job = LoginJob::spawn(fake_login(), move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .expect("the stand-in starts");
        wait_for_output(&job, "https://example.test/auth");
        job.send_code("  abc-123  \n").expect("written");
        assert_eq!(wait(&mut job), LoginEnd::Exited(Some(3)));
        assert!(!LoginEnd::Exited(Some(3)).succeeded());
        assert!(job.output().contains("got abc-123"), "{:?}", job.output());
        assert!(
            woken.load(Ordering::SeqCst) > 0,
            "the page was never asked for a frame"
        );
    }

    #[test]
    fn an_empty_or_huge_code_is_refused_and_a_cancel_ends_the_job() {
        let mut job = LoginJob::spawn(fake_login(), || {}).expect("starts");
        assert!(job.send_code("   ").is_err());
        assert!(job.send_code(&"x".repeat(MAX_CODE + 1)).is_err());
        job.cancel();
        assert_eq!(wait(&mut job), LoginEnd::Cancelled);
        assert!(job.send_code("late").is_err(), "stdin is closed");
    }

    #[test]
    fn the_api_key_variables_are_not_passed_on_and_the_updater_is_off() {
        #[cfg(windows)]
        let (program, args): (&str, [&str; 3]) = (
            "powershell",
            [
                "-NoProfile",
                "-Command",
                "Write-Host (\"key=[$env:ANTHROPIC_API_KEY] upd=[$env:DISABLE_AUTOUPDATER]\")",
            ],
        );
        #[cfg(not(windows))]
        let (program, args): (&str, [&str; 3]) = (
            "sh",
            [
                "-c",
                "echo \"key=[$ANTHROPIC_API_KEY] upd=[$DISABLE_AUTOUPDATER]\"",
                "",
            ],
        );
        let mut command = Command::new(program);
        command.args(args.iter().filter(|arg| !arg.is_empty()));
        command
            .env("ANTHROPIC_API_KEY", "sk-test")
            .env("ANTHROPIC_AUTH_TOKEN", "t");
        let mut job = LoginJob::spawn(command, || {}).expect("starts");
        assert_eq!(wait(&mut job), LoginEnd::Exited(Some(0)));
        assert!(LoginEnd::Exited(Some(0)).succeeded());
        assert_eq!(job.output().trim(), "key=[] upd=[1]");
    }

    #[test]
    fn escape_codes_are_stripped_even_when_a_read_splits_them() {
        let mut ansi = AnsiStripper::default();
        let mut text = String::new();
        for piece in [
            "\u{1b}[1;32mOpen\u{1b}",
            "[0m \u{1b}]0;title\u{7}this\r\n",
            "\u{1b}]8;;http://x\u{1b}\\link",
        ] {
            text.push_str(&ansi.push(piece));
        }
        assert_eq!(text, "Open this\nlink");
    }

    #[test]
    fn a_character_split_between_reads_is_joined_and_the_output_is_bounded() {
        let bytes = "é".as_bytes();
        let mut chunks = Utf8Chunks::default();
        assert_eq!(chunks.push(&bytes[..1]), "");
        assert_eq!(chunks.push(&bytes[1..]), "é");
        let mut kept = String::new();
        for _ in 0..(KEEP / 3) {
            append(&mut kept, "éa");
        }
        assert!(kept.len() <= KEEP);
        assert!(kept.ends_with("éa"));
    }
}
