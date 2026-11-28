# TradingView-style alerts pane, Windows alert delivery, chart "+" menu and chart trading

## TL;DR

- **Summary**: Make alerts actually reach the user on Windows (today they cannot: no OS notifier,
  no sound, and the in-app banner is painted into the hidden root viewport), add a TradingView-style
  docked Alerts pane (Alerts | Log) whose rows open and centre the chart, add the price-axis "+"
  quick-action menu, a Settings ▸ Trading page, and TradingView-style paper position/bracket lines
  (label with P&L, close and reverse buttons, right-click menu, drag-to-add TP/SL, cancel).
- **Deliverables**: 12 slices (A1, A2, A3, C1, C2, B1, B2, B3, B4, Da, Db, Dc), each compiling and
  tested alone.
- **Effort**: Large (about 35-45 files touched, 6 new files).
- **Parallel**: pairs in the same wave (A1+A3, A2+C1, C2+B1, B2+Da) are file-disjoint and may go to
  parallel workers, but **only one cargo build at a time** (shared `target/`): workers take turns
  for `cargo test` / `clippy`.
- **Critical path**: A1 → A2 → Da → Db → Dc, with A3 → C1 → C2 → Db; alerts chain A3 → B1 → B2 → B3 → B4.

## Context

### Original request (paraphrased)
1. Alerts pane like TradingView (screenshots 18/19): right-side pane, tabs Alerts | Log, toolbar
   (+, search, sort, •••). ••• menu: Restart all inactive, Pause all, Delete all inactive; SHOW
   ALERTS All / Active only / Inactive only with counts; FILTER Current symbol / Current time
   interval; SHOW BY TYPE Price / Technicals / Watchlist with counts; CUSTOMIZE LIST Name / Message /
   Source icon / Instrument logo / Last triggered; Alerts settings…. Clicking an alert or log entry
   opens that chart; an alert on a drawing centres the drawing.
2. A trend-line alert did not notify the user on Windows while at the computer. Find the causes,
   fix them, add Windows notifications and sound, write a user guide.
3. "+" on the price axis at the crosshair price (screenshot 21): Add alert on SYM at p (Alt+A), Add
   alert on indicator at p, Sell 1K SYM @ p limit (Alt+Shift+S), Buy 1K SYM @ p stop, Add order on SYM
   at p… (Shift+T), Draw horizontal line at p (Alt+H).
4. Trading UI mirroring TradingView: Settings ▸ Trading (22/23), position line with label, close and
   reverse buttons and right-click menu (24), TP/SL handles with tooltips (25/26), drag to create /
   move brackets, cancel button with tooltip (27).

### Rules every slice follows (from AGENTS.md and the guides)
- Read before coding: `AGENTS.md`, `docs/agent-guides/core.md`, `docs/agent-guides/ui-style.md`,
  `docs/agent-guides/charts.md`, `docs/agent-guides/alerts-webhooks.md`, `docs/broker-trading.md`,
  `docs/chart-context-menu.md`, `docs/agent-guides/tabs-state.md`, `docs/agent-guides/storage.md`,
  `docs/keyboard-shortcuts.md`, `docs/chart-navigation.md` (as the slice matches).
- **Never blue**: links gray (`theme::text_secondary()`), no `theme::ACCENT` on new controls; P&L and
  side colours are data (`theme::UP` / `theme::DOWN`). **Flat style**: `kit::card_frame`, hairlines,
  no gradients or shadows except floating menus. Icons bare.
- **Menus**: `kit::menu_row` / `menu_item` / `menu_heading` / `menu_separator` inside
  `kit::menu_popup` or `kit::context_popup` after `kit::menu_scope`; sized with `kit::fitted_menu` /
  `fitted_context_menu` / `menu_fit`; never `set_min_width`. Chart menus reuse
  `model::chart::context::Entry` + `ui::chart::context_menu::show`.
- **Settings pages**: no Save button or footer; switches and pickers save at once, built with
  `page_shell`, `section`, `settings_card::card`.
- **Pure logic in `model/`** (or `trading/` for venue-neutral pure prefs) with unit tests; no egui in
  model. `src/layout_tests.rs` stays green (model imports no I/O/ui/app/workspace; trading imports no
  app/ui/workspace); its debt lists only shrink.
- Frame code never parses JSON or queries SQLite beyond `store::frame_cache` reads; per-frame copies
  of alert data are cached on `AlertPersistenceSnapshot.revision`.
- New persisted fields `#[serde(default)]`; new `setting` keys local-only (nothing added to
  `sync::record::policy`).
- **No broker side doors**: alerts, MCP, Pine never reach a broker. Live orders keep the rules of
  `docs/broker-trading.md` (a market order, an edit and Cancel all always ask).
- Changelog: one `changes/<slug>.md` per user-visible change, lines `new: ...` / `fixed: ...`; look
  in `changes/` first.
- **No commits, no pushes, no PRs** (the user's standing rule).
- Build on Windows (bash): `export PATH="/c/Users/user/.tools/w64devkit/bin:$HOME/.cargo/bin:$PATH"
  RUSTFLAGS="-L native=C:/Users/user/.tools/mingw-shim"`. Never `cargo fmt` on the crate; run
  `rustfmt --edition 2024 <file>` per changed file (confirm the edition in `Cargo.toml`). One cargo
  process at a time.
- Per-slice checks, through a script that prints only summaries and failures:
  `cargo test --locked <filter>`, then `cargo test --locked`, then
  `cargo clippy --all-targets --all-features --locked -- -D warnings`.

### What already exists (file:line)

Alerts and notifications
- `src/service/alert/macos_notifications.rs:37` `default_notifier()` returns `NullNotifier` when
  `is_disabled()` or `!platform::is_bundled()`; `:253-274` the non-macOS platform has
  `is_bundled() -> false` and a no-op `NativeNotifier`. **Windows never gets an OS notification.**
- `notify_async` `:45`; callers `src/app/background.rs:47` (broker notices), `src/app/mcp.rs:251`.
  The notifier is built once at `src/app/mod.rs:305` (and in the agent, `src/host/alert/runtime.rs:184`).
- `src/service/alert/background_service.rs:160`: non-macOS status is `Unavailable`, so
  `src/host/alert/runtime.rs:66 gui_runtime_decision` returns `Foreground`: **the app does evaluate
  alerts on Windows** (lease file `alert_runtime.lock` `runtime.rs:30`; one tick per second `:118`).
- `src/app/alert/mod.rs:131-181 AlertCoordinator::tick` evaluates and feeds `self.banner`;
  `show_banner` `:114` is called only from `src/app/mod.rs:474` (`logic`) and `:487` (root `ui`), and
  `src/app/mod.rs:488-490` hides the root viewport. Tab windows are deferred viewports drawn by
  `src/app/window.rs:86 show_window`, which never draws the banner. **The banner is painted into an
  invisible window on every platform.**
- `src/ui/alert/banner.rs:53 show_price` (gated by `banners_enabled`), 6 s, one slot, close mark.
- `src/model/alert/mod.rs:665 AlertNotificationSettings { delivery_enabled, sound_enabled,
  in_app_banners_enabled, macos_notifications_enabled }`; `src/model/alert/notification.rs:30,35`.
  `sound_enabled` only sets the macOS notification sound: **no alert sound on Windows**.
- `src/service/sound/mod.rs:11 Sound { OrderFilled }`; Windows `PlaySoundW` alias `:53-77`
  (`windows-sys` already in `Cargo.toml:99-100`).
- `src/ui/settings/window.rs:267-334 NotificationSwitch` (macOS row hidden elsewhere), `:771
  notifications_page` (Delivery switches; "Paper trading / Fill sound" card `:794-810`; background
  agent section macOS only `:812`). `platform::has_system_notifications()` = `cfg!(target_os =
  "macos")`. `src/app/window.rs:549` opens the macOS notification pane;
  `src/app/alert/window.rs:260` routes the Alerts window's button to Settings.
- Line alerts: `src/model/alert/mod.rs:121 level_at`, `:129 judging_at`, `:177 LineTarget`
  (`a_time_ms`, `b_time_ms`, prices, `extend_left`, `extend_right`, `drawing_id`); `:230-236` a time
  outside the anchors with no extension gives `None`; `src/model/alert/engine.rs:323-333` then resets
  `previous_value` and skips. **A trend line drawn between two past swings (not extended, the
  default) can never fire once its right anchor is in the past.**
- `src/model/drawings/mod.rs:1603 alert_line()` copies TrendLine/Ray/ExtendedLine with the style's
  extend flags; `src/workspace/chart/context/mod.rs:999 follow_moved_lines` rewrites the alert's
  line from the drawing after a drag (`same_line` `:1026`).
- `src/host/alert/mod.rs:267 evaluate_from_book_with_rates` (quotes from `WatchlistQuoteBook`,
  `received_at_ms = now`), `:325 dispatch_notifications`.

Alerts window and workspace
- Alerts window `src/app/alert/window.rs`, view `src/ui/alert/center.rs` (pure helpers
  `matches_search:121`, `rules_for:137`, `history_for:146`, `last_fired_by_rule:191`, `status:205`,
  `secondary_text:268`, `condition_chip:298`); script rows `src/ui/alert/script_list.rs:15`.
- Tool-rail alert button `src/ui/workspace/tool_sidebar.rs:84,560` -> `WorkspaceAction::OpenAlerts`
  (`src/workspace/mod.rs:85`) -> `AppAction::OpenAlerts` (`src/app/tabs.rs:115`, `src/app/commands.rs:136`).
- Alert data reaches each workspace in `src/app/tabs.rs:91-96` from `env.alert_host`.
- Right docked panels `src/workspace/mod.rs:675-719` (`egui::Panel::right`); per-tab persistence
  `PersistedWorkspace` `src/workspace/mod.rs:124` (pattern: the `copilot` field `:153`).
- `PriceAlert` `src/model/alert/mod.rs:483` has no timeframe. `AlertPersistenceSnapshot.revision`
  is bumped by `src/model/alert/engine.rs:50 touch()`.
- Navigation: `ChartCard::scroll_to_time` / `scroll_to_span` `src/ui/chart/card/bar_marker.rs:70,97`;
  a pending scroll that waits for older pages: `src/workspace/go_to_date/mod.rs:116`.

Chart menu and "+"
- `src/model/chart/context/mod.rs`: `Target:21`, `Facts:136`, `Hint:200`, `Command:208`,
  `suggest_orders:415`, `menu:465`, `background:544` (already builds "Add alert on SYM at p...",
  Sell/Buy limit/stop with `facts.quantity`, "Add order on SYM at p..."; broker `live_items:495`),
  `position:826`. UI `src/ui/chart/context_menu.rs:146 hint_label`, `:154 icon_for`, `:352 show`.
- Crosshair price tag painted at `src/ui/chart/card/crosshair.rs:66-90` (paint only, no hit test).
- `src/ui/shortcut.rs`: `CREATE_ALERT` Alt+A `:521`, `TOOL_HORIZONTAL_LINE` Alt+H `:471`.

Trading
- Paper overlay `src/ui/paper/chart_trading.rs` (`position_pill:112`, `order_pill:143`, `show:220`
  returning `PaperOverlayAction {ClosePosition, ModifyOrder, CancelOrder}` and a `MarkerMenu`), drawn
  from `src/ui/chart/card/live_overlays.rs`; workspace side `src/workspace/trade/paper.rs`.
- Broker lines `src/ui/broker/chart_trading.rs` (working orders only); no brackets, no positions
  (`docs/broker-trading.md:233-235`).
- Paper engine `src/model/paper/engine.rs`: brackets only at entry fill (`create_bracket_children
  :767`, `append_bracket_child:818`), OCO `cancel_oco_counterpart:862`, `rebalance_protection:895`;
  roles `PaperOrderRole::{Entry, TakeProfit, StopLoss}`. Host `src/host/paper/mod.rs`:
  `close_position:440`, `reverse_position:448`, `move_order:349`, `cancel:335`, `announce_fills:223`.
  Integrity allows `parent_order_id: None` (`src/model/paper/integrity.rs:61`).
- Prefs `src/model/paper/prefs.rs` (`PaperPrefs { fill_sound }`, key `paper.prefs`),
  `src/model/broker/prefs.rs` (per broker, key `broker.prefs`), via `src/host/trading/mod.rs:124-141`.
- Settings sections `src/ui/settings/window.rs:32 SettingsSection` (`ALL` of 15, `title`, `tint`,
  `key`, icon `:347`, page dispatch `:460-520`), art `src/ui/settings/art.rs:30`.

### Interview and review
Dispatched planning run, no interview: preferences were resolved with the recommended defaults under
"Open decisions" (each reversible). The ulw-plan skill tool and the Metis agent are not available in
this harness; a self-review for contradictions, missing acceptance criteria and scope creep was done
instead and folded into "Must NOT have" and "Open decisions".

## Open decisions (recommended choice applied; the user may overrule)

1. **Windows notification mechanism**: a notification-area balloon through `Shell_NotifyIconW` with
   `windows-sys` (already a dependency; add features only). Windows 10/11 show it as a toast in
   Action Center, it honours Focus Assist / Do not disturb, needs no AUMID, no installer shortcut and
   no new crate, and its click returns as `NIN_BALLOONUSERCLICK` so it can open the chart. Rejected:
   `tauri-winrt-notification` / `notify-rust` (pull the large `windows` crate and `quick-xml`; an
   unpackaged exe needs a registered AUMID or toasts read "Windows PowerShell"). Cost: a DegenView
   icon in the tray overflow while the app runs.
2. **Trend line past its end**: new `LineTarget.follow_past_end: bool` (serde default `false`),
   judged as extended to the right. The alert sheet sets it `true` by default when the drawing is not
   extended right and shows a switch row "Keep following the line past its end". The drawing is not
   changed.
3. **Banner placement**: every open tab window draws the banner from shared state; its close mark in
   any window dismisses it everywhere; clicking its text opens the alert's chart (B4).
4. **In-app alert sound**: new `Sound::AlertTriggered` (Windows alias `SystemExclamation`; Linux the
   same player path as `OrderFilled` with the freedesktop name `bell`; macOS mapping `"Funk"` exists
   for exhaustiveness but is never played), played once per tick that produced events when
   `delivery_enabled && sound_enabled`, only where the system notification does not carry the sound
   (`!platform::has_system_notifications()`).
5. **Pane vs Alerts window**: keep the window. The tool-rail alert button toggles the docked pane;
   the pane's ••• menu ends with "Open Alerts window…" and "Alerts settings…".
6. **Pane docking**: independent of the watchlist, docked outermost right (shown before
   `show_watchlist_panel`), resizable 280-520, default 320; open state persisted per tab.
7. **Types**: Price = price alerts, Technicals = Pine script alerts. **Watchlist is omitted**
   (DegenView has no watchlist alerts; no placeholder row). "Instrument logo" = `kit::cached_logo`,
   "Source icon" = `kit::source_badge`.
8. **"Current time interval"**: add `PriceAlert.timeframe: Option<String>` (serde default; the
   chart `Timeframe`'s stable key string), set by sheets opened from a chart. Not in the sync
   projection; `None` does not match when the filter is on. Script alerts use their own `timeframe`.
9. **"Add alert on <indicator> at p"**: omitted (alerts are price-only).
10. **"+" order rows and one-click**: paper with One-click trading on (Da): the Sell/Buy limit/stop
    rows of the "+" and right-click menus submit at once with the ticket's default quantity, greyed
    with "Set a default quantity in the order ticket" when there is none; off: they open the ticket
    as today. Broker venue: the "+" menu shows the limit and stop-limit rows of `live_items` at p and
    they always open the ticket.
11. **Trading settings scope**: implemented: Buy/sell buttons, One-click trading (paper), Execution
    sound (the existing paper fill sound), Show only rejection notifications (broker notices),
    Positions and orders, Reverse position button, Trading controls (Visible on mouse over / Always
    visible), Profit and loss value (Positions, Brackets: Money / Ticks / Percent), Extended price
    lines across the entire chart width, Order and position alignment (Left / Center / Right).
    **Omitted, no placeholder rows**: Multiple exit levels, Project order for market orders, Execution
    marks / labels, Orders in snapshots, sound volume and sound choice.
12. **Brokers**: no brackets or position lines (the crate has none). Broker order lines follow
    alignment, extended lines and controls visibility; their menu gains "Trading settings…".
13. **Prefs home**: new `src/trading/prefs.rs` `ChartTradingPrefs` (global, setting key
    `trading.chart`, local-only), via `TradingHub::chart_prefs()` / `set_chart_prefs()`.
    `PaperPrefs.fill_sound` stays (key `paper.prefs`); the Trading page edits it as "Execution sound"
    and the Notifications page loses its "Paper trading" card (one control, one place).

## Work Objectives

### Core objective
A Windows user is reliably told (toast, banner in the visible window, sound) when an alert fires,
including a trend-line alert; the chart gains TradingView's alerts pane, "+" menu and paper trading
line interactions, configured from Settings ▸ Trading.

### Definition of done
- `cargo test --locked` and `cargo clippy --all-targets --all-features --locked -- -D warnings` pass;
  `src/layout_tests.rs` passes with no added debt.
- Every slice's acceptance list passes; the listed gallery pictures were looked at in both themes.

### Must have
- Windows: OS notification on trigger (unless switched off), banner in tab windows, sound.
- A trend-line alert on a non-extended past line fires when the price crosses its continuation.
- The pane with every row of screenshots 18/19 except decisions 7 and 9.
- Pane row, log row, banner and Windows toast clicks open the alert's chart; a line alert's drawing
  is centred.

### Must NOT have
- No new crate for A2 (features of `windows-sys` only); `cargo deny check` stays clean.
- No placeholder UI, no blue, no guessed menu widths, no `egui::Spinner`.
- No live order outside the broker confirmation rules; no bracket UI on broker lines.
- No `CHANGELOG.md` section edits (fragments only). No commits, pushes or PRs.

## Verification Strategy (zero human intervention)
- Unit tests in `model/`, `trading/`, pure `ui` helpers, and workspace rigs (`Rig` in
  `src/workspace/chart/context/tests.rs`).
- Gallery pictures with the existing recipes (`DEGENVIEW_GALLERY_DIR=<scratch> cargo test --lib
  gallery_of_<x> -- --ignored`) for the pane, "+" menu, Trading page, position/bracket lines; the
  builder opens the PNGs and compares with screenshots 18-27.
- Windows notifier: a `#[cfg(windows)] #[ignore]` smoke test that posts one balloon (run once on this
  machine), plus pure tests of text clipping and identifier parsing.

## Execution Strategy

| Wave | Slices | Why this order |
| --- | --- | --- |
| 1 | A1, A3 | file-disjoint |
| 2 | A2, C1 | A2 after A1 (`src/app/window.rs`); C1 after A3 (`src/workspace/chart/context/mod.rs`) |
| 3 | C2, B1 | C2 after C1 (`model/chart/context`, shortcuts); B1 after A3 and C1 |
| 4 | B2, Da | B2 after B1; Da after A2 (`src/ui/settings/window.rs`); disjoint from each other |
| 5 | B3 | after B2 |
| 6 | B4 | after B3, A1, A2 |
| 7 | Db | after Da and C2 (`model/chart/context`) |
| 8 | Dc | after Db (`ui/paper/chart_trading.rs`) |

Dependencies: A1->A2, A3->C1, C1->C2, A3->B1, C1->B1, B1->B2, B2->B3, B3->B4, A1->B4, A2->B4,
A2->Da, Da->Db, C2->Db, Db->Dc. Slice letters keep the request's order (A first, then C, B, D);
waves interleave them only where files allow.

## TODOs

### A1. Banner in the tab windows, in-app alert sound (fixes 2 of the 3 Windows causes)

**Hard part**: moving the banner state from the app thread into the windows' shared env.

What to do
1. Diagnosis record (no code): write in the slice report the causes found in planning:
   (a) `default_notifier()` is `NullNotifier` on Windows; (b) the banner is drawn only in the hidden
   root viewport; (c) no sound off macOS; (d) A3's line-past-end case. Confirm (b) by running
   `run-debug.bat` once with a 0.1% alert on BTCUSDT (Binance): no banner before the fix, a banner
   after it.
2. `src/app/alert/mod.rs`: replace `banner: AlertBannerState` with `banner: SharedBanner` where
   `pub(super) type SharedBanner = Arc<Mutex<AlertBannerState>>`; `tick` writes into it
   (`lock(&self.banner).show_price(...)`); delete `show_banner`; add
   `pub(super) fn banner(&self) -> &SharedBanner`. After a tick with events call
   `self.chime(host.settings())`; also in `dispatch_pine` when `fired` is non-empty.
   `fn chime(&self, settings)` plays `Sound::AlertTriggered` through `SystemSounder` when
   `notification::in_app_sound_due(settings, platform::has_system_notifications())`.
3. `src/app/mod.rs`: remove both `self.alerts.show_banner(...)` calls (`:474`, `:487`); add the
   shared banner to the `WindowEnv` built for tab windows (grep `struct WindowEnv`; field
   `alert_banner: SharedBanner`); when a banner is shown, request a repaint of the tab viewports the
   app already tracks.
4. `src/app/window.rs` `show_window`: after `show_tab`, call
   `crate::ui::alert::banner::show(&ctx, &mut lock(&env.alert_banner), now_ms())` and
   `ctx.request_repaint_after(next_expiry_in)` so it disappears on time in every window.
5. `src/ui/alert/banner.rs`: API unchanged; the `Area` id stays `"alert-banners"` (egui ids are per
   viewport).
6. `src/service/sound/mod.rs`: add `Sound::AlertTriggered`; Windows alias `"SystemExclamation"`;
   Linux as `OrderFilled` with the name `"bell"`; macOS `"Funk"` (never played there).
7. `src/model/alert/notification.rs`: `pub fn in_app_sound_due(settings: &AlertNotificationSettings,
   system_carries_sound: bool) -> bool` = `delivery_enabled && sound_enabled && !system_carries_sound`.

Must NOT do: no banner in the Settings or Alerts windows; no second banner slot; no sound on macOS.

Files: `src/app/alert/mod.rs`, `src/app/mod.rs`, `src/app/window.rs`, `src/service/sound/mod.rs`,
`src/model/alert/notification.rs` (+ `src/app/alert/tests.rs`).

Tests
- `notification.rs`: `the_app_chimes_only_when_delivery_and_sound_are_on_and_the_system_does_not`
  (4 cases).
- `src/app/alert/tests.rs`: an event from `tick` lands in the shared banner (`price()` is `Some` with
  the event id) when banners are enabled, and not with `in_app_banners_enabled = false`.

Docs: `docs/agent-guides/alerts-webhooks.md`, replace "`ui::alert::banner` shows over every
workspace" with "drawn by every tab window from the shared `WindowEnv::alert_banner`, never by the
hidden root viewport". Changelog `changes/alert-banner-visible.md`:
`fixed: Price alert banners show in the chart window, with a sound on Windows and Linux.`

Acceptance: tests pass; in `run-debug.bat` the banner shows in the tab window and the Windows
exclamation sound plays when the alert fires; clippy clean.
Parallel: wave 1 with A3. Blocks A2 (both edit `src/app/window.rs`) and B4.

### A2. Windows notifications and the user guide

**Hard part**: a Win32 notification-area icon on its own message thread, without a new crate.

What to do
1. `Cargo.toml:100`: add `windows-sys` features `"Win32_UI_Shell"`, `"Win32_UI_WindowsAndMessaging"`,
   `"Win32_System_LibraryLoader"` (list kept sorted). Run `cargo deny check` if installed;
   `Cargo.lock` must not gain a package.
2. New `src/service/alert/windows_notifications.rs` (`#[cfg(windows)]`, declared in
   `src/service/alert/mod.rs`):
   - `pub struct WindowsNotifier` holding an `mpsc::Sender<Request>`, the window handle and the
     thread's `JoinHandle`.
   - `WindowsNotifier::start() -> Result<Self, String>` spawns thread `degenview-notify`: registers
     window class `DegenViewNotify`, creates a window that is never shown, adds the icon with
     `Shell_NotifyIconW(NIM_ADD)` (`uID = 1`, flags `NIF_MESSAGE | NIF_ICON | NIF_TIP`,
     `uCallbackMessage = WM_APP + 2`, tip "DegenView"), icon = the exe's icon resource loaded with
     `LoadImageW` from `GetModuleHandleW(null)` (check the resource id `build.rs` gives via
     `winresource::set_icon`; fall back to the stock application icon), then `NIM_SETVERSION` with
     `NOTIFYICON_VERSION_4`. It re-adds the icon on the registered `TaskbarCreated` message (Explorer
     restart). The window handle comes back over a channel; any failed step returns the OS error text.
   - `deliver` sends the title and body with a reply channel, then `PostMessageW(WM_APP + 1)`; the
     thread runs `NIM_MODIFY` with `NIF_INFO`, title `clip_utf16(title, 63)`, body
     `clip_utf16(body, 255)`, flags `NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND` (A1 plays the sound)
     and replies with the result; `deliver` waits up to 2 seconds (`recv_timeout`), else returns
     `Err("Windows did not answer")`.
   - `permission()` returns the "allowed" variant of `AlertNotificationPermission` once the icon was
     added.
   - `Drop` posts `WM_CLOSE`; the thread removes the icon (`NIM_DELETE`), destroys the window, quits
     its loop; `Drop` joins it.
   - Pure `pub(crate) fn clip_utf16(text: &str, max_units: usize) -> Vec<u16>`: whole characters,
     ends with an ellipsis when cut, NUL-terminated, at most `max_units + 1` units.
3. `src/service/alert/macos_notifications.rs` `default_notifier()`: on Windows, unless
   `is_disabled()`, return `WindowsNotifier::start()`, or `NullNotifier` when it fails (report the
   failure once the way neighbouring services do). The macOS path is unchanged; no module rename.
4. `src/platform` (grep `has_system_notifications`): add `pub const fn has_os_notifications() -> bool`
   = `cfg!(any(target_os = "macos", windows))`. `src/ui/settings/window.rs`:
   `NotificationSwitch::available()` uses it; on Windows the switch title is "Windows Notifications"
   with hint "Show alerts in the Windows notification area and Action Center." (macOS text
   unchanged). On Windows add a section "Windows" after Delivery with one `settings_card::card`:
   title "Windows notification settings", hint "Banners, sounds and Do not disturb are set in
   Windows.", trailing `kit::push_button` "Open" pushing `SettingsAction::OpenNotificationSettings`.
5. `src/app/window.rs:549`: on Windows `OpenNotificationSettings` opens `ms-settings:notifications`
   through the app's existing URL/shell opener (grep `open_url` or `ShellExecute` under `src/platform`
   and `src/service/system`); macOS unchanged.
6. User guide: new `docs/alerts-on-windows.md` with the text of "Windows user guide" at the end of
   this plan, linked from `docs/agent-guides/alerts-webhooks.md` and from "Deeper references" in
   `AGENTS.md`.

Must NOT do: no new crate, no AUMID registry writes, no background agent on Windows, no balloon sound.

Files: `Cargo.toml`, `src/service/alert/mod.rs`, `src/service/alert/windows_notifications.rs` (new),
`src/service/alert/macos_notifications.rs`, one `src/platform` file, `src/ui/settings/window.rs`,
`src/app/window.rs`, docs.

Tests
- `clip_utf16`: short text unchanged plus NUL; a 300-character body cut to 255 units ending in the
  ellipsis; a surrogate pair at the cut is not split.
- `#[cfg(windows)] #[ignore] fn posts_one_balloon()`: start, deliver "DegenView test", expect `Ok`.
  Run once with `cargo test --locked --lib posts_one_balloon -- --ignored` and see the toast.
- The existing `under_test_the_default_notifier_posts_nothing` still passes.

Changelog `changes/windows-alert-notifications.md`:
`new: Price and script alerts show a Windows notification, kept in Action Center.`
Acceptance: the smoke test shows a toast; an alert firing in `run-debug.bat` shows "SYM price alert"
/ "Reached p"; Settings ▸ Notifications on Windows shows the switch and "Open" opens Windows settings.
Parallel: wave 2 with C1 (disjoint files). Needs A1. Blocks B4 and Da.

### A3. Trend-line alerts keep watching past the line's end

**Hard part**: keeping the new flag through the drawing-follow rewrite without extra saves.

What to do
1. `src/model/alert/mod.rs` `LineTarget` (`:177`): add `#[serde(default)] pub follow_past_end: bool`;
   `LineTarget::new` sets `false`. In the reach test (`:230-236`) a time after the last anchor counts
   as reached when `self.extend_right || self.follow_past_end`. `same_line` ignores the flag (it
   compares geometry with the drawing). Doc comment on the field says both.
2. The line-alert draft (grep `CrossesLineAbove` in `src/model/alert/draft/mod.rs`): a draft made from
   a drawing line whose `extend_right` is false starts with `follow_past_end = true`; add
   `set_follow_past_end(&mut self, bool)` and `follow_past_end(&self) -> Option<bool>` (`None` for
   other conditions).
3. `src/ui/alert/editor.rs`: for a line alert whose line is not extended right, a switch row "Keep
   following the line past its end" with caption "Off: the alert stops where the line ends.", under
   the condition row, in the neighbouring rows' card style.
4. `src/workspace/chart/context/mod.rs` `follow_moved_lines` (`:1035`): build the new condition from
   `LineTarget { follow_past_end: line.follow_past_end, ..current }`, so a drag keeps the choice.
5. MCP unchanged (line alerts list with no target; the flag is not exposed).

Files: `src/model/alert/mod.rs`, `src/model/alert/draft/mod.rs` (+ `draft/tests.rs`),
`src/ui/alert/editor.rs`, `src/workspace/chart/context/mod.rs` (+ its `tests.rs`),
`src/model/alert/engine.rs` (tests only).

Tests
- `engine.rs` `a_line_that_ended_fires_on_its_continuation_when_following`: anchors (T-3h, 100) and
  (T-1h, 110), not extended, `follow_past_end = true` (projected level at T = 115); quotes at T of 114
  then 116 with `CrossesLineAbove` give one event with `target` 115 (to the line's slope precision).
  Same setup with `false` gives none.
- `mod.rs`: `level_at` after the end is `Some` when following and `None` when not; JSON without the
  field decodes to `false`.
- `draft/tests.rs`: a draft from a non-extended line has `follow_past_end() == Some(true)`, from an
  extended-right line `Some(false)`.
- `src/workspace/chart/context/tests.rs`: after the drawing moves, the `MoveAlert` action keeps
  `follow_past_end == true`.

Docs: `docs/agent-guides/alerts-webhooks.md` sloped-line bullet gains "`follow_past_end` judges the
line as extended right (on by default for a line that is not); `same_line` ignores it and the follow
rewrite keeps it." Changelog `changes/line-alert-past-end.md`: `fixed: An alert on a trend line that
ends in the past fires when the price crosses the line's continuation.`
Acceptance: tests pass; in `run-debug.bat` an alert on a past, non-extended trend line drawn through
the current price fires.
Parallel: wave 1 with A1. Blocks C1 and B1.

### C1. The "+" button on the price axis and its menu

**Hard part**: a clickable button on the crosshair line that wins over the plot's pan and drawing
gestures.

What to do
1. `src/model/chart/context/mod.rs`:
   - `Target::PlusButton` (new variant) and `menu()` maps it to new `fn plus(context, facts)`.
   - Extract from `background` (`:544-640`) three builders used by both menus, so the words never
     differ: `fn alert_item(context, facts) -> Option<Item>`, `fn order_items(context, facts) ->
     Vec<Item>` (paper quick orders + "Add order…" or, with `facts.live`, the broker rows), and keep
     `background` calling them in the same order (its tests must not change).
   - `plus` = groups: `[alert_item]`, `[order rows]` where for the broker venue only the limit and
     stop-limit rows of `live_items` are kept (no market rows: the "+" is about a price), and
     `[Item::new(Command::DrawHorizontalLine, "Draw horizontal line at {p}")]` (disabled with
     `NO_PRICE` / `IN_REPLAY` like the alert item). Empty groups drop out (`grouped`).
   - `Command::DrawHorizontalLine` (new). `Live` / `check` need nothing new (the chart must exist).
2. `src/ui/chart/card/crosshair.rs` (`:66-90`): when the crosshair belongs to this chart, is not
   frozen, `caps.axis_tags`, no drawing tool armed and no gesture in progress, paint the button: a
   bare `Icon::Plus` 14 px centred 12 px left of `plot.right()` on the crosshair y, in
   `theme::text_secondary()`, `theme::text_primary()` plus the `kit::hover_button` hover fill when
   hovered. Expose its rect for the frame (`CrosshairInfo` or the card's per-frame state; follow how
   the price tag rect is used).
3. The card's input (grep where `Target::PriceAxis` is built, likely `src/ui/chart/card/context.rs`
   or `src/ui/chart/card/mod.rs`): `ui.interact(rect, id, Sense::click())` registered before the
   plot's drag sense; a primary click opens the chart menu exactly like a right-click does, with
   `ChartContext { target: Target::PlusButton, price: Some(crosshair.price), time_ms: <crosshair
   time> }`, anchored at the button's bottom-left (`context_menu::menu_origin`). Pressing the button
   never starts a pan, a drawing or a selection; the crosshair freezes at that price while the menu
   is open (reuse the right-click freeze).
4. `src/workspace/chart/context/mod.rs` command dispatch: `Command::DrawHorizontalLine` adds a
   horizontal-line drawing at the snapshot's price on that chart with the default style, as one undo
   step, through the same path the Horizontal Line tool's click uses (grep the tool's creation of
   `Geometry::HorizontalLine`). `AddAlert` / `QuickOrder` / `AddOrder` / `LiveOrder` reuse the
   existing handlers unchanged.
5. `src/ui/chart/context_menu.rs` `icon_for`: `DrawHorizontalLine` → the horizontal-line tool's icon
   (as the tool rail uses).

Must NOT do: no indicator-alert row (decision 9); no market-order rows in the "+" menu; nothing
submitted by the menu in this slice (one-click arrives in Db).

Files: `src/model/chart/context/mod.rs` (+ `tests.rs`), `src/ui/chart/card/crosshair.rs`, the card
input file from step 3, `src/ui/chart/context_menu.rs`, `src/workspace/chart/context/mod.rs` (+ tests).

Tests
- `model/chart/context/tests.rs`: plus menu labels for a paper chart above the market (`Add alert on
  BTCUSD at 118,151…`, `Sell … @ 118,151 limit`, `Buy … @ 118,151 stop`, `Add order on BTCUSD at
  118,151…`, `Draw horizontal line at 118,151`) and below the market (Buy limit / Sell stop); a
  broker chart shows the two limit and two stop-limit rows and no market rows; in replay the alert
  and line rows are greyed with `IN_REPLAY`; `background` labels unchanged (existing tests).
- `workspace/chart/context/tests.rs`: `DrawHorizontalLine` adds exactly one horizontal line at the
  price and one undo step.
- `menu_widths_fit_their_rows`-style test for the plus menu with the longest broker label.
- Gallery: extend the chart context-menu gallery (grep `gallery_of_` in `src/ui/chart`) with the
  plus menu; look at it in both themes.

Docs: `docs/chart-context-menu.md` new section "The + button" (rows, when greyed, venue rules) and a
row in "What opens, and where". Changelog `changes/price-axis-plus-menu.md`:
`new: A + button at the crosshair price adds an alert, an order or a horizontal line there.`
Acceptance: tests pass; in the app the button follows the crosshair, a click opens the menu without
panning, each row does what it says.
Parallel: wave 2 with A2. Needs A3. Blocks C2, B1.

### C2. Shortcuts and hints for the "+" menu

What to do
1. `src/ui/shortcut.rs`: `SELL_AT_CURSOR` Alt+Shift+S and `BUY_AT_CURSOR` Alt+Shift+B (TradingView's;
   same chord on Mac and others, like `TOOL_RECTANGLE`). Add both to the F1 sheet table the file
   already feeds (follow `CREATE_ALERT`). Shift+T is **not** bound: a shifted letter on the chart
   starts type-to-search (`docs/keyboard-shortcuts.md` "Typing on the chart"), so "Add order…" shows
   no hint.
2. `src/model/chart/context/mod.rs` `Hint`: add `CreateAlert`, `SellAtCursor`, `BuyAtCursor`,
   `HorizontalLine`; `alert_item` gets `CreateAlert`; the quick-order sell row `SellAtCursor`, buy row
   `BuyAtCursor` (paper only; broker rows get none); the line row `HorizontalLine`.
   `src/ui/chart/context_menu.rs` `hint_label` maps them to `shortcut::CREATE_ALERT`,
   `SELL_AT_CURSOR`, `BUY_AT_CURSOR`, `TOOL_HORIZONTAL_LINE`.
3. Workspace keyboard (grep `CREATE_ALERT.consume` in `src/workspace/input.rs` or neighbours): on the
   focused chart with a live crosshair price on it, Alt+Shift+S / Alt+Shift+B run the same
   `Command::QuickOrder` the menu's sell / buy row would (the rows' enabled rules apply; a greyed row
   does nothing and says why with `announce`). Without a crosshair on that chart they do nothing.

Files: `src/ui/shortcut.rs`, `src/model/chart/context/mod.rs`, `src/ui/chart/context_menu.rs`,
the workspace input file.
Tests: shortcut table has no duplicate chord (existing conflict test, else add one over the new
constants); hint mapping test; workspace test that Alt+Shift+S with a crosshair above the market
opens the sell-limit ticket.
Docs: `docs/keyboard-shortcuts.md` Chart table rows; no changelog (part of C1's fragment).
Acceptance: hints show right-aligned in both menus; the chords work; F1 lists them.
Parallel: wave 3 with B1. Needs C1. Blocks Db.

### B1. Alerts pane model: rows, filters, counts, sorting, bulk actions, prefs

**Hard part**: one pure function set that the view, the counts and the bulk actions all share.

What to do
1. `src/model/alert/mod.rs` `PriceAlert`: add `#[serde(default)] pub timeframe: Option<String>`
   (decision 8). Leave the `sync::record` alert projection and MCP unchanged; make sure the
   projection does not copy the field (grep the projection; if it serialises the whole struct, strip
   the field there; test that a projected alert has no `timeframe`).
2. `src/workspace/alerts.rs`: sheets opened from a chart (`AlertRequest`, `:25 market`, `:52 request`)
   carry the chart's timeframe into the saved alert, as the stable string layouts persist (see
   `src/model/market/timeframe/mod.rs`).
3. New `src/model/alert/pane.rs` (declared in `src/model/alert/mod.rs`):
   - `pub enum ShowAlerts { All, Active, Inactive }` (Inactive = Paused or Triggered; Unsupported
     counts in All only).
   - `pub struct PaneTypes { pub price: bool, pub technicals: bool }`: both false means no type
     filter (TradingView: an unchecked list shows everything).
   - `pub struct PaneColumns` with bools `name, message, source_icon, logo, last_triggered`, all true.
   - `pub enum PaneSort { Newest, Symbol, LastTriggered }` (default Newest).
   - `pub struct AlertPanePrefs { show, current_symbol, current_interval, types, columns, sort }`,
     `#[serde(default)]`, `pub const KEY: &str = "alerts.pane"` (global, local-only).
   - `pub struct PaneFocus` (borrowed): the focused chart's market (`Option` of `InstrumentId`), its
     Pine symbol key and its timeframe string.
   - `pub enum PaneRow { Price(AlertId), Script(u64) }`.
   - `pub fn rows(alerts, scripts: &[PineAlertSubscription], last_fired: &HashMap of AlertId to i64,
     prefs, focus, search) -> Vec of PaneRow`. Search uses `ui::alert::center::matches_search`'s rule:
     move that fn into `pane.rs` and make `center.rs` call it (no copy).
   - `pub struct PaneCounts { all, active, inactive, price_shown, price_total, technicals_shown,
     technicals_total }` from `pub fn counts(...)` with the same inputs. The All / Active / Inactive
     numbers ignore the SHOW choice itself (as TradingView); the "shown" numbers apply every filter.
   - `pub fn log_rows(history, alerts, prefs, focus, search) -> Vec of event ids`, newest first, same
     symbol and interval filters.
   - Bulk lists: `restartable(alerts)` (Paused and Triggered, not muted), `pausable(alerts)` (Active),
     `deletable_inactive(alerts)`; the same three over script subscriptions by `PineAlertState`.
4. Store: read `alerts.pane` through a new `store::frame_cache` accessor `alert_pane_prefs_cached`
   (pattern `pinned_timeframes_cached`); write with `set_setting`.

Files: `src/model/alert/mod.rs`, `src/model/alert/pane.rs` (new; tests inline or `pane/` dir if it
grows past ~400 lines), `src/workspace/alerts.rs`, `src/ui/alert/center.rs` (call the moved fn), the
`store::frame_cache` file.

Tests (pane): each filter alone and combined (current symbol with no focus shows nothing); counts on a
fixture of 3 active, 1 paused, 2 triggered price alerts and 2 script alerts; the three sorts; log rows
newest first and filtered; bulk lists; prefs `{}` decodes to defaults; an alert JSON without
`timeframe` decodes.
Docs: `docs/agent-guides/alerts-webhooks.md` new bullet "Alerts pane: pure rules in
`model::alert::pane`, prefs `alerts.pane` (local)". No changelog (B2 carries it).
Acceptance: tests and layout tests pass.
Parallel: wave 3 with C2. Needs A3 and C1. Blocks B2.

### B2. Alerts pane view and docking

**Hard part**: the dense TradingView pane within the flat style rules, fed per frame without copying
the history every frame.

What to do
1. New `src/ui/alert/pane.rs`, a view `pub fn show(ui, state: &mut AlertPaneState, input:
   &AlertPaneInput) -> Vec of AlertPaneAction`:
   - Header: outlined segmented control (`kit::outline` look, `TALL_HEIGHT`) "Alerts" | "Log", full
     width, 8 px margins.
   - Toolbar row (28 px): bare `Icon::Plus` "Create alert" (tooltip with the `shortcut::CREATE_ALERT`
     label); right-aligned search (toggles a `kit::search_field` row under the toolbar; Escape closes
     it), sort menu (`kit::fitted_menu`: Newest first, Symbol, Last triggered; current one marked),
     ••• menu (`kit::fitted_menu`): "Restart all inactive" (play icon), "Pause all" (pause icon),
     "Delete all inactive" (destructive, asks `kit::confirm` "Delete N inactive alerts?"), each greyed
     when its list is empty; separator; `menu_heading` "SHOW ALERTS" with radio rows All / Active
     only / Inactive only and counts right-aligned (`kit::digits`); heading "FILTER ALERTS" with check
     rows Current symbol, Current time interval; heading "SHOW ALERTS BY TYPE" with Price
     `shown/total`, Technicals `shown/total`; heading "CUSTOMIZE LIST" with Name, Message, Source
     icon, Instrument logo, Last triggered; separator; "Open Alerts window…"; "Alerts settings…".
     Toggles keep the menu open; actions close it. Each pref change emits `SetPrefs(AlertPanePrefs)`.
   - Alerts list (scrolling, `kit::scroll::keep_bars_visible` and `Beyond` fades): one 44 px row per
     `PaneRow`: optional logo 20 px (`kit::cached_logo`); name line "SYM, 1h" (timeframe when known)
     in `text_primary`; condition from `center::condition_chip`, "Crossing line" for line alerts, in
     `text_secondary`; optional message (note) line; optional source badge; optional last-triggered
     relative time at the right (`kit::time_text::relative_time`); `kit::status_badge` only for Paused
     and Triggered. Hover: faint tint and bare icon buttons pause/resume, edit, delete at the right.
     The alert last opened uses `selected_tint`. Click emits `Open(row)`; right-click opens a
     `kit::context_popup` with Edit…, Pause or Resume, Delete.
   - Log list: rows "SYM crossed p" (wording of `notification::price_alert_body`) and the time; click
     emits `OpenEvent(event_id)`. Script fires are not stored, so not listed.
   - Empty states (`kit::empty_state`): "No alerts yet" / "Add one with + or Alt+A on a chart.";
     filtered: "No alerts match these filters." with a gray underlined "Clear filters" link; empty log:
     "Nothing has triggered yet."
2. New `src/workspace/alerts_pane.rs`: `pub(super) struct AlertsPane { open, state, feed,
   pending_open }` and `show_alerts_pane(&mut self, ui, ctx) -> Vec of WorkspaceAction`, docking
   `egui::Panel::right(("alerts_pane", self.id))`, resizable, min 280, default 320, max 520,
   `theme::chrome()` fill, zero margin (same frame as the object tree panel). Action mapping: SetPrefs
   → new `WorkspaceAction::SetAlertPanePrefs`; pause/resume → existing `SetAlertState`; delete →
   `DeleteAlert`; edit → the existing sheet (`workspace/alerts.rs edit`); create → the alert sheet on
   the focused chart at its last price; bulk → new `WorkspaceAction::AlertsBulk { ids, change }` (the
   app applies one host command per id); script pause / re-arm / delete → new actions routed to the
   same app handlers as `AlertCenterAction::{PauseScript, RearmScript, DeleteScript}`; "Open Alerts
   window…" → `OpenAlerts`; "Alerts settings…" → new `OpenNotificationSettings` (Settings ▸
   Notifications). `Open` / `OpenEvent` select the row and are kept in `pending_open` for B3.
3. `src/workspace/mod.rs`: field `alerts_pane`; call `show_alerts_pane` just before
   `show_watchlist_panel` (`:675`); `PersistedWorkspace.alerts_pane: bool` with
   `#[serde(default, skip_serializing_if = "std::ops::Not::not")]`, restored on load.
4. `src/app/tabs.rs` `show_tab`: only while the pane is open, `workspace.set_alert_feed(...)` with the
   alerts, history, script subscriptions and muted ids; the workspace replaces its copy only when
   `host.snapshot().revision` or the subscriptions' change stamp moved (no per-frame clone). Script
   subscriptions from `store::frame_cache::pine_subscriptions_cached` (add `store: SharedStore` to
   `WindowEnv` if it is not reachable another way). Map the new `WorkspaceAction`s to `AppAction`s
   and handle them in `src/app/commands.rs` with the host calls `src/app/alert/window.rs` uses.
5. `src/ui/workspace/tool_sidebar.rs` and `src/workspace/drawing/tool_rail.rs`: the alert button
   toggles the pane (shown active while open) instead of opening the window; tooltip "Alerts".

Files: `src/ui/alert/pane.rs` (new), `src/ui/alert/mod.rs`, `src/workspace/alerts_pane.rs` (new),
`src/workspace/mod.rs`, `src/app/tabs.rs`, `src/app/commands.rs`, `src/app/window.rs` (WindowEnv field
only), `src/ui/workspace/tool_sidebar.rs`, `src/workspace/drawing/tool_rail.rs`. This is the largest
slice: do the view and docking first (compiles with an empty feed), then the app wiring.

Tests: workspace rig: the rail button opens and closes the pane, and the flag survives a
`PersistedWorkspace` round trip; "Pause all" yields one `SetAlertState` per active alert; the feed is
not replaced when the revision is unchanged; menu-width tests for the ••• and sort menus; gallery
`gallery_of_the_alerts_pane` (empty, full list with all columns, filtered empty, Log, ••• open) in
both themes, compared with screenshots 18/19.
Docs: `docs/agent-guides/alerts-webhooks.md` pane bullet (ownership, the feed's change signal);
`docs/agent-guides/tabs-state.md` the persisted `alerts_pane` flag. Changelog `changes/alerts-pane.md`:
`new: An Alerts pane beside the chart lists alerts and what triggered, with filters, sorting and bulk
actions.`
Acceptance: the pane matches the screenshots within the decisions; every menu row works.
Parallel: wave 4 with Da (disjoint files). Needs B1. Blocks B3.

### B3. Open the alert's chart and centre the alert (pane rows and log rows)

**Hard part**: switching market (and maybe timeframe) and centring only after the new candles exist.

What to do
1. `src/model/alert/pane.rs`: `pub struct AlertTarget { market: InstrumentId, timeframe: Option of
   String, focus: Focus }` with `pub enum Focus { Line(LineTarget), Level(f64), Event { at_ms: i64,
   price: f64 } }`, and `pub fn target_of(alert, event: Option of &AlertTriggerEvent, now_ms) ->
   AlertTarget`: an event gives `Event` (its time and `target`); a line alert gives `Line`, its
   right end clamped to `now_ms` when `follow_past_end` or `extend_right` (so the view shows where it
   is judged now); a level alert gives `Level`. Script alerts: market from the subscription's symbol
   key and source, timeframe from it, `Level` none: use `Focus::Event` with the newest bar time and
   no price framing (add `price: Option` if cleaner; decide in code, test both).
2. `src/workspace/alerts_pane.rs` `open_target(target)`, TradingView's behaviour: a chart of this
   workspace already showing the market gets focus; otherwise the focused chart switches to the market
   through the symbol picker's apply path (grep `workspace/chart/symbol_picker.rs`); when
   `target.timeframe` is `Some` and differs from the workspace timeframe, switch the timeframe through
   the toolbar's path. Then store `pending_centre = (chart_id, focus, started)`; each frame (call
   beside `advance_go_to_date` in `workspace/mod.rs`) once the chart shows that market with candles:
   - `Line`: `chart.scroll_to_span(min_time, max_time, candles)` then `frame_prices(lo, hi)`.
   - `Level`: keep the newest bars (`reset_view_keeping_zoom` as a market change does) and
     `frame_prices(level, level)`.
   - `Event`: `scroll_to_time(at_ms)` (it marks the bar) and `frame_prices(price, price)`.
   After 10 s without candles: drop it and `say("The chart has no bars to show this alert.", true)`.
3. `src/ui/chart/card/bar_marker.rs`: `pub fn frame_prices(&mut self, lo: f64, hi: f64)`: when
   `[lo, hi]` lies inside the displayed range nothing changes; otherwise set a manual vertical range
   centred on `(lo + hi) / 2` with span `max(current span, (hi - lo) * 1.25)` through
   `VerticalViewport` (log scale: in log space, refuse non-positive), so autoscale is off exactly as
   after a vertical pan (`docs/chart-navigation.md` Price range).
4. Pane `Open(row)` / `OpenEvent(id)` call `open_target` with the alert and event from the feed.

Files: `src/model/alert/pane.rs`, `src/workspace/alerts_pane.rs`, `src/workspace/mod.rs` (one call),
`src/ui/chart/card/bar_marker.rs`, plus the symbol-change call site if it needs a `pub(super)`.
Tests: `target_of` for each kind; `frame_prices` keeps a range that already contains the span and
recentres one that does not (linear and log); workspace rig: opening an ETH alert on a BTC chart
switches the focused chart to ETH and, once candles arrive, the line's time span is in view and its
prices inside the vertical range; an alert whose market is already on a second chart focuses that
chart instead.
Docs: `docs/chart-navigation.md` new "Showing an alert" section; no changelog (B2's covers it).
Acceptance: clicking pane and log rows opens and centres as described.
Parallel: wave 5. Needs B2. Blocks B4.

### B4. Banner and Windows toast clicks open the chart

What to do
1. `src/ui/alert/banner.rs`: `Banner` gets `alert_id: AlertId`; the capsule's text is clickable
   (pointer cursor); `show` returns `BannerOutcome { dismissed: bool, opened: Option of AlertId }`.
2. `src/app/window.rs` `show_window`: an `opened` id pushes `AppAction::OpenAlert(alert_id)` to
   `env.app_actions` and dismisses the banner.
3. `src/service/alert/macos_notifications.rs` trait `Notifier`: `fn take_clicked(&self) -> Vec of
   String` (default empty). `src/service/alert/windows_notifications.rs`: the window procedure
   handles the callback message with `LOWORD(lParam) == NIN_BALLOONUSERCLICK`, pushing the identifier
   of the balloon last shown into a shared list and waking the app (an `Arc` repaint callback passed
   to `start`); `take_clicked` drains it. macOS keeps its current `did_receive` (it already brings the
   app forward); no change there.
4. `src/model/alert/notification.rs` `price_alert_content`: `user_info` carries `("alertId", id)`
   (check it is not already there); the Windows notifier keeps the shown content's alert id, and
   `take_clicked` returns those ids. Script alert notifications carry no alert id and open nothing.
5. `src/app/alert/mod.rs` `tick`: drain `notifier.take_clicked()` into `AppAction::OpenAlert`.
   `src/app/commands.rs`: `OpenAlert(id)` looks the alert up in the host; picks the focused chart
   tab, else the most recent chart tab, else opens a chart tab for the market (the
   `OpenWatchlistInNewTab` path); raises its window (`raise_viewport`, `ViewportCommand::Focus`) and
   calls the workspace's `open_target` (B3; make it `pub(crate)` through a `ChartWorkspace` method).
   A deleted alert does nothing.

Files: `src/ui/alert/banner.rs`, `src/app/window.rs`, `src/service/alert/macos_notifications.rs`,
`src/service/alert/windows_notifications.rs`, `src/model/alert/notification.rs`, `src/app/alert/mod.rs`,
`src/app/commands.rs` (+ `src/app/mod.rs` for the `AppAction` variant).
Tests: banner outcome on a click; `price_alert_content` has the alert id; `OpenAlert` of an unknown id
is a no-op; app-level test with a fake notifier whose `take_clicked` returns an id produces one
`OpenAlert`.
Docs: `docs/alerts-on-windows.md` "Clicking a notification opens the chart". Changelog: extend
`changes/windows-alert-notifications.md` line with ", and clicking it opens the chart" (same change,
one line).
Acceptance: clicking a banner or a Windows toast opens and centres the alert's chart.
Parallel: wave 6 (alone). Needs B3, A1, A2.

### Da. Settings ▸ Trading page and its prefs

**Hard part**: one prefs value shared by paper and broker paths without duplicating existing prefs.

What to do
1. New `src/trading/prefs.rs` (declared in `src/trading/mod.rs`), pure, `#[serde(default)]`:
   `pub struct ChartTradingPrefs` with defaults buy_sell_buttons true, one_click false,
   rejections_only false, positions_and_orders true, reverse_button true, controls OnHover,
   pnl_positions Some(Money), pnl_brackets Some(Money), extended_lines true, alignment Right;
   `enum ControlsVisibility { OnHover, Always }`, `enum PnlMode { Money, Ticks, Percent }` (`None`
   hides that value; the master "Profit and loss value" switch shows on when either is `Some`),
   `enum Alignment { Left, Center, Right }`; `pub const KEY: &str = "trading.chart"`; picker labels
   via `fn title(self)`.
2. `src/host/trading/mod.rs`: load at start; `chart_prefs()` and `set_chart_prefs(store, prefs)`
   (pattern `paper_prefs` `:136-141`).
3. New `src/ui/settings/trading.rs` (`page_shell` "Trading", description "How orders and positions
   behave and look on charts."), `settings_card::card` rows. GENERAL: Buy/sell buttons ("Shows SELL
   and BUY buttons on the chart."); One-click trading ("Paper trading: place, change and cancel
   orders from the chart without the ticket. Live orders follow each broker's confirmation
   settings."); Execution sound (edits `PaperPrefs.fill_sound`: "Plays a sound when a paper order
   fills."); Show only rejection notifications ("Live trading notices: only orders a broker
   rejected."). APPEARANCE: Positions and orders, with indented Reverse position button and Trading
   controls (`kit::menu_picker` Visible on mouse over / Always visible); Profit and loss value with
   Positions and Brackets rows, each a check plus a `menu_picker` Money / Ticks / Percent; Extended
   price lines across the entire chart width; Order and position alignment (`menu_picker` Left /
   Center / Right). Dependent rows dim (`kit::dimmed`) while their parent is off. Each change pushes
   `SettingsAction::SetChartTradingPrefs(prefs)` at once.
4. `src/ui/settings/window.rs`: `SettingsSection::Trading` after `Brokers` (`ALL` becomes 16; title
   "Trading", key "trading", the chart-trading icon the paper panel uses, tint rgb(255, 149, 0)),
   dispatch to the page; remove the "Paper trading" card from `notifications_page` (`:794-810`).
   `src/ui/settings/art.rs`: a `trading()` picture made like `brokers()`.
5. `src/host/settings/mod.rs` (pattern `:297`): handle `SetChartTradingPrefs` through the hub; keep
   `SetPaperPrefs` for the Execution sound row.
6. `src/app/background.rs` `tick_broker_notices`: with `rejections_only`, skip notices that are not
   rejections (decide on the notice's enum variant, never on its text).

Files: `src/trading/prefs.rs` (new), `src/trading/mod.rs`, `src/host/trading/mod.rs`,
`src/ui/settings/trading.rs` (new), `src/ui/settings/mod.rs`, `src/ui/settings/window.rs`,
`src/ui/settings/art.rs`, `src/host/settings/mod.rs`, `src/app/background.rs`.
Tests: defaults, `{}` decode, round trip; the rejections-only filter on a fixture of notices; Settings
gallery for the page in both themes at default and narrowest window; the Notifications page no longer
shows "Fill sound".
Docs: `docs/broker-trading.md` new section "Settings ▸ Trading" (which rows apply to paper and which
to live; one-click never skips a broker's confirmation). Changelog `changes/trading-settings.md`:
`new: Settings ▸ Trading gathers chart trading choices: buy and sell buttons, one-click paper
trading, P&L display, line alignment and more.`
Acceptance: the page matches its Settings neighbours, saves as changed and survives a restart.
Parallel: wave 4 with B2 (disjoint). Needs A2. Blocks Db.

### Db. Position line, its controls and its menu (paper); prefs applied on charts

**Hard part**: the label with hover-only controls that stay clickable and never fight the plot's
gestures.

What to do
1. Pure, new `src/model/paper/display.rs`: `pnl_text(mode, pnl_money, entry, price, signed_qty,
   tick, currency)` returning the label text: Money like `+4.00 USD`, Ticks like `+12 ticks`,
   Percent like `+0.06%`; the sign always shown; zero as `0.00 USD`. And `label_x(alignment,
   plot_left, plot_right, width)`: Left = left + 8, Center = middle, Right = right - width - 8.
2. `src/ui/paper/chart_trading.rs` positions: the TradingView label: close mark, reverse button, then
   `qty | pnl`, outlined in the side colour (`theme::UP` long, `theme::DOWN` short; never blue), qty
   in `text_primary`, P&L in its tone colour; a dotted rule across the whole plot when
   `extended_lines`, else from the label to the right edge. Close (xmark icon, tooltip "Close
   position") and reverse (two-way arrows icon, tooltip "Reverse position", only with
   `reverse_button`) show always, or only while the pointer is within 14 px of the line or over the
   label (`controls`). New `PaperOverlayAction::ReversePosition { account_id, instrument_key }`. With
   `positions_and_orders` off nothing is drawn. Order pills keep their look but follow alignment,
   extended lines and controls visibility.
3. `src/ui/broker/chart_trading.rs`: lines follow alignment, extended lines, controls visibility and
   `positions_and_orders`; nothing else changes (decision 12). Header SELL / BUY pills (paper and
   broker; grep the `quick_trade_buttons` call sites) hide when `buy_sell_buttons` is off.
4. `src/model/chart/context/mod.rs` `position()` (`:826`) takes the position facts: heading
   `SIDE qty @entry`, then Protect position (`Command::ProtectPosition(key)`, greyed "Already
   protected" when both brackets exist), Close position, Reverse position
   (`Command::ReversePosition(key)`), Show in Paper panel; separator; Trading settings…
   (`Command::OpenTradingSettings`). Broker order menus also get Trading settings…. Protect position
   adds, through the engine call of Dc, the missing take profit and stop loss 1% from the entry.
   Until Dc lands, Protect position is not added (Dc adds the row; no greyed placeholder).
5. One-click (decision 10): the workspace `Command::QuickOrder` handler submits a
   `PaperOrderRequest` at the snapshot price with the ticket default quantity when `one_click` is on
   and the venue is paper (row greyed with "Set a default quantity in the order ticket" when there is
   none); otherwise it opens the ticket as before. Broker rows never submit.
6. Handlers (`src/workspace/trade/paper.rs`, `src/workspace/chart/context/mod.rs`): `ReversePosition`
   calls `PaperHost::reverse_position`; `OpenTradingSettings` becomes a new
   `WorkspaceAction::OpenTradingSettings` that opens Settings ▸ Trading.

Files: `src/model/paper/display.rs` (new), `src/model/paper/mod.rs`, `src/ui/paper/chart_trading.rs`,
`src/ui/broker/chart_trading.rs`, `src/ui/chart/card/live_overlays.rs` (prefs in),
`src/model/chart/context/mod.rs`, `src/workspace/trade/paper.rs`, `src/workspace/chart/context/mod.rs`.
Do it in two steps that each compile: paper line and menu; then broker lines, header pills, one-click.
Tests: `pnl_text` per mode and sign; `label_x` per alignment; menu rows for a long and a short;
one-click submits exactly one order with the default quantity, none when off; the reverse action
reaches the host; gallery `gallery_of_chart_trading` with a long and a short, hovered and not, both
alignments, compared with screenshot 24.
Docs: `docs/chart-context-menu.md` position row; `docs/broker-trading.md` chart section (prefs).
Changelog `changes/chart-position-line.md`: `new: Paper positions on the chart show size and P&L with
close and reverse buttons and a menu to close or reverse them.`
Acceptance: matches screenshot 24 within the rules; every pref visibly changes the chart at once.
Parallel: wave 7. Needs Da and C2. Blocks Dc.

### Dc. Take profit and stop loss: drag to add, drag to move, cancel (paper)

**Hard part**: adding protection to an existing position in the engine, OCO-linked and sized to the
position, with the integrity checks still passing.

What to do
1. `src/model/paper/engine.rs`: `pub fn protect_position(&mut self, account_id, instrument_key,
   role, price)` returning the order id. Role is TakeProfit (a Limit exit) or StopLoss (a Stop exit).
   Rules: the position must exist (else `PositionNotFound` or the nearest existing error); a long
   take profit must be above the current mark and a long stop loss below it (mirrored for a short),
   else a new error variant `ProtectionOnWrongSide` whose message says which side it must be on. If a
   working order with that role already protects the position, move it (existing `modify`); else
   append one exit sized to the whole position (`quantity()`), `parent_order_id: None`, in the OCO
   group of the other protection when one exists, else a newly minted group. Refactor
   `append_bracket_child` to take the account, instrument, exit side, optional parent id and group so
   both paths share it (no copy). `rebalance_protection` already keeps it honest after fills.
2. Pure `pnl_at(position, price)`: the P&L the position would have at `price`; make
   `unrealized_pnl` (`:488`) call it with the mark (no second formula).
3. `src/host/paper/mod.rs`: `protect_position(...)` through `apply_for` (the same persistence path
   as `cancel` and `modify`).
4. `src/ui/paper/chart_trading.rs`: for each position, when controls show (Db rule), a TP chip 18 px
   above the label and an SL chip below, each with a grip glyph; tooltips "Drag to add take profit" /
   "Drag to add stop loss"; a chip is hidden when that protection exists. Dragging a chip draws a
   ghost line at the pointer price (snapped to the tick, as `dropped_price`) with its label
   `qty | pnl` (`pnl_text` with the Brackets mode, P&L from `pnl_at`); release emits
   `PaperOverlayAction::Protect { account_id, instrument_key, role, price }`; Escape cancels.
   Protection order lines (role TP or SL) get the same label with a cancel button (minus icon,
   tooltips "Cancel take profit" / "Cancel stop loss") emitting the existing `CancelOrder`, and stay
   draggable through the existing `ModifyOrder` path. TP in `theme::UP`, SL in `theme::DOWN`.
5. `src/workspace/trade/paper.rs`: apply `Protect` with the host; an engine error is shown with
   `announce(text, true)`. Add the Protect position row (Db step 4) to the position menu and its
   handler: missing TP at entry * 1.01 (long) or * 0.99 (short), missing SL mirrored; a side rule
   failure is announced.

Files: `src/model/paper/engine.rs` (+ its tests), `src/model/paper/mod.rs` (error variant),
`src/host/paper/mod.rs`, `src/ui/paper/chart_trading.rs`, `src/workspace/trade/paper.rs`,
`src/model/chart/context/mod.rs` (the Protect row).
Tests (engine): TP on a long above the mark is created with the position size and no parent; SL on a
short above the mark is created; a wrong-side price is refused; a second TP call moves the first;
TP filling cancels the SL (OCO); a partial close shrinks both; integrity passes after each; host test
persists and reloads it. UI: chips hidden when the protection exists. Gallery: position with TP and
SL lines, a chip hovered with its tooltip, compared with screenshots 25-27.
Docs: `docs/broker-trading.md` is not touched (paper only); add a "Protecting a paper position"
paragraph to the paper section of the docs the paper panel uses (grep `docs/` for "Paper panel").
Changelog `changes/chart-position-line.md` second line: `new: Drag TP or SL from a paper position to
add a take profit or stop loss; drag to move it, minus to cancel.`
Acceptance: screenshots 25-27 behaviour on a paper position; orders survive a restart.
Parallel: wave 8. Needs Db.

## Final Verification Wave

- F1 Plan compliance: every slice's acceptance list ticked; decisions 1-13 implemented as written.
- F2 Code quality: `cargo clippy --all-targets --all-features --locked -- -D warnings`, layout tests,
  no `allow(dead_code)` added, no TODO or debug output, `rustfmt` on every changed file.
- F3 Real QA on Windows (`run-debug.bat`): a horizontal alert 0.1% from the last price of BTCUSDT
  (Binance) and a trend-line alert across the price on a past, non-extended line: toast, banner in
  the tab window, sound; click the toast and a pane row: the chart opens centred. The "+" menu rows;
  TP/SL drag on a paper position; Settings ▸ Trading switches change the chart at once.
- F4 Scope fidelity: nothing from "Must NOT have"; omitted rows absent, not greyed placeholders.
- Present the consolidated results to the user and wait for an explicit okay.

## Commit Strategy
None: the user's rule is no commits and no pushes. Each slice leaves the tree compiling and green;
the user commits.

## Success Criteria
- At the computer on Windows, the user sees and hears a trend-line alert firing.
- The pane, "+" menu, Trading page and position and bracket interactions match screenshots 18-27
  within the decisions above.

## Windows user guide (text for `docs/alerts-on-windows.md`, A2)

Getting alerts on Windows

1. In DegenView, Settings ▸ Notifications: turn on Price Alert Delivery, Sound, In-App Banners and
   Windows Notifications. "Open" there takes you to the Windows page below.
2. The alert must be Active (Alerts pane). An alert set to fire Once turns Triggered after it fires;
   choose "Every time" to keep it watching. Paused alerts never fire.
3. DegenView must be running: on Windows there is no background agent, so alerts are watched only
   while the app is open (it can sit minimised; the DegenView icon in the notification area shows it
   is watching).
4. Windows 10: Settings ▸ System ▸ Notifications & actions: "Get notifications from apps and other
   senders" on; under the senders list DegenView on (it appears after its first notification), with
   "Show notification banners" and "Play a sound" on. Focus assist (System ▸ Focus assist): Off, or
   Priority only with DegenView added; also check its automatic rules ("When I'm playing a game",
   "When I'm using an app in full screen mode").
5. Windows 11: Settings ▸ System ▸ Notifications: Notifications on, DegenView on with banners and
   sound; Do not disturb off, or DegenView added under "Set priority notifications"; check the
   automatic Do not disturb rules (full screen, games, duplicating the display).
6. Sound: DegenView plays the Windows "Exclamation" sound (Control Panel ▸ Sound ▸ Sounds ▸ Program
   Events). If that event is set to (None) or the system volume is muted you hear nothing.
7. Trend-line alerts: the alert follows the line as drawn. A line that ends in the past keeps being
   watched only when "Keep following the line past its end" is on in the alert (on by default for new
   alerts); extending the line to the right in its style does the same.
8. The market needs live prices: alerts are checked each second while quotes arrive. If a data
   source is failing, the alert waits; the Alerts pane shows the alert's status.
9. Clicking the banner or the Windows notification opens the alert's chart with the alert in view.
