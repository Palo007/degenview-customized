# Owner questions: origin-sync rc.43 to rc.46

Each item has two options at most, a short reason and my pick. Nothing below is done until you answer. Details and evidence: [evaluation.md](evaluation.md).

## Owner answers (2026-12-07)
Q1 B (no screenshot needed: upstream is closer to TradingView) · Q2 B · Q3 B · Q4 B · Q5 B · Q6 B · Q7 B · Q8 B · Q9 A · Q10 B · Q11 A · Q12 A · Q13 A.
Step 22: upstream Alt+O for the Object tree.
Last round (R1-R7, 2026-12-07): R1 A keep fork Yahoo extras (any ticker, extended hours, typed ticker, all search hits) on upstream client · R2 A keep fork simple future times on charts with no calendar · R3 yes: keep 9 fork parts, drop 5, prediction-market chance moves to the values line · R4 yes: keep pane drawings+undo, AI mark, MCP folder, Manage layout drawings, drawing age; folders migrate to groups · R5 A keep Move to folder menu and slow-click rename · R6 A pane drawings not shareable · R7 B merge each wave into main at night after tests and review.
Details of every keep/drop item: fork-only/diff-*.md.
The port plan follows these answers.

## Look and behaviour decisions

**Q1. Time axis past the newest bar** (upstream d23ec14c8, cb663eb44, f6ddcf89e, 046f838f0, c70db9e02, fa3031cba, 4ad2a1a98, 8b4bf7ccf, plus base a292a11a1).
Fork goes on linearly at the last bar's length. Upstream follows the market calendar: weekends, closed hours and holidays get no slot. Crypto looks the same; stocks, forex and futures differ.
- A: keep the fork as it is.
- B: take upstream (converge). Needs a292a11a1 first. Check first: screenshot of a stock and EURUSD 1h, fork vs upstream build.
- Pick: **B after the screenshot check**. Upstream is closer to TradingView, and this is the feature you named as the converge example. If the screenshot shows any other change, A.

**Q2. Yahoo client.** Fork has its own client; upstream rewrote Yahoo (crumb auth, indices, VIX hours, futures, forex tabs, delayed marks). About 20 commits only fit upstream's client.
- A: keep the fork client; port only source-independent fixes.
- B: take upstream's client.
- Pick: **A**. Fork wins. Ask again if the fork client shows the "first bar without volume" or "flat end candle" bugs that upstream fixed.

**Q3. Drawing groups** (e4ac2bfde, 42 files, and follow-ups 5f7ec48c3, cafec04af, 4d3e278de, a6ba72b93, b032e8700, 284221692, 887b7cb94, 8d34be95f). Upstream nests groups up to 50 deep, adds a toolbar button and Alt+O. Fork has flat folders and Alt+Shift+O.
- A: keep fork folders; port only generic fixes (e.g. UTC time in the Object tree, 8d34be95f).
- B: add groups inside the fork tree, keep Alt+Shift+O, no new toolbar button.
- Pick: **A**. Different data model and look; B is large and high risk.

**Q4. Shared drawings and share modes** (e79492e91, 17b535f46, 4b3e77925, fb10d386f, 848d78d31, 3b2589c87, 1c52dea9a, e59751e4b, 7fc0329c4, d7d23c2bc, 8728d3124). Drawings shared across charts of one market, a globe button, per-drawing undo.
- A: skip for now.
- B: port the full set (needs Q3 = B).
- Pick: **A**. Large overlap with fork pane drawings and undo.

**Q5. Linked crosshair by calendar period** (cb605367d, 524634a0f, ae9df29dd, f27962ffb, 912a57f9a, 5c89f4075, ebc4bf787, 54887d3a7, 25a54dbdb, 8c7cd6f4f). Same timeframe looks the same; across timeframes and on closed markets the mark moves.
- A: keep fork.
- B: take upstream after you see it.
- Pick: **B after a look check**. The fork has no own code in `model/chart/sync` for this.

**Q6. Crosshair and drawing placement snap to the bar** (904c7604d, 3a67c5277, 3881a93b6, 6a621dd52, a82a2789a; brush curve). Upstream makes the vertical line jump bar to bar.
- A: keep the fork free line, magnet-hover-snap and brush.
- B: take upstream.
- Pick: **A**. Visible change to pane-crosshair and magnet-hover-snap.

**Q7. Header and OHLC values line** (eccd81b0f, b54416412, 7bbbfb994, 9e4ff6519) and **legend rows / Status line switches** (7948b23ac family, 686f9689b, 24e146a98, 14a4ceae).
- A: keep the fork header and tv-legend; skip the switches.
- B: take upstream header and legend.
- Pick: **A**. Fork look; upstream is a different code base for the legend.

**Q8. Small look changes in drawings:** weekday in the time tag (83f7ecc41), paste keeps times and prices (3a0a86cbb), Shift measure rework (ce0af8400 and 4 more).
- A: keep fork for all three (port the UTC tag fix only).
- B: take upstream for all three.
- Pick: **A**. Shift measure needs a side-by-side run in the app before any change.

**Q9. Windows 11 rounded corners** (7972b5c08, 908c70dc0, b06e5ffa4). Fork windows are square.
- A: take it.
- B: keep square.
- Pick: **A**. Only the corners change; nothing on Windows 10.

**Q10. Delayed-market marks** ("15 min delayed", "D" beside price; 739e28ff8, 1220944a9, 986960615, 9f775249a, 7ab4ab28f).
- A: skip until the fork has delayed markets (Yahoo indices, Q2).
- B: port now with the fork header unchanged for other markets.
- Pick: **A**.

**Q11. array.slice() as a live window** (ece06ea0 and 25 follow-ups). Fork copies; upstream writes through, as TradingView does.
- A: take upstream.
- B: keep copy.
- Pick: **A**. Behaviour fix to match TradingView; no fork feature depends on the copy. High conflict risk in `reclaim`, `rewind`, `array.rs`.

**Q12. Biquote** (new keyless source; about 20 commits). It touches picker, watchlist, countdown and `DataSource` numbering.
- A: add it, fork look kept for all other sources.
- B: skip.
- Pick: **A**.

## Blanket question

**Q13. Other NEW BUT TOUCHES FORK rows.** About 35 rows only touch fork code (conflicts), not fork look (for example store write locks de017ea32, Pine overloads, fill() fillgaps, Alpaca paging, Graphics settings page).
- A: port them under the fork-wins rule: fork look stays, each step gets a screenshot request before merge.
- B: ask per row.
- Pick: **A**.

## Skipped without a question
iCloud sync engine (15 commits, Mac only): skipped. Shared Rust parts are listed in evaluation.md; they wait until a CloudKit transport exists on Windows.
