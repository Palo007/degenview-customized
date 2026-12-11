# Port plan: upstream rc.49 to rc.50

Base: port/rc49-sync (or main once it is merged). One branch per step: port/rc50-step1 and so on. Evaluation: [evaluation.md](evaluation.md). Owner questions: [owner-questions.md](owner-questions.md); steps marked (after N..) wait for the answer. Rules: fork wins on conflict; Hindi (hi.po) lines first; write a changes/*.json fragment for each item; after each step update docs/plans/app-inventory.md (features, sync ledger, protected list). Checks for every step: cargo fmt --check, cargo clippy -D warnings, cargo test for touched crates (run by the porting agent, not in this evaluation), and git grep that the protected features still exist. Never launch the app: ask the owner for the look checks.

| Step | Branch | Items (hashes) | Order reason | Checks |
|---|---|---|---|---|
| 1 (DONE on port/rc50-sync, 2026-12-11) | port/rc50-step1 | Bitvavo and Hyperliquid page edge 3f7d0c45d; Bybit TradingView .P split e19bc32bb 645958df3 097a4a24b plus Bybit inverse 8182bf14e (N17 B: upstream replaces fork 085d49723, dollar volume; hand-merge grammar/perpetual.rs and tradingview/symbol.rs); preview from first candle 20bfc3fd5; warning fixes 8123c5f8b and the code part of 32c29ea3c | Data fixes first, small, no look change | market and market-core tests; hyperliquid and bitvavo tests; live_tests build only |
| 2 | port/rc50-step2 | Yahoo share class 0a6e5ee03 f47253f1b; Yahoo listings outside US 7c63d05be dc7b8ade7; Toronto ccf635bf1; monogram a842c971a | Data and markets next. Toronto last in the step: it edits the Yahoo client with the fork extras (R1) and the bucket calendar | yahoo tests; check fork extras still there (any ticker, typed ticker, extended hours); calendar tests; ask owner to look at a TSX chart and logos |
| 3 | port/rc50-step3 | Portfolio CAD 89ca74aa1 7f4486883 | Needs step 2 (RY.TO) | portfolio and fx tests; portfolio page doc |
| 4 | port/rc50-step4 | Tiny and below-zero values 6d7d06388 1e2a7b62a 2ef085b21; indicator-input follow-ups 4c6e75513 533e314a3 | Pine and chart fixes, small | canvas tests; settings tests; broker.rs: 20k trade cap test still passes |
| 5 | port/rc50-step5 | Compact script inputs 7d6d4c638 0e7eb2198 f8cd52a33; popover sizing 48a554834 8279e468d df3cd11bf 830dd1c5e (after N19) | UI. Compact first, popover after the answer | pine setup tests; layout_tests; owner look check of the settings popover |
| 6 | port/rc50-step6 | Favorites reorder a473c8b56 4ec3fd7d2 799c15505 e51d2b96d | UI, store change (order) | favorites store tests; bar-move grip still works (owner check) |
| 7 | port/rc50-step7 | Watchlist extended price and Ext column 134e4adf1 522b3b2b4 07a04eda4 (after N18) | UI, shared rows.rs | watchlist model tests; owner look check |
| 8 | port/rc50-step8 | DNS over HTTPS 721a1d5f6 1d53310ef 0c9f06d7a 24755b9e1 514c6602c | Large but self-contained, new Settings section | net/dns tests; proxy tests; layout_tests; sync record policy test; Cargo.lock dep check |
| 9 | port/rc50-step9a | Formula engine and chart: 13c94d19b 92c7b11f8 37c6705e1 d99de9d19 0c0500f23 5c98c11df e69fcb883 a4b9e69db 2c57b6d3c 494fd6fb5 8e9938797 e00126530 643514c3f 93b651507 (after N20) | Largest item, ported last so the smaller fixes land first | market-core formula tests; market formula tests; symbol picker; owner look check of market names in chart menu |
| 10 | port/rc50-step9b | Parser fixes 1465d4d6d 06f0776db bb75a2532 c0db0d5d4 bb12a3619 0d38a7691; script pairs 67ed9c10a 39e34bacc 686510814 | Need 9a | grammar tests for KuCoin and Bitstamp (rc49 ports); pine host tests |
| 11 | port/rc50-step9c | Formula safeguards e556eb7a2 e7d63f8d0 378cae5ab 6c733b301 7e9e58919 a789ebacd a9c515b9c | Need 9a; touches protected USD line alerts, R2 time slots, N16a Pine Studio preview | alert draft tests; USD line alerts still work; overlay tests; pine_studio preview tests with 5,000 bars |
| - | none | e06ff9e77 and 6dcd683df (SKIP) | Not ported | none |

## Notes
- If N20 is B (skip formula), steps 9 to 11 drop; the script pair row (67ed9c10a 39e34bacc) needs a small rewrite without formula/parse.rs.
- Step 8 DoH changes net/ws.rs and the host settings struct: run the sync tests (src/sync/tests/apply.rs).
- Locales: regenerate messages.pot after each step; hi.po first.
