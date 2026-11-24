use super::*;
use crate::service::llm::claude_code::check::Health;
use std::time::{Duration, Instant};

fn missing_path(name: &str) -> String {
    std::env::temp_dir()
        .join("degenview-no-such-claude")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn wait_for_check(host: &mut ClaudeCodeHost, ctx: &egui::Context, path: &str) {
    let started = Instant::now();
    while host.view(0).snapshot.is_none() || host.view(0).checking {
        host.update(ctx, Some(path), true);
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the check never ended"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn nothing_is_started_for_a_page_nobody_looks_at() {
    let ctx = egui::Context::default();
    let mut host = ClaudeCodeHost::default();
    host.update(&ctx, None, false);
    let view = host.view(0);
    assert!(view.snapshot.is_none() && !view.checking && view.sign_in.is_none());
}

#[test]
fn the_first_look_checks_on_a_worker_and_a_bad_path_is_an_error_not_signed_out() {
    let ctx = egui::Context::default();
    let mut host = ClaudeCodeHost::default();
    let path = missing_path("claude");
    host.update(&ctx, Some(&path), true);
    assert!(
        host.view(0).checking,
        "the frame did not wait for the answer"
    );
    wait_for_check(&mut host, &ctx, &path);
    let snapshot = host.view(0).snapshot.cloned().expect("a snapshot");
    assert!(
        matches!(snapshot.health, Health::Error(_)),
        "{:?}",
        snapshot.health
    );
}

#[test]
fn a_new_path_checks_again_and_check_again_does_not_stack_checks() {
    let ctx = egui::Context::default();
    let mut host = ClaudeCodeHost::default();
    let first = missing_path("one");
    host.update(&ctx, Some(&first), true);
    wait_for_check(&mut host, &ctx, &first);
    host.update(&ctx, Some(&first), true);
    assert!(
        !host.view(0).checking,
        "an unchanged path is not checked again"
    );
    let second = missing_path("two");
    host.update(&ctx, Some(&second), true);
    assert!(host.view(0).checking, "a changed path is");
    host.apply(&ctx, ClaudeCodeAction::CheckAgain, Some(&second));
    wait_for_check(&mut host, &ctx, &second);
}

#[test]
fn the_sign_in_needs_a_cli_that_was_found_and_a_code_needs_a_sign_in() {
    let ctx = egui::Context::default();
    let mut host = ClaudeCodeHost::default();
    let path = missing_path("claude");
    host.update(&ctx, Some(&path), true);
    wait_for_check(&mut host, &ctx, &path);
    host.apply(&ctx, ClaudeCodeAction::SignIn, Some(&path));
    assert!(
        host.view(0).sign_in.is_none(),
        "no program was found to run"
    );
    host.apply(
        &ctx,
        ClaudeCodeAction::SendCode("abc".to_owned()),
        Some(&path),
    );
    host.apply(&ctx, ClaudeCodeAction::CancelSignIn, Some(&path));
    assert!(host.view(0).sign_in.is_none());
}
