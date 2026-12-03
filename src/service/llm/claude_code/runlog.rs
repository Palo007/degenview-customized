//! The run log: a local file per co-pilot run with every line the CLI wrote and every line the
//! app wrote back, for troubleshooting. It is never synced and never leaves this computer.
//!
//! One JSON object per line: `{"t": <UTC time>, "dir": "argv" | "out" | "in" | "exit" | "note",
//! "msg": <the message, parsed when it is JSON>}`. The credential of the run is never written:
//! it is not on the command line (the MCP config names an environment variable), the child's
//! environment is not logged, and any string equal to the credential is replaced in what is
//! written. A file stops at [MAX_BYTES] with a marker; [prune] keeps the newest [KEEP_FILES] files
//! of the last [KEEP_DAYS] days.

use degenview_market_core::lock::lock;
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The most a file holds.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// The most files kept.
pub const KEEP_FILES: usize = 50;
/// The oldest a kept file may be.
pub const KEEP_DAYS: u64 = 14;
/// What a credential is replaced with.
const REDACTED: &str = "[redacted]";
/// A shorter secret would redact ordinary words.
const MIN_SECRET: usize = 8;
/// The folder under the app's data folder.
pub const FOLDER: &str = "copilot-logs";

/// The folder of all run logs.
pub fn root() -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(FOLDER))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// `2026-11-23T19:46:21.606Z`.
fn timestamp(epoch_ms: i64) -> String {
    let whole = degenview_market_core::calendar::iso8601(epoch_ms);
    let millis = epoch_ms.rem_euclid(1000);
    format!("{}.{millis:03}Z", whole.trim_end_matches(".000Z"))
}

/// `2026-11-23`.
fn day(epoch_ms: i64) -> String {
    timestamp(epoch_ms)[..10].to_owned()
}

/// Where the next run of chat `session` is logged: `<root>/<YYYY-MM-DD>/<session>-<run>.ndjson`,
/// the run being one more than the chat's logs of that day. `session` is cut to file-name-safe
/// characters.
pub fn next_path(root: &Path, session: &str, epoch_ms: i64) -> PathBuf {
    let session: String = session
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let dir = root.join(day(epoch_ms));
    let prefix = format!("{session}-");
    let taken = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(&prefix) && name.ends_with(".ndjson")
        })
        .count();
    dir.join(format!("{prefix}{}.ndjson", taken + 1))
}

/// Deletes logs older than [KEEP_DAYS] and all but the newest [KEEP_FILES], and the day folders
/// that are left empty. Best effort: a file that cannot be deleted stays.
pub fn prune(root: &Path) {
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    let Ok(days) = std::fs::read_dir(root) else {
        return;
    };
    for entry in days.flatten().filter(|entry| entry.path().is_dir()) {
        for file in std::fs::read_dir(entry.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = file.path();
            if path.extension().is_some_and(|ext| ext == "ndjson")
                && let Ok(modified) = file.metadata().and_then(|meta| meta.modified())
            {
                files.push((modified, path));
            }
        }
    }
    files.sort_by_key(|file| std::cmp::Reverse(file.0));
    let oldest = SystemTime::now()
        .checked_sub(Duration::from_secs(KEEP_DAYS * 86_400))
        .unwrap_or(UNIX_EPOCH);
    for (index, (modified, path)) in files.iter().enumerate() {
        if index >= KEEP_FILES || *modified < oldest {
            let _ = std::fs::remove_file(path);
        }
    }
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        // Only an empty folder goes (`remove_dir` refuses any other).
        let _ = std::fs::remove_dir(entry.path());
    }
}

struct State {
    file: File,
    written: usize,
    capped: bool,
}

/// An open run log. Cheap to share: the reader thread and the driver both write to it.
pub struct RunLog {
    secrets: Vec<String>,
    state: Mutex<State>,
}

impl RunLog {
    /// Prunes the old logs of `root` and creates the file at `path` (inside `root`). None when it
    /// cannot be created: a run never fails for want of a log. `secrets` are replaced wherever
    /// they appear.
    pub fn open(root: &Path, path: &Path, secrets: Vec<String>) -> Option<Arc<Self>> {
        prune(root);
        std::fs::create_dir_all(path.parent()?).ok()?;
        let file = File::create(path).ok()?;
        Some(Arc::new(Self {
            secrets: secrets
                .into_iter()
                .filter(|secret| secret.len() >= MIN_SECRET)
                .collect(),
            state: Mutex::new(State {
                file,
                written: 0,
                capped: false,
            }),
        }))
    }

    /// The command line, without the environment.
    pub fn argv(&self, exe: &Path, args: &[String]) {
        self.write(
            "argv",
            json!({"exe": exe.display().to_string(), "args": args}),
        );
    }

    /// A line the CLI wrote (`raw`, as received).
    pub fn inbound(&self, raw: &[u8]) {
        self.write("in", parsed(&String::from_utf8_lossy(raw)));
    }

    /// A line the app wrote to the CLI.
    pub fn outbound(&self, line: &str) {
        self.write("out", parsed(line));
    }

    pub fn note(&self, text: &str) {
        self.write("note", Value::String(text.to_owned()));
    }

    /// How the run ended.
    pub fn exit(&self, outcome: &str, code: Option<i32>, stderr: &str) {
        self.write(
            "exit",
            json!({"outcome": outcome, "code": code, "stderr": stderr}),
        );
    }

    fn write(&self, dir: &str, msg: Value) {
        let mut line = json!({"t": timestamp(now_ms()), "dir": dir, "msg": msg}).to_string();
        for secret in &self.secrets {
            if line.contains(secret.as_str()) {
                line = line.replace(secret.as_str(), REDACTED);
            }
        }
        let mut state = lock(&self.state);
        if state.capped {
            return;
        }
        if state.written + line.len() + 1 > MAX_BYTES {
            state.capped = true;
            let marker = json!({
                "t": timestamp(now_ms()),
                "dir": "note",
                "msg": format!("log truncated at {} MB", MAX_BYTES / (1024 * 1024)),
            })
            .to_string();
            let _ = writeln!(state.file, "{marker}");
            return;
        }
        if writeln!(state.file, "{line}").is_ok() {
            state.written += line.len() + 1;
        }
    }
}

/// The line as JSON when it is, else as a string.
fn parsed(line: &str) -> Value {
    let line = line.trim_end();
    serde_json::from_str(line).unwrap_or_else(|_| Value::String(line.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dv-runlog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn lines(path: &Path) -> Vec<Value> {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn the_path_is_the_day_the_chat_and_the_next_run() {
        let root = scratch("path");
        let at = 1_795_463_000_000;
        let first = next_path(&root, "chat-1", at);
        assert_eq!(first.file_name().unwrap(), "chat-1-1.ndjson");
        assert_eq!(first.parent().unwrap().file_name().unwrap(), "2026-11-23");
        std::fs::create_dir_all(first.parent().unwrap()).unwrap();
        std::fs::write(&first, "").unwrap();
        assert_eq!(
            next_path(&root, "chat-1", at).file_name().unwrap(),
            "chat-1-2.ndjson"
        );
        // A name with a separator cannot leave the day's folder.
        let odd = next_path(&root, "../x/y", at);
        assert_eq!(odd.parent(), first.parent());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lines_carry_a_time_and_a_direction_and_the_credential_is_replaced() {
        let root = scratch("redact");
        let path = root.join("d").join("s-1.ndjson");
        let log = RunLog::open(&root, &path, vec!["sekret-token-123".to_owned()]).unwrap();
        log.argv(
            Path::new("claude"),
            &["--x".to_owned(), "Bearer sekret-token-123".to_owned()],
        );
        log.outbound(r#"{"type":"user","text":"sekret-token-123"}"#);
        log.inbound(br#"{"type":"result"}"#);
        log.inbound(b"not json sekret-token-123");
        log.exit("finished", Some(0), "");
        let rows = lines(&path);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0]["dir"], "argv");
        assert_eq!(rows[1]["dir"], "out");
        assert_eq!(rows[2]["msg"]["type"], "result");
        assert!(rows[0]["t"].as_str().unwrap().ends_with('Z'));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("sekret-token-123"), "{text}");
        assert!(text.contains(REDACTED));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_stops_at_the_cap_with_one_marker() {
        let root = scratch("cap");
        let path = root.join("d").join("s-1.ndjson");
        let log = RunLog::open(&root, &path, vec![]).unwrap();
        let big = "x".repeat(1024 * 1024);
        for _ in 0..8 {
            log.outbound(&big);
        }
        log.note("after the cap");
        let size = std::fs::metadata(&path).unwrap().len() as usize;
        assert!(size <= MAX_BYTES + 512, "{size}");
        let rows = lines(&path);
        let last = rows.last().unwrap();
        assert!(last["msg"].as_str().unwrap().contains("truncated"));
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("after the cap")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pruning_keeps_the_newest_files_and_drops_empty_days() {
        let root = scratch("prune");
        let old = root.join("2026-01-01");
        let new = root.join("2026-11-23");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        for index in 0..(KEEP_FILES + 5) {
            std::fs::write(new.join(format!("s-{index}.ndjson")), "{}").unwrap();
        }
        let ancient = old.join("s-old.ndjson");
        std::fs::write(&ancient, "{}").unwrap();
        let file = std::fs::File::options().write(true).open(&ancient).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs((KEEP_DAYS + 1) * 86_400))
            .unwrap();
        drop(file);
        prune(&root);
        let left = std::fs::read_dir(&new).unwrap().count();
        assert_eq!(left, KEEP_FILES);
        assert!(!ancient.exists());
        assert!(!old.exists(), "the empty day goes");
        let _ = std::fs::remove_dir_all(&root);
    }
}
