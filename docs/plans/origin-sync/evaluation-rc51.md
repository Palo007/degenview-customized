# Origin sync after rc.50 (evaluation, 2026-12-11)

Range: upstream `fb8facb36..399475b34` (78 commits, +42k lines). Read-only evaluation. Nothing ported.

| # | Feature | Upstream commits | Class | Effort / risk | Pick |
|---|---|---|---|---|---|
| 1 | Custom data: own series as `CUSTOM:CODE` (files, CSV, Parquet, SQLite, Postgres, web API, WebSocket, push API, Settings > Data Sources, Pine, alerts, MCP, formula legs) | `8b1772504`..`7f17fdd21`, PR #1333, #1324 | NEW, TOUCHES FORK | L / M | Port in steps; owner choice on Postgres+Parquet |
| 2 | Drawing pointer parity (select on press, Ctrl-click multi select, Ctrl-drag copy, pick by label) | `e8ea8bbc1` `540b68c0e` `61020c5a4` | DIFFERENT, KEEP FORK (ask) | L / H | Owner decides |
| 3 | Channel width handle up/down cursor | `9576816f5` | NEW, TOUCHES FORK | S / L | Hand port, optional |
| 4 | Position handles, rotated rectangle arrow | `769045109` | NEW, TOUCHES FORK | M / M | Hand port after check vs fork position work |
| 5 | Position stop/target stay on their side of entry | `f887a6c3e` | NEW, PORT | S / L | Take |
| 6 | Watchlist session icon (pre/post/night) + tooltip | `835c67bb3` `37b411227` `28c540f44` `a3751127e` | NEW, TOUCHES FORK | M / M | Owner decides (changes fork extended row look) |
| 7 | Watchlist "Ticker Symbol" display option per list | `c16e0befa` `3812f5221` | NEW, TOUCHES FORK | M / M | Take (off by default, look unchanged) |
| 8 | Alpaca after-hours IEX trade not read as close | `457a36457` | DIFFERENT code (fork quotes.rs differs) | S-M / L | Hand port if the fork has the bug |
| 9 | Yanked owned_ttf_parser 0.25.1 -> 0.25.3 | `82f2f533e` `4815c6463` `402425da8` | NEW, PORT | S / L | Take: `cargo update -p owned_ttf_parser --precise 0.25.3` |
| 10 | Pine resolver returns VenueSymbol | `071cafb87` `a3f6beeba` | SKIP (refactor fork lacks) | - | Skip |
| 11 | Test and CI noise for custom data | `40da77ecb` `2bbcd1709` `79cdb47d7` `56e26ff52` | SKIP unless #1 is ported | - | With #1 |

## Evidence (short)
- #1: no fork twin (`git grep` main). 211 existing files touched (+13.5k/-1.1k). Hot spots: `src/ui/watchlist/rows.rs`, `src/workspace/chart/mod.rs`, `src/model/alert/engine.rs`, `src/host/pine/security_cache.rs`, `src/mcp/tools.rs`, symbol picker. New deps: parquet (zstd, brotli, lz4, snap), tokio-postgres, rfd, rustls-native-certs. `99de44f61` only edits the new data-core crate.
- #1 steps: 0 tradability `8b1772504`; 1 data-core + sqlite crates; 2 CUSTOM market, import, Data Sources, inspector; 3 live, charting, picker (most conflicts); 4 Pine, alerts; 5 web, WebSocket, push; 6 Postgres, Parquet (heavy, can wait); 7 MCP, docs; 8 formula legs; 9 locales.
- #2: every commit fails `git apply --check`. Fork has no `Press` model, picks on click; fork `src/ui/kit/click.rs` (untracked) reads the release point, upstream reads the press point. Touches fork marquee, middle-click remove, drag-axes-while-drawing, pane drawings.
- #6: fork has `SessionMode` (`crates/market-core/src/market/session_mode.rs`) but no watchlist session icon. Rewrites ~200 lines of `rows.rs`.
- #8: fork `crates/market/src/alpaca/quotes.rs` has no Blue Ocean night path; patch needs a hand port.

## Owner questions
1. Custom data: A) port all steps except Postgres+Parquet now, those later (pick). B) port all, bigger app and build.
2. Drawing pointer (#2): A) keep fork feel, take only #5 (pick for now). B) move to TradingView-like pointer, after a point-by-point parity check.
3. Watchlist session icon (#6): A) keep fork dot (pick). B) take the icon.
