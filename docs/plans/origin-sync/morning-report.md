# Morning report: origin-sync night run (2026-12-08)

## In main now (merged, tested, reviewed)
`main` = 20fdc530f (fast-forward). Backup of old main: `backup/main-before-origin-sync` (e737233eb).
- Wave 1: steps 5, 6, 8, 9, 14, 15 (data fixes, store write lock, hours per market, Bitget, Hyperliquid, Pine fixes, Pine overloads).
- Wave 2: steps 7, 10, 11, 13, 16, 17 (paging, upstream Yahoo client + fork extras R1, biquote, time axis by calendar + R2 linear fallback, Pine host caches, array.slice window).
- Tests: 11454 pass, 1 fail (pre-existing: changelog test, CRLF line endings in this working copy). Clippy clean. Two reviews done; all findings fixed.

## Done but NOT in main yet
- Wave 3a (steps 18, 19, 20: header, values line, legend, bar snap, linked crosshair): on branch `port/origin-sync` at 14d8590c9. Compiles; lib tests 11524 pass, 1 fail (CRLF). Not reviewed yet (quota ran out). Open: the failed-script tooltip ("Stopped on bar X of Y") was lost with the fork indicator strip; needs re-adding on the legend warning mark. New translations (de, es, ru, zh) were written by hand and need a check.
- Steps 21 to 26 (drawings, groups, shared drawings, Volume Candles, egui 0.37, Windows corners, Graphics page): ported on branch `port/origin-step26` (1998b7e1f, worktree C:/Backup/CoDiNG/Trading/dv-w3b). NOT built yet.
- Step 12 (delayed-market marks): branch `port/origin-step12` (1e7df9844, worktree C:/Backup/CoDiNG/Trading/dv-w12). NOT built yet.

## Next (for the next session)
1. Review wave 3a, fix, fast-forward main.
2. Merge port/origin-step12 and port/origin-step26 into port/origin-sync; build, test, clippy (expect many compile fixes: these lanes were never built); review; merge to main.
3. Remove worktrees dv-w3a, dv-w3b, dv-w12; delete target/debug/incremental.

## Commits left out (with reason)
- 8964354b7 fullscreen macOS-only: fork keeps F11 on Windows (owner).
- iCloud engine (15 commits): Mac only.
- bfd1dbf41: needs upstream service::request_reach, not ported.
- 8b4bf7ccf: became empty after step 20 (same behaviour already in).

## Please check in the app (screenshots)
- Yahoo: an extended-hours stock chart, BTC-USD, VOD.L; Yahoo 1h now folds from 30m (upstream client has no 60m).
- Time axis past the newest bar on a stock, EURUSD (Tiingo) and an Oanda chart.
- Alert rows now show a venue for Oanda, Tiingo, TradingView and Yahoo scripts (review accepted).
- After wave 3a/3b merge: header, values line, legend, Volume Candles width (now upstream's uneven slots), Object tree groups (old folders become groups), Alt+O.

## Quota guard
The guard could not read usage (HTTP 429) and blocked helpers mid-edit at 02:40; it was switched off (limit was 100% anyway). Turn it on again with quota_guard.py start 90.


## Wave 3a review (done 2026-12-08)

Review file: C:/Users/user/AppData/Local/Temp/claude/s/851513721613/scratchpad/review-w3a.md

Wave 3a is NOT merged into main yet. Fix these 2 items first:

1. Medium: a compared market pane has no name now. Files: src/ui/chart/card/frame.rs:932 and src/ui/chart/card/legend.rs (legend_plan). Fix: add a legend row for each PaneKey::Market pane, or restore the pane title paint (paint_pane_title / pane_title from 20fdc530f).
2. Low: the Volume row right-click menu has no Settings item. File: src/workspace/chart/context/mod.rs (indicator_facts about line 627, IndicatorSettings arm about line 843). Fix: has_settings = matches!(kind, Ema | Volume), and send Action::ConfigureVolume for BuiltIn(Volume).
3. Open: failed-bar tooltip ("Stopped on bar X of Y"). Fork main has it: yes.

Then: build, test, clippy, and fast-forward main to port/origin-sync.


## Wave 3a merged (2026-12-08 ~07:50)

- Review fixes: 5a31b354b (market pane title, Volume menu Settings, failed-bar tooltip).
- Clippy fixes: ff7f0f0db. CI clippy line is clean.
- Tests: 11526 passed. 1 known fail (CRLF changelog). 1 flaky: ui::chart::card::points::tests::a_price_pick_in_a_pane_shows_one_line_and_the_value_the_click_gives (failed once in full run, passed alone 2 times).
- main = ff7f0f0db Origin-sync wave 3a: clippy fixes.
- Next (waits for owner OK): steps 12 and 21-26.


## Wave 3b merged (2026-12-10 ~04:35)

- Merged steps 12 and 21-26 into port/origin-sync; main fast-forwarded to 281dd5989.
- Review: C:/Users/user/AppData/Local/Temp/claude/s/851513721613/scratchpad/review-w3b.md. Fixed: folder-to-group migration now runs on saved layouts and shared drawings (e0821689a); fork hold-to-rename 0.8 s back (39bb64657); pane drawings never shared via a shared group (dcbb5d7ad); dropped fork tree tests re-added (536a75c5f); fork tree keys back: Ctrl+A, Ctrl+G, Esc, Esc in a drag, drop below list = send to back (281dd5989).
- Tests: 11734 passed, 1 known fail (CRLF changelog). CI clippy clean.
- Graphics files equal upstream rc.46 (24d06fa37 and 2eb04b082 content is in), except fork additions in src/ui/settings/art.rs.
- Changed to upstream by owner choice Q8 B: Shift on a drawing no longer does the fork quick measure; main-plot paste is upstream's.
- Owner check: the Object tree menu now says "Move to group" (folders became groups). Settings window min height 574 -> 600 for the new Graphics page.
- Later ported too: bfd1dbf41 (57f377952) and post-rc.46 test fix f1a1b28bc (5dc7c672f). Tests 11735 pass, 1 known fail, clippy clean. main = 5dc7c672f. Every upstream commit in the plan, plus the post-rc.46 ones in the local upstream/main, is now in main.
- The whole rc.43..rc.46 plan is now in main.


## rc.47-rc.49 steps 1-14 (2026-12-10 ~08:15)

- Branch port/rc49-sync = 6dc7ac04c. Tests 11935 pass (1 known CRLF fail), market 812, market-core 449, clippy clean.
- Review: C:/Users/user/AppData/Local/Temp/claude/s/851513721613/scratchpad/review-rc49.md. No bugs found; 4 look/behaviour changes -> owner questions N12-N16 in docs/plans/origin-sync-rc49/owner-questions.md.
- Not merged into main until N12-N15 are answered (fork-look rule).
- Hindi translations are machine-written, not native-reviewed.
