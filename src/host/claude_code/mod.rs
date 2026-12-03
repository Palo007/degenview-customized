//! The Claude Code card's backend on Settings > AI: it runs the check (where the CLI is, whether it
//! is signed in, the models, the limits) on a worker and the sign-in as a child process, and
//! hands the page what it found. The check is made when the page is first looked at and again on
//! request or when the chosen path changes; a frame never waits for it.

use crate::service::llm::claude_code::check::{self, Health, Snapshot};
use crate::service::llm::claude_code::login::{LoginEnd, LoginJob};
use crate::service::work_queue::{self, Pending};
use crate::ui::settings::claude_code::{ClaudeCodeAction, ClaudeCodeView, SignInView};
use eframe::egui;

/// A sign-in the person started: running, or ended with something to read.
struct SignIn {
    job: LoginJob,
    output: String,
    end: Option<LoginEnd>,
}

#[derive(Default)]
pub struct ClaudeCodeHost {
    /// What the last check found. Kept in memory only, so the page draws at once the next time.
    snapshot: Option<Snapshot>,
    checking: Option<Pending<Snapshot>>,
    /// The path the last check was started with, to see a change.
    checked_path: Option<Option<String>>,
    sign_in: Option<SignIn>,
}

impl ClaudeCodeHost {
    /// Once per frame. `visible` is whether the page is on screen: nothing is started for a page
    /// nobody looks at. `configured` is the path chosen in the AI preferences.
    pub fn update(&mut self, ctx: &egui::Context, configured: Option<&str>, visible: bool) {
        if let Some(pending) = &mut self.checking
            && let Some(snapshot) =
                pending.poll_or(|| Snapshot::failed("The check was interrupted."))
        {
            crate::service::llm::claude_code::models::remember(&snapshot.models);
            self.snapshot = Some(snapshot);
            self.checking = None;
        }
        self.follow_sign_in();
        let configured = configured.map(str::trim).filter(|path| !path.is_empty());
        let changed = self
            .checked_path
            .as_ref()
            .is_some_and(|path| path.as_deref() != configured);
        if visible && self.checking.is_none() && (self.snapshot.is_none() || changed) {
            self.check(ctx, configured);
        }
    }

    fn check(&mut self, ctx: &egui::Context, configured: Option<&str>) {
        let path = configured.map(str::to_owned);
        self.checked_path = Some(path.clone());
        self.checking = Some(work_queue::start(Some(ctx.into()), move || {
            check::run(path.as_deref())
        }));
    }

    /// Notes how the sign-in is going; on success it is over and the page is checked again.
    fn follow_sign_in(&mut self) {
        let Some(sign_in) = &mut self.sign_in else {
            return;
        };
        sign_in.output = sign_in.job.output();
        if sign_in.end.is_none() {
            sign_in.end = sign_in.job.poll();
        }
        if sign_in.end.is_some_and(LoginEnd::succeeded) {
            self.sign_in = None;
            self.forget_check();
        }
    }

    /// Drops what was found, and any check still running that may have found it before the
    /// sign-in: the next `update` checks again.
    fn forget_check(&mut self) {
        self.snapshot = None;
        self.checking = None;
    }

    pub fn apply(
        &mut self,
        ctx: &egui::Context,
        action: ClaudeCodeAction,
        configured: Option<&str>,
    ) {
        match action {
            ClaudeCodeAction::CheckAgain => {
                if self.checking.is_none() {
                    self.check(
                        ctx,
                        configured.map(str::trim).filter(|path| !path.is_empty()),
                    );
                }
            }
            ClaudeCodeAction::SignIn => self.start_sign_in(ctx),
            ClaudeCodeAction::SendCode(code) => {
                if let Some(sign_in) = self
                    .sign_in
                    .as_mut()
                    .filter(|sign_in| sign_in.end.is_none())
                {
                    // A write that fails means the CLI has ended: the page shows how.
                    let _ = sign_in.job.send_code(&code);
                }
            }
            // Cancel while it runs, close once it has ended: either way it is gone, and the page
            // is checked again, since the CLI may have signed in just before.
            ClaudeCodeAction::CancelSignIn => {
                if let Some(mut sign_in) = self.sign_in.take() {
                    sign_in.job.cancel();
                    self.forget_check();
                }
            }
        }
    }

    fn start_sign_in(&mut self, ctx: &egui::Context) {
        if self.sign_in.is_some() {
            return;
        }
        let Some(exe) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.exe.clone())
        else {
            return;
        };
        let repaint = ctx.clone();
        match LoginJob::start(&exe, move || repaint.request_repaint()) {
            Ok(job) => {
                self.sign_in = Some(SignIn {
                    job,
                    output: String::new(),
                    end: None,
                });
            }
            Err(error) => {
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.health =
                        Health::Error(format!("Could not start the sign-in: {error}"));
                }
            }
        }
    }

    pub fn view(&self, now_ms: i64) -> ClaudeCodeView<'_> {
        ClaudeCodeView {
            snapshot: self.snapshot.as_ref(),
            checking: self.checking.is_some(),
            sign_in: self.sign_in.as_ref().map(|sign_in| SignInView {
                output: &sign_in.output,
                end: sign_in.end,
            }),
            now_ms,
        }
    }
}

#[cfg(test)]
mod tests;
