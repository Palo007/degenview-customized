# Review: tv-alerts-trading.md

**Verdict: [OKAY]**. The plan can be executed. About 60 file:line claims were spot-checked and all of them
point at the code they describe. Examples: `macos_notifications.rs:37/45/253-274`, `app/mod.rs:305/474/487-490`,
`runtime.rs:66/118/184`, `model/chart/context/mod.rs:21/136/200/208/415/465/495/544/826`,
`crosshair.rs:66-90`, `shortcut.rs:471/521`, paper engine `:488/767/818/862/895`, host paper
`:223/335/349/440/448`, `settings/window.rs:32/267/771/794-810`, `Cargo.toml:99-100`. Every `kit::`
helper the plan names exists, and so do `Panel::right`, `raise_viewport`, `reset_view_keeping_zoom`,
`advance_go_to_date`, `pinned_timeframes_cached` / `pine_subscriptions_cached`, `toolbar::set_timeframe`
and `NoticeKind::Rejected`. Every slice has tests and an acceptance list that can be run. A1 and A3 got
a light review only: A1 is already in progress (`WindowEnv.alert_banner` exists), and I found nothing
wrong in A3.

None of the items below blocks the work. Fix them in the plan, or have the builder of each slice
follow them.

1. FIX (C1 step 3, wrong assumption): "`ui.interact` ... registered before the plot's drag sense" is
   backwards for egui 0.36. The plot allocates `Sense::click_and_drag()` at
   `src/ui/chart/card/body.rs:460`, and a widget registered later wins the pointer. Register the "+"
   button after the plot, the way the paper pills do (`src/ui/paper/chart_trading.rs:440`). Then make
   sure the body's pan and drawing code ignores a press that started on the button. The input file
   is `src/ui/chart/card/context.rs` (`Spot::PriceAxis` :75, `request` :62).
2. FIX (C1 step 3): the plan says "reuse the right-click freeze", but no right-click freeze exists.
   The only freeze is `src/workspace/grid.rs:38 freeze`, used for the overlay card. In addition,
   `crosshair.rs:67` stops painting the tag (and so the new button) while the crosshair is
   `frozen`. Either carry the price in `ContextRequest.price` and drop the freeze requirement, or
   state that a new freeze must be added and that it must keep the button painted.
3. FIX (A2 step 1): windows-sys 0.61 only compiles `WNDCLASSW` / `RegisterClassW` with the
   `Win32_Graphics_Gdi` feature (`hbrBackground: HBRUSH`). Add that feature to the list, or write
   "add the features the compiler asks for; `Cargo.lock` must not gain a package".
4. FIX (B4 step 5): `AlertCoordinator::tick` (`src/app/alert/mod.rs:137`) returns `bool` and has no
   action sink. Say where the drained `OpenAlert` ids go. Options: a returned `Vec`, or a drain in
   `src/app/mod.rs` next to the `notifier` field at `:171`.
5. NOTE (Db step 4): `position(key: &str)` (`model/chart/context/mod.rs:826`) takes only the key.
   Name where the side, quantity, entry and "both brackets exist" facts come from: a new field on
   `Facts` (:136), filled by the workspace from the paper snapshot.
6. NOTE (Dc step 1): `PositionNotFound` does not exist in `src/model/paper`. The plan already allows
   "the nearest existing error", so this is fine as written.
7. NOTE (C1): the menu opens on a primary click, but the existing context-menu path (`ContextRequest
   { at, time_ms, price, target }`) is built for a right-click. Reuse `ContextRequest` with
   `Target::PlusButton` rather than a new "ChartContext" literal.
