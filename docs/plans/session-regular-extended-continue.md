# Continue: Session Regular/Extended, phases 4 to 6

Paste this into a fresh session. Repo: C:\Backup\CoDiNG\Trading\degenview. Plan:
docs/plans/session-regular-extended.md. Ledger (decisions D1-D14, D1/D7/D12 LOCKED):
.omo/plans/session-regular-extended.review-ledger.md (local, not committed).

## Read first (AGENTS.md requires it)
AGENTS.md, docs/agent-guides/core.md, charts.md, ui-style.md, chart-canvas.md, market-data.md,
workspace-toolbar.md. For Phase 5 also pine.md and docs/plans/session-regular-extended.md "Phase 5".

## Done (committed on branch feat/session-regular-extended)
- Phase 1 model: SessionMode, SessionKind, MarketSessions (classify, from_windows, has_extended_hours).
- Phase 2 data: TradingView and Yahoo fetch by session, windows reported, Chart.session / sessions,
  Chart::set_session, effective_session, live feed keyed by mode.
- Phase 3 setting and UI: session saved in PersistedChart and ChartConfig (not templates), toolbar RTH/ETH
  button (absent unless Chart::session_choice is Some), Appearance page "Trading hours / Session" row,
  ChartWorkspace::set_session. MCP skipped on purpose (mcp.md silent, scale_mode not exposed either).
- OHLC readout (top left, on hover, and the values tooltip) now has a "Chg" entry: +amount (+pct%) against
  the previous close (ui/chart/card/crosshair.rs). It is plain text, not coloured yet.

## To do
### Phase 4: drawing (the user already noticed ETH shows no coloured background)
1. Tint the plot background behind pre-market and after-hours bars (D2): faint neutral fill, not blue,
   like TradingView. Use MarketSessions::classify on bar times; unit-test the tint-band x ranges.
2. "Show extended-hours tint" on/off in ChartCanvas (templates carry it), default on, serde default.
3. Next-candle timer on the last-price label (TradingView "Countdown to bar close"): second line under
   the price label, mm:ss / hh:mm:ss / Nd hh:mm; on/off setting in ChartCanvas, default off; close time
   capped by session end in Regular intraday; live only, not in Replay, hidden when stale; repaint once
   a second. Details in the plan, Phase 4.
4. Values tooltip gets a session tag ("Pre-market", "After hours"); time axis and crosshair keep the chart
   time zone.
5. Optional: colour the "Chg" readout green/red (readout rows are string pairs today).
6. Docs: chart-canvas.md, market-data.md (fix line 90, TradingView live socket).
7. Pictures via the render rig (set DEGENVIEW_GALLERY_DIR, run ignored gallery_* tests): Extended chart with
   tint, timer on, toolbar menu.

### Phase 5: Pine and indicators
Chart's own Pine fetches use the chart's mode and windows (other symbols stay Regular, D13); add
sessions: Option<MarketSessions> to SymbolInfo (pine/compiler/program.rs); session_flag
(market_values.rs) uses it before for_kind; syminfo.session = "session.extended" in Extended. Keep
pine/tests/language.rs green in Regular, add one Extended test. Read pine/builtins/ta/mod.rs and record
whether ta.vwap resets per session in the plan. Pine runtime semantics: suggest a release candidate.

### Phase 6: tests and checks
Remaining unit tests listed in the plan (timezone::canonical, TradingView frame session key only for
Extended, Yahoo URL flag and windows, ignored-key mock, live feed signature per mode, cache policy None,
tint bands). Then cargo test, clippy -D warnings (unrelated pre-existing errors exist), rustfmt on touched
files only.

## Build and test (Windows, PowerShell)
$env:PATH = "C:\Users\user\.tools\w64devkit\bin;$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:RUSTFLAGS = "-L native=C:/Users/user/.tools/mingw-shim"
cargo test --lib -- <filter>      (a build takes 3-4 minutes; always filter)
Format only touched files: rustfmt --edition 2024 <files> (never cargo fmt --all).
Known failures unrelated to this work: two flaky studio tests (pass alone),
host::broker::tests::the_screens_never_hold_a_brokers_runtime and
service::net::proxy::tests::no_agent_is_built_without_the_proxy_setting (source-scan tests, failing before
this work was committed; investigate separately).

## Rules
Flat style, never blue, menus via kit::fitted_menu*, settings save as entered, no new dependencies,
no service-layer changes in UI phases, no commit or push of tags without the user asking.
