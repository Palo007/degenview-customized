# Plan: TradingView data source — verified against the code

Source design: [degenview-tradingview-source.md](../degenview-tradingview-source.md) (protocol,
Rust sketch). This file checks that design against the real tree (2026-11-19) and lists blockers.

## 1. Verdict

- **Legal: one hard blocker.** The owner must decide on TradingView's terms before anything ships.
- **Technical: no hard blocker.** Three small changes in shared code are needed (section 3).
- OpenChart is MIT ("Copyright (c) 2026 Longsurf, Inc."). Porting its logic and tests is allowed
  with attribution. Keep the copyright line in a comment in `protocol.rs`.

## 2. What the doc said, and what is true

| Doc claim | Real code | Status |
| --- | --- | --- |
| `MarketSource` has `fetch_klines`, `fetch_klines_range` (default error), `search_tickers` (default empty) | `src/service/mod.rs:149-173` | OK |
| `for_source` returns `&'static dyn MarketSource` | `src/service/mod.rs:179`, 13 arms | OK |
| `DataSource` has `plan` | `plan`, `serves`, `natives` are in `src/model/market/natives/mod.rs:185-208`, not `source.rs` | Path differs |
| `from_watchlist_slug` | `src/model/market/source.rs:63`, hard-coded `[DataSource; 13]` array | Must grow to 14 |
| `VENUE:SYMBOL` with two colons | `venue.rs:47` splits on the **first** colon (test `only_the_first_colon_splits`, `:121`) | Good: `TRADINGVIEW:NASDAQ:AAPL` → source TradingView, symbol `NASDAQ:AAPL` |
| `Keepalive` can echo `~h~N` | `ws.rs:57`: only `Frame` and `Text { ping, pong }` | **Gap** |
| Parser can write to socket | `live/mod.rs:50` `Parser = Fn(Frame) -> Option<(String, Kline)>`, no socket | **Gap** |
| Socket sends `Origin` header | `ws::connect(url, host, port)` (`ws.rs:25`) takes a URL only, no headers | **Gap** |
| Proxy applies | `ws::connect` dials via `proxy::dial`; HTTP via `net::agent::get_for` | OK, must reuse |
| No new crates | `tungstenite 0.30`, `ureq 3.5.1`, `serde_json` present | OK |
| Delayed-data badge | No delayed concept in the app. `WatchlistQuote` has a free-text note (`ui/watchlist/sidebar/tests.rs:634`) | New work |
| Volume off for indices | `provides_volume` is per **source**, not per symbol (`source.rs:115`) | Design gap |

## 3. Technical gaps (small, but in shared code)

1. **Custom headers on connect.** Add `ws::connect_request(request, host, port)` that takes a
   `tungstenite` client request (URL + `Origin`). Keep `ws::connect` as a thin wrapper. All other
   feeds stay the same.
2. **Heartbeat echo.** Add `Keepalive::Echo { prefix: "~h~", wrap: fn(&str) -> String }`, or let
   `Session` take an optional reply hook `Fn(&str) -> Option<String>`. Run it in the read loop
   before `on_frame`. The reply hook is more general; pick it.
3. **One socket per symbol.** `LiveFeed::connect(source, symbols, ...)` opens one `Session` for all
   symbols. TradingView needs one socket per symbol + timeframe. Give TradingView N sessions inside
   one `LiveFeed`, with a cap (say 8). Symbols past the cap poll `fetch_klines`.

Also:

- Subscribe frames must be pre-framed (`~m~len~m~...`). `subscribe: Vec<String>` can hold them
  as-is, but the `cs_` session id must be fresh on every reconnect. Build the list per connect, not
  once.
- `1S` cannot be shown: `Timeframe` starts at minutes. Natives: `1m 5m 15m 30m 1h 4h 1D 1W 1M`.
  Other intervals fold through `FoldPlan` (no new interval table).

## 4. Phases

Each phase ends with `cargo fmt`, `cargo clippy`, `cargo test`.

| # | Work | Files | Done when |
| --- | --- | --- | --- |
| 0 | **Owner decision** (section 6) | — | Written answer |
| 1 | Protocol core: framing (UTF-16 length), heartbeat, candle and status decode, error mapping. Port the 8 cases of OpenChart `protocol.test.ts` | `src/service/market/tradingview/protocol.rs` + `tests.rs` | Unit tests pass, no network |
| 2 | Shared net changes from section 3.1 and 3.2 | `src/service/net/ws.rs` | Existing feeds' tests still pass |
| 3 | History client: request-scoped socket, `create_series`, `modify_series` range, `request_more_data` paging, 15 s / 30 s timeouts, 5,000-bar cap | `tradingview/client.rs` | `#[ignore]` live test: BTC + AAPL, 1m/1h/1D, matches Binance for `BINANCE:BTCUSDT` |
| 4 | Search: HTTP GET via `net::agent`, strip `<em>`, expand futures contracts, dedupe, one 429 cooldown | `tradingview/search.rs` | Fixture tests pass |
| 5 | Wire in: `DataSource::TradingView` (slug `TRADINGVIEW`), `from_watchlist_slug` array to 14, natives entry, `for_source` arm, picker, `SourceLogo` + `docs/source-logos.md`, opt-in setting off by default with a disclosure line | see `docs/agent-guides/market-data.md` "Adding a provider" | Chart opens `TRADINGVIEW:NASDAQ:AAPL` |
| 6 | Live: per-symbol sessions (section 3.3), cap + polling fallback, delayed badge from `series_completed` | `src/service/market/live/tradingview.rs`, `live/mod.rs` | Live bar updates; delayed symbol shows a badge |
| 7 | Optional: signed-in session (cookies in `service::keychain`, `prodata` host, higher caps) | later | Only if owner says yes |

Phases 1, 3 and 4 do not depend on each other's code. They can run in parallel after phase 2.

## 5. Release impact

Adding a `DataSource` variant adds a new watchlist slug. Older builds read `TRADINGVIEW:...`
as an unknown prefix (`source` = `None`). If watchlists sync over iCloud, an older Mac may show or
drop those rows. Check `docs/icloud-sync.md` before phase 5. Per `AGENTS.md`, this is a
**MINOR release as a release candidate first** (`0.x.0-rc.1`) if it touches synced records.

## 6. Questions for the owner

1. **Terms of service (blocker).** The protocol is unofficial. The code must fake a browser
   `User-Agent` and `Origin`. TradingView may block it or object, and the README calls DegenView a
   TradingView alternative. Ship it opt-in and off by default, or do not ship it?
2. Delayed data: badge only, or also block alerts and paper trading on delayed symbols?
3. Volume for indices: show zero, or add a per-symbol "no volume" flag (new work)?
4. Signed-in session (phase 7): worth it?

## 7. Lower-risk alternative

OpenChart also has a `yfinance` provider (Yahoo). It covers stocks, indices and forex too. It is
also unofficial, but it is plain HTTP (no socket framing) and easier to build. Consider it if the
answer to question 1 is "no".
