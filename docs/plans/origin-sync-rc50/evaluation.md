# Origin-sync evaluation: upstream rc.49 to rc.50 against the fork

Range: v0.6.0-rc.49..upstream/main (tip fb8facb36, tag v0.6.0-rc.50, release date 2026-12-11). 98 commits: 72 non-merge commits and 26 merge commits of the same pull requests. Only the 72 are listed below; the 26 merges carry no change of their own. Fork state: branch port/rc49-sync (rc49 ports not yet in main). Evaluation only: no source changed, nobody ran the app. Look comparisons come from code, git history and [app-inventory.md](../app-inventory.md). Method follows [origin-sync/PROMPT.md](../origin-sync/PROMPT.md).

Coverage check by script: all 72 hashes appear exactly once in the table below (0 missing, 0 twice, 0 unknown).

## Summary (rows and commits)

| Class | Rows | Commits |
|---|---|---|
| ALREADY | 0 | 0 |
| EQUIVALENT, REPLACE | 0 | 0 |
| KEEP | 1 | 1 |
| NEW PORT | 10 | 38 |
| TOUCHES | 10 | 31 |
| SKIP | 1 | 2 |

No ALREADY and no EQUIVALENT row: git cherry port/rc49-sync upstream/main shows none of the 72 as a patch twin. The one fork twin found is Bybit inverse perpetuals (KEEP). rc50 is not a follow-up of the rc49 grid, window mode or Setup Assistant items; it is mostly new work. The links to rc49 are below.

## Ties to rc49 answers and status

- **Yahoo (Q2 B, R1 A):** the Toronto rows edit the Yahoo client that holds the fork extras. Port with the extras kept on top.
- **KuCoin and Bitstamp (Q12 A, Q13 A, ported in rc49):** the formula and pair-reading rows edit the same grammar files; the fork versions are in port/rc49-sync.
- **Pine Studio (N16a, 5,000 bars, commit 97480ec17):** the formula safeguards row edits pine_studio/preview (chart, fetch, history). Check it against N16a.
- **Indicator inputs under Indicator titles:** the base (a2278194d) is already in the fork; rc50 adds only follow-ups.
- **Watchlist extended price:** the base (129062e43, rc41) came from upstream. It is not a protected fork feature.
- **Protected list hit by rc50:** Yahoo R1 extras (Toronto rows), 20k strategy trade cap (broker.rs), USD line alerts (alert draft), linear future time slots R2 (drawing/render.rs), linked colour inputs and input.time (pine/inputs).
- **Hindi-first rule:** most rows edit assets/locales (six languages). Port the hi.po lines first, as in rc49.

## Class meaning
KEEP = upstream looks or works differently from, or is not proved equal to, a fork feature; stays until the owner answers. NEW PORT = no fork twin, or a fix the fork lacks. TOUCHES = new or a fix, but edits code the fork changed; port with a conflict check. SKIP = not taken. Usefulness and risk are for the fork. Effort S/M/L.

## Rows

| Feature | Hashes | Class | Fork twin and evidence | Useful | Risk | Effort | Owner question |
|---|---|---|---|---|---|---|---|
| Bybit: read the pair of a TradingView perpetual without its .P (BTCUSD.P, ENAUSDT.P import) | e19bc32bb 645958df3 097a4a24b | NEW PORT | Fork has no fix: e19bc32bb applies clean to port/rc49-sync. Upstream later moved the fix into model/tradingview/symbol.rs (inside the Bybit inverse commit); port the final form, not the perpetual.rs form. | med | low | S | no |
| Bybit inverse perpetuals (BTCUSD.P) listed, charted, order book | 8182bf14e | KEEP → REPLACE (owner N17 B, 2026-12-11; see n17-bybit-inverse-parity.md) | Fork twin 085d49723 (Palo007, 5 Dec, changes/bybit-inverse-perpetuals.json). Both touch bybit wire, catalog, klines, quotes, depth. Fork uses is_inverse() on a USD suffix; upstream uses a Category enum. Volume unit of candles and 24h tickers not proved equal. | low | med | M | N17 |
| Bitvavo weekly/monthly and Hyperliquid pre-2023 candles lost at a page edge (data fix) | 3f7d0c45d | NEW PORT | Fork klines (bitvavo, hyperliquid) have only upstream edits (6279d4543 paging); no fork fix. Matches rc49 data-fix lane. Edits natives/mod.rs. | high | low | S | no |
| Symbol-search preview draws a stock chart from the first candle of the session | 20bfc3fd5 | NEW PORT | Fork trend.rs has only upstream edits; market-core trend.rs +84. Patch fails alone only because of docs/market-core drift. | med | low | S | no |
| Release-build warning fixes (dead code in webhook log_line, portable_binary); the CI gate itself is not taken | 8123c5f8b 32c29ea3c | TOUCHES | 8123c5f8b applies clean. 32c29ea3c edits Cargo.toml lints and ci.yml, which the fork changed. Take the code part, leave the "fail CI on warnings" rule to the owner pipeline. | low | low | S | no |
| Canadian stocks and ETFs (TSX, TSX Venture, RY.TO) through Yahoo | ccf635bf1 | TOUCHES | New markets (suffixes .TO, .V). Edits crates/market/src/yahoo (search, wire, mod), bucket calendar (+140), session, venue, source and the protected Yahoo R1 extras (any ticker, typed ticker, all search hits). Port per Q2 B/R1 A: fork extras stay on top. | med | high | L | no |
| Yahoo share class or unit kept in the ticker (BRK-B, Toronto units); logos for them | 0a6e5ee03 f47253f1b | TOUCHES | Fix: a hyphen no longer cuts a ticker, so the right logo and name show. Edits grammar (alpaca, pinned, yahoo), source.rs, image/icon.rs. Fork edited the Yahoo ticker path (R1). | high | med | M | no |
| Yahoo listings outside the US read wherever a symbol is written (watchlist import, MCP) | 7c63d05be dc7b8ade7 | TOUCHES | Fix: DCAM.PA no longer refused as "Not a US stock ticker". Edits yahoo_listing.rs and watchlist/text.rs (fork imports TradingView watchlists). | med | low | S | no |
| Portfolios hold and report in Canadian dollars | 89ca74aa1 7f4486883 | NEW PORT | No CAD in fork src/model/portfolio or service/fx (grep). Edits fx (frankfurter, current, historical, rate) and portfolio. Needs the Toronto row first. Ties to rc49 portfolio work (inventory row Portfolio). | med | med | M | no |
| Watchlist: extended price under the last price, move under the change column, optional Ext column | 134e4adf1 522b3b2b4 07a04eda4 | TOUCHES | Fork rows.rs shows extended price as a dot plus tooltip. That code is upstream 129062e43 (rc41), not a fork feature; last fork edit of rows.rs was a merge. The look changes, so ask. | med | med | M | N18 |
| Script settings popover grows with the window, uses full height, keeps clear of tab strip, stays open when height changes | 48a554834 8279e468d df3cd11bf 830dd1c5e | TOUCHES | Fork edited popover.rs and settings_popover.rs (87f5f6a70, e13cbc9fa input points and settings preview). Patches fail alone on popover.rs. Size and place of a visible popover change. | med | med | M | N19 |
| Compact switch for script inputs (smaller rows, description on hover); info icon; blank tooltip is none | 7d6d4c638 0e7eb2198 f8cd52a33 | TOUCHES | New switch, off by default (change note). Edits pine_studio/inputs.rs, store/script_settings.rs, settings/card.rs, pine/inputs/arguments.rs (protected: linked colour inputs, input.time) and the sync record policy. | med | med | M | no |
| DNS over HTTPS (Settings, Network): Cloudflare, Google, OpenDNS or own; hosts file, expiry | 721a1d5f6 1d53310ef 514c6602c 0c9f06d7a 24755b9e1 | NEW PORT | No doh.rs or net/dns in fork. New: service/net/doh.rs (+565) and net/dns, host/settings, ui/settings/network, net/ws.rs, Cargo.toml dep. Fork network proxy page edited only by upstream commits; no look clash, new section. | med | med | L | no |
| Floating favorites toolbar: drag a button to reorder | a473c8b56 4ec3fd7d2 799c15505 e51d2b96d | TOUCHES | Fork favorites_bar.rs has the bar-move grip (upstream bee07929e, 8eb3c7b40); no button reorder. Adds model/store order. Existing look stays; drag is new. a473c8b56 applies clean, later ones need it first. | med | med | M | no |
| Indicator inputs nested in Indicator titles: follow-up fixes and tests | 4c6e75513 533e314a3 | NEW PORT | Fork already has the base, a2278194d (rc49 port) in status_line.rs. These two fix and test it. Edits settings/card.rs too (shared with compact inputs). | low | low | S | no |
| Monogram drawn for artwork a circle cannot hold | a842c971a | NEW PORT | ticker_icon.rs has only upstream edits (Bitstamp, KuCoin). Look change only for logos that did not fit, so a missing-logo case. Touches snapshot_studio/capture.rs. | low | low | S | no |
| Charts of very tiny and below-zero values; percentage box size and strategy percentages | 6d7d06388 1e2a7b62a 2ef085b21 | TOUCHES | Fix: coin priced in billionths no longer flat. Edits chart canvas, price scale, chart/kind.rs (applies alone), pine/strategy/broker.rs (protected: 20k trade cap; conflict check). | med | med | M | no |
| Formula symbols: engine, parser, bars, picker, watchlist, chart and panel names (BTCUSDT/ETHUSDT, (BTC/ETH)-TOTAL2) | 13c94d19b 92c7b11f8 37c6705e1 d99de9d19 0c0500f23 5c98c11df e69fcb883 a4b9e69db 2c57b6d3c 494fd6fb5 8e9938797 e00126530 643514c3f 93b651507 | NEW PORT | No formula crate dir in fork (path check). New market-core/market/formula (parse, bars, tests) and market/src/formula. Edits natives, venue, source, symbol picker columns, watchlist text and quote, MCP, work queue. 0c0500f23 changes how any market is named in chart menu and panels. Big, spans 14 commits. | high | high | L | N20 |
| Formula parser fixes: OKX swap ids, Hyperliquid spot, wrapped coins, ampersand tickers, arithmetic around venue prefixes, TradingView pair spelling | 1465d4d6d 06f0776db bb75a2532 c0db0d5d4 bb12a3619 0d38a7691 | NEW PORT | All edit formula/parse.rs and grammar (joined, coinbase, gate, kraken, kucoin, okx). Fork has KuCoin (24a46fcdb) and Bitstamp (4e3a7920c) from rc49, so these files exist but formula/ does not. Needs the engine row. | med | med | M | no |
| Formula safeguards: no extended price, no percentage across zero, alert and portfolio refusal, paper-order refusal over MCP, request charge | e556eb7a2 e7d63f8d0 378cae5ab 6c733b301 7e9e58919 a789ebacd a9c515b9c | TOUCHES | Edits alert draft and editor (protected: USD line alerts), watchlist quote, picker detail, sparkline, MCP paper tools, overlay align/scale, drawing/render.rs (protected R2 time slots), pine_studio/preview (check against N16a 5,000-bar default in 97480ec17). Needs the engine row. | med | high | M | no |
| Scripts name a pair the way TradingView does (COINBASE:BTCUSD, KRAKEN:XBTUSD); bare US tickers (AAPL, SPY); tokens from each venue listing | 67ed9c10a 39e34bacc 686510814 | NEW PORT | Fix for Pine scripts. Edits market-core venue.rs, host/pine/mod.rs and grammar files; first two edit formula/parse.rs so they need the engine row. Pine guide docs change. | high | med | M | no |
| Upstream CI pin and release cut | e06ff9e77 6dcd683df | SKIP | CI toolchain pin; version bump, CHANGELOG and deletion of changes/*.json fragments (fork keeps its own fragments). Not taken. | low | low | S | no |

## Notes on method

- Fork-touched files: files edited by fork-only commits (git log upstream/main..port/rc49-sync) were matched against each commit. Many fork-only commits are merges, so the list is wide; each row was checked by hand for a real fork change.
- git apply --check of each commit alone against port/rc49-sync: clean for the CI pin, the Bybit .P split fix and its live test, the webhook dead-code fix, the Toronto icon lookup, the first favorites commit and the percentage box commit. The rest fail alone, mostly because they depend on earlier rc50 commits (formula, popover, favorites) or on docs. This does not mean conflict with fork code. Port in the order given in port-plan.md.
- Upstream deleted changes/*.json at release. The fork keeps the fragments of the ported items for its own release notes.
