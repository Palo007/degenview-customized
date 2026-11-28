//! A repaint diagnosis for idle CPU: with `DEGENVIEW_REPAINT_LOG=1` set, every five seconds it
//! writes how many frames each window drew and which code asked for them (egui's repaint causes,
//! file and line) to the console and to `degenview-repaint.log` in the system temp folder.
//! Off when the variable is unset; costs nothing then.

use eframe::egui;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Tally {
    frames: HashMap<egui::ViewportId, u32>,
    causes: HashMap<(egui::ViewportId, String), u32>,
    since: Option<Instant>,
}

pub(super) fn install(ctx: &egui::Context) {
    if std::env::var_os("DEGENVIEW_REPAINT_LOG").is_none() {
        return;
    }
    let path = std::env::temp_dir().join("degenview-repaint.log");
    eprintln!("repaint log: writing to {}", path.display());
    let tally = Arc::new(Mutex::new(Tally::default()));
    ctx.on_begin_pass(
        "repaint-log",
        Arc::new(move |ui: &mut egui::Ui| {
            let ctx = ui.ctx();
            let Ok(mut tally) = tally.lock() else { return };
            let viewport = ctx.viewport_id();
            *tally.frames.entry(viewport).or_default() += 1;
            for cause in ctx.repaint_causes() {
                let key = format!("{}:{} {}", cause.file, cause.line, cause.reason);
                *tally.causes.entry((viewport, key)).or_default() += 1;
            }
            let since = *tally.since.get_or_insert_with(Instant::now);
            if since.elapsed() < WINDOW {
                return;
            }
            let report = report(&tally, since.elapsed());
            *tally = Tally::default();
            eprint!("{report}");
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                let _ = file.write_all(report.as_bytes());
            }
        }),
    );
}

fn report(tally: &Tally, elapsed: Duration) -> String {
    let seconds = elapsed.as_secs_f32().max(0.001);
    let mut out = format!("--- repaints over {seconds:.1} s ---\n");
    let mut viewports: Vec<_> = tally.frames.iter().collect();
    viewports.sort_by(|a, b| b.1.cmp(a.1));
    for (viewport, frames) in viewports {
        out += &format!(
            "window {viewport:?}: {frames} frames ({:.1} per second)\n",
            *frames as f32 / seconds
        );
        let mut causes: Vec<_> = tally
            .causes
            .iter()
            .filter(|((id, _), _)| id == viewport)
            .map(|((_, cause), count)| (cause, count))
            .collect();
        causes.sort_by(|a, b| b.1.cmp(a.1));
        for (cause, count) in causes.into_iter().take(12) {
            out += &format!("  {count:>6}  {cause}\n");
        }
    }
    out
}
