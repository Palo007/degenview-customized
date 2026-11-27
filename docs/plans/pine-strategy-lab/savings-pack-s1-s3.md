# Savings pack S1–S3 for the Pine Studio assistant through Claude Code (owner picked Option A, 2026-11-25)

Branch: feat/pine-studio-claude-code (after 0256ca76). Applies ONLY to the Claude Code backend (PineBackend::ClaudeCode). The API path stays as it is.

## S1 — continue the CLI conversation (--resume)
Today src/pine_studio/ai/host.rs:427 sets `resume: None`, so every request starts a fresh CLI session and replays up to 6 earlier turns plus the script (prompt::build_messages, host.rs:356). The backend already supports resume: AgentTurn.resume (src/service/llm/backend.rs:53-64); with it the backend sends only the LAST message, and if the resume fails it starts again from the whole `messages` in the same turn (src/service/llm/claude_code/mod.rs:141-216, `sent()` at :384).
1. Find how the co-pilot learns the CLI session id of a finished turn (an AgentEvent or the result message; see src/host/copilot and resume.rs `remember`). Use the same source in run_cli (src/pine_studio/ai/cli.rs:168) and return it in `Ended` (new field, e.g. `cli_session: Option<String>`; the HTTP loop sets None).
2. The Assistant (src/pine_studio/ai/mod.rs) keeps, in memory only (not saved), the session of the open chat: { id, model, covers: number of turns in self.ai.turns after the reply joined, source_hash: hash of the draft text the turn ended with (FNV-1a like host/copilot/resume.rs fingerprint, or std hash) , script id }. Set it when a CLI request ends well. Clear it when the request fails or is cancelled, when the chat is cleared, when another script's chat is shown, when history is restored, and when the user picks another backend.
3. When sending through Claude Code: resume = Some(id) only if the stored session's script id and model equal this request's, and covers == current turns.len() (nothing was removed or edited). Otherwise None (fresh, as today).
4. When resuming AND the current source hashes to the stored source_hash (the user did not change the script, and an applied change counts as a change), the last user message does not carry the script: it says "The script has not changed since your last answer. Use read_script, outline_script or find_in_script if you need to see it again." plus the typed text (keep diagnostics out; they are unchanged too). In every other case the last message is built exactly as today (whole script or the long-script overview). The earlier messages in `messages` stay as today, so the backend's own fallback (fresh session) still has the chat; in that fallback the "unchanged" sentence is still true and the model can read the draft with its tools.
5. Mode change under Auto (S2) changes the model, so it starts fresh: that is correct.

## S2 — model and effort per mode
1. src/service/llm/prefs.rs: new `pub const PINE_AUTO_MODEL: &str = "auto";` and the default of `pine_claude_code_model` becomes it (old saved values, e.g. "sonnet", stay). Update the test the_pine_assistant_uses_the_api_until_claude_code_is_chosen (default is now "auto").
2. A pure function (in src/pine_studio/ai/cli.rs or prompt.rs) `cli_model(picked: &str, mode: Mode) -> (String, Option<Effort>)`: picked == "auto" -> Ask: ("sonnet", Low), Edit: ("sonnet", Medium), Plan: ("opus", High). (Check the real Mode variants in prompt.rs.) Any other picked model: that model, with the same per-mode effort only if the model supports effort (use src/service/llm/claude_code/models.rs `supports_effort` when the model list is known; otherwise pass effort only for the aliases "sonnet" and "opus"; "haiku" gets None). Effort is crate::model::copilot::Effort (src/model/copilot/composer.rs:96); the backend takes it via ClaudeCodeBackend::with_effort (src/service/llm/claude_code/mod.rs:126).
3. host.rs ai_cli_job (~:408-429) uses cli_model for model and effort.
4. Model menu (src/pine_studio/ai/panel.rs:247 model_menu, "Claude Code · your subscription" section): first row "Auto — Sonnet for Ask and Edit, Opus for Plan" (short label "Auto" where the current pick is shown, host.rs:112 model_label). Keep kit::fitted_menu rules (AGENTS.md: menus fit their rows).

## S3 — usage line in the Pine panel
1. run_cli receives AgentEvent::Usage(TurnUsage) (src/service/llm/claude_code/translate.rs:187; TurnUsage in src/model/copilot). Pass it on (new Progress variant or field in Ended) so the Assistant keeps the last request's usage and a running total for the open chat (memory only).
2. Panel: one small gray line under the composer when Claude Code is chosen and a usage is known, e.g. "Last request: 12.3k tokens in (9.8k from cache) · 1.1k out · ≈ $0.04 at API prices". Reuse src/ui/copilot/usage.rs helpers if the layering test (src/layout_tests.rs) allows pine_studio to import them; otherwise write a small formatter in pine_studio with the same number format. Follow docs/agent-guides/ui-style.md (gray text, no blue, flat).

## Tests
- cli_model: auto per mode; explicit opus/sonnet keep per-mode effort; haiku gets no effort.
- resume decision: resumes only with same script, model and covers; none after an error/cancel/clear/backend switch.
- last message: "unchanged" sentence only when resuming and the source hash matches; whole script otherwise.
- run_cli returns the session id and usage from a StandIn backend (cli.rs tests).
- prefs default "auto"; old "sonnet" stays.
- panel usage text formatting.

## Docs
docs/ai-assistant.md: a short "Claude Code: saving usage" part (resume, Auto per mode, usage line). No new changes/ fragment: edit the unreleased line in changes/pine-studio-claude-code.md only if needed to mention Auto model choice.
