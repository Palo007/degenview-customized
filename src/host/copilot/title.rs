//! The name of a saved conversation, written by a cheap model once its first reply is in. A
//! detached job: it never blocks the pane, a failure is only logged, and it writes only while the
//! conversation still has the default title, so a name the person typed always wins.

use crate::model::copilot::{AgentEvent, TITLE_SYSTEM, normalize_title, title_request};
use crate::service::llm::backend::{AgentBackend, AgentTurn};
use crate::service::llm::{ChatMessage, LlmError};
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The model alias that names conversations.
pub const TITLE_MODEL: &str = "haiku";
/// How long the job has before it is given up on.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Names a conversation that opened with `user` and was answered with `reply`, on a thread of its
/// own. `write` stores a title and says whether it did (it refuses once the person named the chat);
/// it gets the generated title, or `fallback` when the job failed. The pane repaints when it wrote.
pub fn spawn(
    ctx: &egui::Context,
    backend: Box<dyn AgentBackend>,
    user: String,
    reply: String,
    fallback: Option<String>,
    write: impl FnOnce(&str) -> bool + Send + 'static,
) {
    let repaint = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("chat-title".to_owned())
        .spawn(move || {
            let written = match generate(backend.as_ref(), &user, &reply, TIMEOUT) {
                Ok(title) => write(&title),
                Err(error) => {
                    eprintln!("DegenView: could not title a chat: {error}");
                    fallback.is_some_and(|title| write(&title))
                }
            };
            if written {
                repaint.request_repaint();
            }
        });
}

/// Asks the backend for a title and cleans the answer up. The request is cancelled after `limit`.
pub fn generate(
    backend: &dyn AgentBackend,
    user: &str,
    reply: &str,
    limit: Duration,
) -> Result<String, LlmError> {
    let turn = AgentTurn {
        model: TITLE_MODEL.to_owned(),
        system: TITLE_SYSTEM.to_owned(),
        messages: vec![ChatMessage::user(title_request(user, reply))],
        mcp: None,
        resume: None,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let (cancel, done) = (cancel.clone(), done.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            while !done.load(Ordering::Relaxed) {
                if start.elapsed() >= limit {
                    cancel.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        })
    };
    let mut text = String::new();
    let result = backend.run_turn(turn, &cancel, &mut |event| {
        if let AgentEvent::TextDelta(delta) = event {
            text.push_str(&delta);
        }
    });
    done.store(true, Ordering::Relaxed);
    let _ = watchdog.join();
    result?;
    normalize_title(&text).ok_or_else(|| LlmError::Protocol("The model gave no title.".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::llm::backend::AgentBackend;
    use std::sync::atomic::AtomicBool;

    struct Says(&'static str);

    impl AgentBackend for Says {
        fn run_turn(
            &self,
            turn: AgentTurn,
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            assert_eq!(turn.model, TITLE_MODEL);
            assert!(turn.mcp.is_none(), "a title job has no tools");
            emit(AgentEvent::TextDelta(self.0.to_owned()));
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
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(LlmError::Cancelled)
        }
    }

    #[test]
    fn the_answer_is_cleaned_into_a_title() {
        let title = generate(&Says("Title: \"btc momentum\"\n"), "q", "a", TIMEOUT).unwrap();
        assert_eq!(title, "Btc Momentum");
        assert!(generate(&Says("  "), "q", "a", TIMEOUT).is_err());
    }

    #[test]
    fn a_job_that_never_answers_is_cancelled_at_its_limit() {
        let started = Instant::now();
        let result = generate(&Hangs, "q", "a", Duration::from_millis(150));
        assert!(matches!(result, Err(LlmError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    struct Fails;

    impl AgentBackend for Fails {
        fn run_turn(
            &self,
            _turn: AgentTurn,
            _cancel: &AtomicBool,
            _emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            Err(LlmError::Protocol("no".to_owned()))
        }
    }

    #[test]
    fn a_failed_title_writes_the_fallback_and_none_writes_nothing() {
        let ctx = egui::Context::default();
        let (sender, receiver) = std::sync::mpsc::channel();
        let tx = sender.clone();
        spawn(
            &ctx,
            Box::new(Fails),
            "q".to_owned(),
            "a".to_owned(),
            Some("Local".to_owned()),
            move |title| tx.send(title.to_owned()).is_ok(),
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).as_deref(),
            Ok("Local")
        );
        spawn(
            &ctx,
            Box::new(Fails),
            "q".to_owned(),
            "a".to_owned(),
            None,
            move |title| sender.send(title.to_owned()).is_ok(),
        );
        assert!(receiver.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn a_generated_title_does_not_replace_a_chosen_one() {
        use super::super::history;
        use crate::model::copilot::Transcript;
        use crate::store::SharedStore;
        let store: SharedStore = Arc::new(std::sync::Mutex::new(
            crate::store::Store::open_in_memory().unwrap(),
        ));
        let mut transcript = Transcript::default();
        transcript.push_user("q", 1);
        history::create(&store, "a", transcript.messages(), 1);
        history::rename(&store, "a", "Mine");
        assert!(!history::set_generated_title(&store, "a", "Theirs"));
        assert_eq!(
            history::listing(&store, Some("a")).sessions[0].title,
            "Mine"
        );
    }
}
