//! The name of a saved conversation, written by a cheap model once its first reply is in. A
//! detached job: it never blocks the pane, a failure is only logged, and it writes only while the
//! conversation still has the default title, so a name the person typed always wins.

use super::history;
use crate::model::copilot::{AgentEvent, TITLE_SYSTEM, normalize_title, title_request};
use crate::service::llm::backend::{AgentBackend, AgentTurn};
use crate::service::llm::{ChatMessage, LlmError};
use crate::store::SharedStore;
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The model alias that names conversations.
pub const TITLE_MODEL: &str = "haiku";
/// How long the job has before it is given up on.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Names conversation `id`, which opened with `user` and was answered with `reply`, on a thread
/// of its own. The pane repaints when the name is written (it sees the store change).
pub fn spawn(
    ctx: &egui::Context,
    backend: Box<dyn AgentBackend>,
    store: SharedStore,
    id: String,
    user: String,
    reply: String,
) {
    let repaint = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("copilot-title".to_owned())
        .spawn(
            move || match generate(backend.as_ref(), &user, &reply, TIMEOUT) {
                Ok(title) => {
                    if history::set_generated_title(&store, &id, &title) {
                        repaint.request_repaint();
                    }
                }
                Err(error) => eprintln!("DegenView: could not title a co-pilot chat: {error}"),
            },
        );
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

    #[test]
    fn a_generated_title_does_not_replace_a_chosen_one() {
        use crate::model::copilot::Transcript;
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
