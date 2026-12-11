# Owner questions: origin-sync rc.47 to rc.49

Eleven new questions. Each has two options, a short reason and my pick. Nothing below is done until you answer. Evidence: [evaluation.md](evaluation.md).

## Not asked again (answers applied from [origin-sync/owner-questions.md](../origin-sync/owner-questions.md))

- Time axis past the newest bar: Q1 B (upstream calendar). Main has it.
- Yahoo client: Q2 B, with fork extras kept (R1 A). Yahoo futures, Treasury, US stock matching and delayed marks follow (Q10 B).
- Drawing groups: Q3 B. Copied charts and groups follow.
- Header, OHLC line, legend: Q7 B. Header button moves (7343ed040, 7075b37e4) are taken per Q7 B; I will ask for a screenshot check after the port.
- Shift measure, selection, paste: Q8 B. The rc.47-49 Shift commits are follow-ups to code main already has.
- New markets (KuCoin, Bitstamp) and other touch-only rows: Q12 A, Q13 A.
- Windows 11 rounded corners: Q9 A (already in main). Window modes below is a different question (N2).

## Look and behaviour decisions

**N1. Grid presets and Link charts switches** (3c1c87e80 353cf3948 1b9e323c4 1812bc354 6a1f0f42c 4334e60b8; link: e1c939405 b4288d9da c6826f750 1e5975d63 c9f662db9 9883d1277 51286dc50 ac90752c1).
Upstream adds grid presets, resizable columns, duplicate/remove chart and a grid menu; it moves the Link switches (sync symbol, outside markets, failed-delivery marks) into that menu. Fork has its own arrangement menu with "Sync in layout" switches (`src/ui/workspace/arrangement_menu.rs`).
- A: keep the fork menu and switches; port only the logic fixes (1e5975d63, c6826f750) onto fork code.
- B: take the upstream grid and menu; the fork menu goes.
- Pick: **A**. Different look and controls, not proven equal (strong rule). Ask again after a screenshot of both if you want presets.

**N2. Window modes** (8b2364935 c4111dbd0 482b339ca 3b77f0ffd faec0c32d fb116b468 d60457ee6 a1303c2b3 293f30208 1373d75ea cb5ba7868). Upstream: no flash at start, open maximized, stay in mode. It deletes the fork's saved window frame (`src/host/tab/saved_window.rs`) and needs degenview-eframe 0.37.4; main pins =0.37.0.
- A: keep the fork window frame and eframe 0.37.0; skip these commits.
- B: take upstream window modes and 0.37.4; re-add remembering the frame on top.
- Pick: **A**. Fork feature at stake, high risk, and the eframe bump is its own change. Revisit once the fork has a way to bump eframe.

**N3. Setup Assistant** (c10603009 3e855b9d6 697189e30 ad411879d 7a6dad62c ac1b68930 d9d9b0290 b0f8685b3 21abf4ba2 6664f510c 89fa30c1a; model cb1cc8790 7042fd4f4 01b79c590). New first-launch window with steps, key forms, TradingView import on demand; also a menu entry. About 40 files. No fork twin.
- A: take it (the AI step dropped as upstream did).
- B: skip.
- Pick: **A**. Additive; only a fresh profile sees it at start. Port model first, UI second.

**N4. Stock sessions: four rows instead of Regular/Extended** (19 commits, first c01f8d47d). Upstream offers Regular, Extended, 24 hour, 23 hour in a Trading session menu with an icon, and changes alert text and statistics. Main has the Regular/Extended switch (inventory source: origin) with the fork's Yahoo extension for extended hours.
- A: keep the two-way switch; take only look-neutral fixes (f9ffa9211, 4a7fa4723, 2ef76335b, 054998c1c).
- B: take four sessions; fork Yahoo extended hours must keep working on top.
- Pick: **B**, last in the plan. Upstream is the one that follows TradingView, and the switch itself came from upstream. Condition: Yahoo extended hours (R1) works afterwards, else A.

**N5. Drawing tool deselects after one drawing** (8921086ee, a9a38d8c5). As TradingView: after one drawing the tool puts itself down. Fork keeps the tool armed.
- A: keep armed.
- B: take upstream.
- Pick: **B**. Matches TradingView; daily-use behaviour, so you decide.

**N6. Recents in the indicator picker, remembered sidebar section** (9fe28c635 e3f52b54b c1325f29e and the rest of that row). The refactor moves the picker out of `ui::chart`; favorites and recents are stored.
- A: take the refactor but hide Recents and the new section.
- B: take all, Recents show.
- Pick: **B**. Additive and small; favorites already exist.

**N7. Symbol picker tabs: market caps, ETFs, Options** (market caps 2f305f671, 9a45782b4 3b4fbf7e9 9c65a6d16 7fa763b27 b2aa237b6 d25c7e1eb; ETFs d4b4eba27 7ced0a08a; options 11 commits from 50664a44f; e01a58e36). Adds Indices and Crypto rows for TOTAL/USDT.D etc., an ETFs tab (funds leave Stocks) and an Options tab with chains and a new watchlist row layout.
- A: keep the picker tabs as they are; port only the data, no new tabs or rows.
- B: take the tabs.
- Pick: **B**. New data, nothing the fork shows today is removed except funds leaving Stocks. Needs the crypto cap core and the Yahoo chain first.
- **Owner answer (2026-12-11): B.**

**N8. Invert scale and volume colours** (4200d0d2c, 2bf15ba6f, e28839638, 29cd15be6, 6b46f8bb2). Upstream redoes Alt+I and puts volume colours in the Volume Bars row (58 files). Fork has Alt+I and its own Volume dialog (MA length, up/down colours, defaults; `src/ui/chart/volume_dialog.rs`).
- A: keep the fork; port only the colour-picker whole-pixel snap and the inverted-scale drawing fixes.
- B: take upstream UI; the Volume dialog goes.
- Pick: **A**. Fork-only dialog, nothing proven equal.
- **Owner answer (2026-12-11): C. Keep the fork Volume dialog and Defaults; take upstream's Alt+I extras, the volume colour rows, colour-picker snap and the UI helpers (card_below, color_sub_row) on top. Loss report: [n8-volume-parity.md](../origin-sync-rc50/n8-volume-parity.md).**

**N9. Date and time formats** (1a1f599dd f96fa9f35 871f4f889 ba89e2117 c04383502 d95ef35d0). 18 TradingView date formats, weekday switch, one app-wide date/clock setting (Hindi AM/PM). Crosshair, time tags and axis follow the choice. The time axis itself is already upstream (Q1 B).
- A: skip.
- B: take; the default must read exactly as today.
- Pick: **B** if the default setting looks identical to today's text; I will check that in the port.

**N10. Replay start tag** (aa391b421, 4de76fd42). Tag placed clear of the readouts; daily bars dated. Touches `frame.rs` and the legend.
- A: keep the tag where it is.
- B: take upstream.
- Pick: **B**. Main already has the upstream legend (Q7 B), so the placement fix fits it.

**N11. Round exchange logos** (894c27cf2). Logos ringed and clipped as circles.
- A: keep today's logos.
- B: take round.
- Pick: **B**. Small, matches TradingView; first I check how main draws them.


## New questions after the steps 1-14 port (2026-12-10)

Steps 1-14 are on branch port/rc49-sync (6dc7ac04c): builds, 11935 tests pass, clippy clean, reviewed. NOT merged into main, because these items change how a fork feature looks or works.

**N12. Countdown on the price axis.** Upstream sizes the axis by its prices only; a long countdown tag ("23:59:59") now reaches left over the plot instead of making the axis wider.
- A: keep fork (axis grows to fit the countdown). B: take upstream. Pick: **A**.

**N13. Forecast position tool.** Upstream adds a shaded progress box and a dashed line from entry to the current price; P&L text shows only after a bar traded the entry price (fork: "Open P&L" as soon as bars exist after the anchor).
- A: keep fork. B: take upstream (closer to TradingView). Pick: **B**.

**N14. Manual layout, autosave off: a drawing now marks the layout "(unsaved)"** and asks before another layout opens (fork: drawings alone never did).
- A: keep fork. B: take upstream. Pick: **B** (no lost drawings).

**N15. Symbol picker Alpaca note.** Fork: "Stocks need an Alpaca key". Upstream: "Get deeper stock history with Alpaca" (stocks now work without keys via Yahoo).
- A: keep fork text. B: take upstream text. Pick: **B** (fork text is no longer true).

**N16. Left out, need a choice:** 500-bar backtest range (6437e6ffd b818d25bd a46b2be93 e93828b02; fork has its own Bars/From history length) and middle-click removes an indicator (000abea6c e4619ed10 fbf9f0e7c; clashes with fork indicator pick code).
- A: skip both. B: port both. Pick: **A** for backtest range, **B** for middle-click.

### Owner answers (2026-12-11)

N12 **B** (take upstream: axis sized by prices, countdown may reach over the plot). N13 **B**. N14 **B**. N15 **B**. N16 backtest range **B** (take upstream 5k/20k/99k, fit with the fork Bars/From control). N16 middle-click removes an indicator **B**. Owner looked at each item in the running app before answering.
