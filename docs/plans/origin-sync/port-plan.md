# Port plan: origin-sync rc.43 to rc.46

Source: [evaluation.md](evaluation.md). Owner gates: [owner-questions.md](owner-questions.md).
Order follows risk: data fixes and new markets, then Pine, then UI, then drawings, then Windows window code. egui 0.37 is its own late step.
Owner answers came on 2026-12-07 (see owner-questions.md). Steps 10, 13, 18, 19, 21, 22 and 23 replace fork code with upstream's by owner decision.

## Rules for every step
- One branch per step, from `main`: `port/origin-step<N>` (step1 to step4 already exist; this plan starts at step5).
- Cherry-pick in upstream date order with `-x`. Drop hunks for files the fork lacks (Bitget/Hyperliquid klines, upstream Yahoo files) and say so in the commit.
- Locale files (`assets/locales/*.po`, `messages.pot`): regenerate, do not merge by hand.
- Fork-wins check before merge: every fork feature in the touched files keeps its look and behaviour. List the fork change notes touched (`changes/*.md`) in the merge note.
- Checks per step: `cargo build`, `cargo clippy`, `cargo test` (filtered output; skip the one MCP firewall test), then a screenshot request to the owner for any UI step. Do not merge a step with a failed check.
- Add the upstream `changes/*.json` note when the feature is new to the fork.

## Steps

| Step | Branch | What | Commits | Gate | Effort / risk | Extra checks |
|---|---|---|---|---|---|---|
| 5 | port/origin-step5 | Small data fixes | e0827d1c2, 03ee4a160, 65d997896, 2f649c2d1, c82e55b87 | Q13 A | S / low | watchlist tests, timeframe tests |
| 6 | port/origin-step6 | Store write lock first | de017ea32, d0304c641 | Q13 A | M / med | store tests; fork stores (portfolio, alerts, paper) still open old DBs |
| 7 | port/origin-step7 | Paging and request.security data | 5b6f09e7d, 87694c434, 41fb94715, 2c04648c1, f5076df95, 8f141f6ec, 38a33f670, 34f5be4d1, c1590f659 | Q13 A | M / med | fork Bybit klines tests; check c1590f659 against fork security paging first |
| 8 | port/origin-step8 | Hours per market | 032b47c48 | Q13 A | L / high | session tests; fork Tiingo forex and Bybit hours unchanged |
| 9 | port/origin-step9 | New markets: Bitget, Hyperliquid | a96e1baf, 82388365a, 7ce89a756, b279408f, 124424e2, 8702d9796, 0977eba85 | Q13 A | L / med | change fork `venue.rs`/`lookup.rs` tests that say BITGET is unserved; keep fork DataSource numbers |
| 10 | port/origin-step10 | Upstream Yahoo client replaces the fork client | 599caac42, 0f37274b4, 5d709d01d, b984384f2, 7f0f08514, 4e0cab350, f343410c1, f328f47ad, b889e1e06, a39c490ba, c61e292df, 07c07a062, 93698c1e, ef92d826, 0a0064c5, 4ef6a325, 399213f8, b11515fc, b9bb8bb5, 9e044e42d, de8ae1d5e, e57f272f2, 82b5e9ae4, cc9486974, d25872c3a, 611a34d10, db65261af, 8de1e40ff | Q2 B | L / high | first list what the fork Yahoo client does that upstream lacks (OpenChart, =X, =F, crypto names); each such item goes to the owner before it is dropped; Yahoo tests; watchlist and alerts on Yahoo symbols |
| 11 | port/origin-step11 | Biquote source, live, countdown, emblems, picker | about 20 commits, order in evaluation.md markets port notes | Q12 A | L / med | DataSource numbering test (`Yahoo as u32 == 16`); countdown of existing sources unchanged |
| 12 | port/origin-step12 | Delayed-market marks | 739e28ff8, 1220944a9, 986960615, 9f775249a, 7ab4ab28f | Q10 B; after 10 and 18 | M / med | alert sheet, alerts list, script previews |
| 13 | port/origin-step13 | Time axis by calendar (replaces fork time-axis-future code) | a292a11a1, d23ec14c8, cb663eb44, f6ddcf89e, 046f838f0, c70db9e02, fa3031cba, 4ad2a1a98, 8b4bf7ccf | Q1 B | M / high | remove the fork future path in `frame.rs:711-735` (`TimeAxis::time_at`); keep fork-only parts of time-axis-future that upstream lacks (crosshair time tag in empty space) or ask |
| 14 | port/origin-step14 | Pine small fixes | 5ae181b4, ccb9e657, 97b90cd8, d89689df | Q13 A | S-M / low-med | Pine tests; update the fork test that pins "session.regular" |
| 15 | port/origin-step15 | Pine builtin names and overloads; type keywords as names | b021eb3f, 036405fc, 7ef04ec5, b119ff57, ce12ea88, a8a5b1e4, f08b7532, 7d8d4963, c1ba8f67 | Q13 A | L / high | fork has 31 commits in `src/pine/check`; full Pine suite |
| 16 | port/origin-step16 | Pine host caches release | 348e479c, 06b9fb64, 48e9c72c8, e960a835c, bfd1dbf41 | Q13 A | M / med | alert controllers, replay |
| 17 | port/origin-step17 | array.slice window and varip slices | ece06ea0 .. bc865290 (26 commits, date order) | Q11 A | L / high | array_slice, varip, reclaim, rewind tests; bench |
| 18 | port/origin-step18 | Upstream header, OHLC values line, legend rows, Status line switches (replace fork tv-legend and header) | 7bbbfb994, 9e4ff6519, eccd81b0f, b54416412, 7948b23a, 686f9689b, 24e146a98, 6b0b6a689, 001ba8172, 3a82197b1, 986e90169, 14a4ceae, 5fe7c80fa, b513d2999, 311a0c57d, 1c6e2dd34, d80dae5f5, 598179787, 7651f0749 | Q7 B | L / high | list fork-only parts of tv-legend.md, indicator-value-labels.md and the fork header that upstream lacks; ask before dropping any; legend tests |
| 19 | port/origin-step19 | Bar snap: crosshair column, points on the bar, brush curve | 904c7604d, 3a67c5277, 3881a93b6, 6a621dd52, a82a2789a | Q6 B | M / high | fork magnet-hover-snap and pane-crosshair: keep parts upstream lacks (pane crosshair over script panes) |
| 20 | port/origin-step20 | Linked crosshair by period | 10 commits from cb605367d to 8c7cd6f4f | Q5 B | L / high | sync tests |
| 21 | port/origin-step21 | Drawings: small fixes and upstream look | c43cd5927, 775eec814, b2f025b1c, 0991a2eee, a31657df0, 79fddb8a0, 83f7ecc41, 3a0a86cbb, ce0af8400, 27aa4b7f4, f2e63cc7a, c391b03e2, 61031b06d | Q8 B, Q13 A | M / med | Shift measure replaces fork Quick measure: list fork-only behaviour first |
| 22 | port/origin-step22 | Drawing groups and Object tree rework | e4ac2bfde, 5f7ec48c3, cafec04af, b032e8700, 4d3e278de, a6ba72b93, 284221692, 887b7cb94, 8d34be95f | Q3 B | L / high | move fork folders into groups (old layouts must load); ask the owner on shortcut: fork Alt+Shift+O vs upstream Alt+O |
| 23 | port/origin-step23 | Shared drawings, share modes, per-drawing undo, shared indicator types | e79492e91, 17b535f46, 4b3e77925, fb10d386f, 848d78d31, d7d23c2bc, 8728d3124, 3b2589c87, 1c52dea9a, e59751e4b, 7fc0329c4, 975d75e32 | Q4 B; needs 22 | L / high | fork pane drawings (`drawing_sets.rs`) and fork undo of pane drawings keep working; iCloud hunks skipped |
| 24 | port/origin-step24 | Volume Candles uneven slots | 6a4f6d800, c31db825c, 6fc326f4a, e965c8231, 3e08b1e63 | Q13 A | L / high | fork volume-settings look; biggest UI conflict |
| 25 | port/origin-step25 | egui 0.37 and what needs it | c4aca726, 77b67a28, 590750605, 81ffc2314, 4ed04008, e8f945db, c4a9dcc26, 20bc2a510 | Q13 A | L / high | screenshot set of all fork UI (settings, watchlist, Pine Studio, chart) |
| 26 | port/origin-step26 | Windows window code | 7972b5c08, 908c70dc0, b06e5ffa4, e966e6e4d (generic part), Graphics settings 7711d2d0d, 2eb04b082, 24d06fa37, eb92e81a7, c6908bc2d, bcbe4f348 | Q9 A, Q13 A; needs 25 | L / high | fork fullscreen (F11), remember-window-frame unchanged; owner runs it on Windows 11 |

## Rule for owner-approved replacements (Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8)
The owner chose upstream's version on 2026-12-07. The fork code for that feature is replaced. A fork-only part that upstream does not have is not dropped silently: list it in the step's merge note and ask the owner before removing it.

## Not in the plan
8964354b7 (fullscreen macOS-only): fork keeps F11 on Windows. iCloud engine (15 commits, Mac only).

Step 9c: done (branch `port/rc50-sync`): formula safeguards, then `a9c515b9c` (formula request charging, up stays up below zero).
