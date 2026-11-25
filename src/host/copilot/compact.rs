//! Compaction's summary job: a one-shot run of the backend, with no tools, that writes the gist
//! of the earlier messages. It runs on a thread of its own, is polled once a frame like a [Run],
//! and is stopped by dropping it. A failure changes nothing: the pane shows an error and keeps
//! the whole conversation.

use crate::model::copilot::{AgentEvent, summary_request};
use crate::service::llm::backend::{AgentBackend, AgentTurn};
use crate::service::llm::report::ErrorReport;
use crate::service::llm::{ChatMessage, LlmError, Role};
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How long the job has before it is given up on.
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// The model used when the settings name none.
pub const FALLBACK_MODEL: &str = "sonnet";
/// The most characters of conversation the job is sent; the oldest messages are left out.
const MAX_INPUT_CHARS: usize = 200_000;
/// The longest summary kept.
const MAX_SUMMARY_CHARS: usize = 12_000;

/// A summary being written for the messages before `point`.
pub struct Compaction {
    rx: Receiver<Result<String, LlmError>>,
    cancel: Arc<AtomicBool>,
    /// Where the marker goes when the summary is in.
    pub point: usize,
}

impl Drop for Compaction {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Compaction {
    /// Starts summarising `earlier` with `model` (the session's, else [FALLBACK_MODEL]).
    pub fn start(
        ctx: &egui::Context,
        backend: Box<dyn AgentBackend>,
        model: &str,
        system: &'static str,
        earlier: Vec<ChatMessage>,
        point: usize,
    ) -> Result<Self, ErrorReport> {
        let (sender, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let repaint = ctx.clone();
        let model = if model.trim().is_empty() {
            FALLBACK_MODEL.to_owned()
        } else {
            model.trim().to_owned()
        };
        std::thread::Builder::new()
            .name("chat-compact".to_owned())
            .spawn(move || {
                let result = summarise(backend.as_ref(), &model, system, &earlier, &flag, TIMEOUT);
                let _ = sender.send(result);
                repaint.request_repaint();
            })
            .map_err(|_| ErrorReport::message("Could not start the summary."))?;
        Ok(Self { rx, cancel, point })
    }

    /// The outcome, once there is one.
    pub fn poll(&mut self) -> Option<Result<String, LlmError>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(LlmError::Protocol(
                "The summary stopped unexpectedly.".to_owned(),
            ))),
        }
    }
}

/// The messages as the summary job reads them: `[User]: ...` and `[Assistant]: ...`, blank line
/// between. Over `max_chars`, the oldest messages are left out and a line says so.
pub fn serialise(messages: &[ChatMessage], max_chars: usize) -> String {
    let lines: Vec<String> = messages
        .iter()
        .filter(|message| !message.content.trim().is_empty())
        .map(|message| {
            let who = match message.role {
                Role::User => "User",
                Role::Assistant => "Assistant",
            };
            format!("[{who}]: {}", message.content.trim())
        })
        .collect();
    let mut kept = 0;
    let mut used = 0;
    for line in lines.iter().rev() {
        let size = line.chars().count() + 2;
        if used + size > max_chars && kept > 0 {
            break;
        }
        used += size;
        kept += 1;
    }
    let start = lines.len() - kept;
    let mut text = String::new();
    if start > 0 {
        text.push_str("[Older messages left out]\n\n");
    }
    text.push_str(&lines[start..].join("\n\n"));
    if kept == 1 && text.chars().count() > max_chars {
        text = text.chars().take(max_chars).collect();
    }
    text
}

/// Asks the backend for the summary and returns it. Cancelled by `cancel`, and after `limit`.
pub fn summarise(
    backend: &dyn AgentBackend,
    model: &str,
    system: &str,
    earlier: &[ChatMessage],
    cancel: &AtomicBool,
    limit: Duration,
) -> Result<String, LlmError> {
    let turn = AgentTurn {
        model: model.to_owned(),
        system: system.to_owned(),
        messages: vec![ChatMessage::user(summary_request(&serialise(
            earlier,
            MAX_INPUT_CHARS,
        )))],
        mcp: None,
        resume: None,
    };
    let done = AtomicBool::new(false);
    let timed_out = AtomicBool::new(false);
    let mut text = String::new();
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            let start = Instant::now();
            while !done.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                if start.elapsed() >= limit {
                    timed_out.store(true, Ordering::Relaxed);
                    cancel.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let result = backend.run_turn(turn, cancel, &mut |event| {
            if let AgentEvent::TextDelta(delta) = event {
                text.push_str(&delta);
            }
        });
        done.store(true, Ordering::Relaxed);
        result
    });
    match result {
        Err(LlmError::Cancelled) if timed_out.load(Ordering::Relaxed) => Err(LlmError::Protocol(
            format!("The summary took longer than {} seconds.", limit.as_secs()),
        )),
        Err(error) => Err(error),
        Ok(()) => {
            let text = text.trim();
            if text.is_empty() {
                return Err(LlmError::Protocol("The model gave no summary.".to_owned()));
            }
            Ok(text.chars().take(MAX_SUMMARY_CHARS).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::copilot::COMPACT_SYSTEM;
    use std::sync::Mutex;

    struct Says(&'static str);

    impl AgentBackend for Says {
        fn run_turn(
            &self,
            turn: AgentTurn,
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            assert!(turn.mcp.is_none(), "the summary has no tools");
            assert_eq!(turn.system, COMPACT_SYSTEM);
            assert_eq!(turn.messages.len(), 1);
            emit(AgentEvent::TextDelta(self.0.to_owned()));
            Ok(())
        }
    }

    struct Seen(Arc<Mutex<Option<AgentTurn>>>);

    impl AgentBackend for Seen {
        fn run_turn(
            &self,
            turn: AgentTurn,
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            *self.0.lock().unwrap() = Some(turn);
            emit(AgentEvent::TextDelta("ok".into()));
            Ok(())
        }
    }

    struct Hangs;

    impl AgentBackend for Hangs {
        fn run_turn(
            &self,
            _turn: AgentTurn,
            cancel: &AtomicBool,
            _emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            while !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(LlmError::Cancelled)
        }
    }

    fn earlier() -> Vec<ChatMessage> {
        vec![
            ChatMessage::user("BTC at 60k?"),
            ChatMessage::assistant("Yes, 60,120."),
        ]
    }

    fn wait(job: &mut Compaction) -> Result<String, LlmError> {
        let start = Instant::now();
        loop {
            if let Some(result) = job.poll() {
                return result;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "no outcome");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_summary_is_the_trimmed_text_of_the_reply() {
        let cancel = AtomicBool::new(false);
        let summary = summarise(
            &Says("  BTC near 60k.\n"),
            "sonnet",
            COMPACT_SYSTEM,
            &earlier(),
            &cancel,
            TIMEOUT,
        );
        assert_eq!(summary.unwrap(), "BTC near 60k.");
    }

    #[test]
    fn the_job_uses_the_sessions_model_and_sends_the_earlier_messages_as_text() {
        let seen = Arc::new(Mutex::new(None));
        let cancel = AtomicBool::new(false);
        summarise(
            &Seen(seen.clone()),
            "opus",
            COMPACT_SYSTEM,
            &earlier(),
            &cancel,
            TIMEOUT,
        )
        .unwrap();
        let turn = seen.lock().unwrap().take().unwrap();
        assert_eq!(turn.model, "opus");
        let text = &turn.messages[0].content;
        assert!(text.contains("[User]: BTC at 60k?\n\n[Assistant]: Yes, 60,120."));
    }

    #[test]
    fn an_empty_reply_and_a_timeout_are_errors() {
        let cancel = AtomicBool::new(false);
        assert!(
            summarise(
                &Says("  "),
                "sonnet",
                COMPACT_SYSTEM,
                &earlier(),
                &cancel,
                TIMEOUT
            )
            .is_err()
        );
        let error = summarise(
            &Hangs,
            "sonnet",
            COMPACT_SYSTEM,
            &earlier(),
            &cancel,
            Duration::from_millis(60),
        )
        .unwrap_err();
        assert!(matches!(error, LlmError::Protocol(_)), "{error:?}");
    }

    #[test]
    fn a_started_job_reports_its_outcome_and_an_empty_model_falls_back() {
        let ctx = egui::Context::default();
        let mut job = Compaction::start(
            &ctx,
            Box::new(Says("gist")),
            " ",
            COMPACT_SYSTEM,
            earlier(),
            7,
        )
        .unwrap();
        assert_eq!(job.point, 7);
        assert_eq!(wait(&mut job).unwrap(), "gist");
        let seen = Arc::new(Mutex::new(None));
        let mut job = Compaction::start(
            &ctx,
            Box::new(Seen(seen.clone())),
            "",
            COMPACT_SYSTEM,
            earlier(),
            2,
        )
        .unwrap();
        wait(&mut job).unwrap();
        assert_eq!(seen.lock().unwrap().take().unwrap().model, FALLBACK_MODEL);
    }

    #[test]
    fn dropping_a_job_cancels_it() {
        let ctx = egui::Context::default();
        let job = Compaction::start(
            &ctx,
            Box::new(Hangs),
            "sonnet",
            COMPACT_SYSTEM,
            earlier(),
            2,
        )
        .unwrap();
        let flag = job.cancel.clone();
        drop(job);
        assert!(flag.load(Ordering::Relaxed));
    }

    #[test]
    fn a_huge_conversation_loses_its_oldest_messages_first() {
        let messages: Vec<ChatMessage> = (0..10)
            .map(|i| ChatMessage::user(format!("message {i} {}", "x".repeat(100))))
            .collect();
        let text = serialise(&messages, 450);
        assert!(text.starts_with("[Older messages left out]"));
        assert!(text.contains("message 9"));
        assert!(!text.contains("message 0 "));
        let all = serialise(&messages[..2], 10_000);
        assert!(
            !all.contains("left out") && all.contains("message 0") && all.contains("message 1")
        );
    }
}
