# N17 - Bybit inverse perpetuals: fork 085d49723 vs upstream 8182bf14e

**Verdict: NOT PARITY.** Upstream matches the fork on listing, prices, sockets, book and trades. It differs on one thing a trader sees: the **volume unit**. Fork shows BTC. Upstream shows US dollars.

Compared on branch port/rc49-sync (fork) and upstream 8182bf14e (read with git show, no build, no app run).

## Point by point

| Behaviour | Fork | Upstream | Same? |
|---|---|---|---|
| Symbol name | BTCUSD.P (perpetual in USD = inverse) | BTCUSD.P (same rule, via a Category enum) | Same |
| Listed markets | Inverse list: perpetuals only, no dated futures (BTCUSDH26 dropped) | Same: only InversePerpetual rows. Dated futures dropped | Same |
| Linear list | Unchanged | Unchanged | Same |
| REST / socket category | inverse for kline, tickers, instruments, book socket | Same | Same |
| Candle volume (history and live) | Base coin (Bybit "turnover" field). BTCUSD.P volume reads like BTC | Dollars (Bybit "volume" field, in contracts of 1 USD) | **Different** |
| 24h volume (watchlist) | Base coin, tagged "Base" (shown as a plain count) | Dollars, tagged "QuoteCurrency" (shown with $) | **Different** |
| Order book sizes | Dollar size divided by price = coin | Same | Same |
| Trade sizes (tape) | Dollar size divided by price = coin | Same | Same |
| Taker flow | Stays on linear BTCUSDT | Stays on linear BTCUSDT | Same |
| Liquidations | Linear socket only (file unchanged) | Linear socket only | Same |
| Open interest / funding | Not in either | Not in either | Same |
| Quote requests | Asks the inverse ticker list only if an inverse symbol is asked | Same, per category | Same |
| Mixed round (linear + inverse) | "complete" if any list is complete | "complete" only if all lists are complete | Minor, upstream is stricter |
| Market list cache key | Renamed to catalog_bybit_perpetual, so inverse shows at once | Keeps catalog_bybit_linear. A cached linear-only list can hide inverse up to 1 day after update | Minor |
| TradingView import BYBIT:BTCUSD.P | Not changed in 085d49723. Fork's TvSymbol::pair() does not cut the .P | pair() cuts the .P on every exchange, with a test for 6 exchanges | Upstream better |
| MCP tool text | Not changed | Says BTCUSD.P is inverse, volume in USD | Upstream better |
| Docs, README, change note | Change note says "volume in base coin" | Docs updated, change note says dollars | Differ (follows volume choice) |
| Tests | Unit tests for category, quotes, candles, book, listing | Same set, with dollar volume asserted | Equal coverage |

## You lose with upstream

- **Volume in coins.** Candles and the 24h volume of BTCUSD.P show dollars, not BTC. It no longer reads like BTCUSDT.P or spot BTC.
- **Same-unit volume across markets.** Volume indicators and Pine scripts that compare BTCUSD.P with BTCUSDT.P see two different units.
- **Plain count in the watchlist.** The fork shows a plain count (like BTC). Upstream shows a money value with the dollar sign.
- Your change note text ("volume in base coin") would need rewriting, in 5 languages.

## You gain with upstream

- **TradingView import of BYBIT:BTCUSD.P** reads its pair correctly (BTC / USD), and the .P fix works for every exchange, not only Bybit.
- **Fewer fork differences.** Later origin merges in the Bybit files stay easy.
- Stricter "complete" flag when linear and inverse quotes are mixed in one round.
- Origin docs and MCP search text already describe the inverse market.
- The dollar volume may match what TradingView shows for BYBIT:BTCUSD.P (upstream says so in a code comment). I could not check this. Please check it in the app.

## Port cost

- Files upstream touches: crates/market/src/bybit/{candle_stream,catalog,depth,klines,mod,quote_stream,quotes,taker_flow,wire}.rs, crates/market-core/src/market/grammar/{perpetual,pinned}.rs, src/model/tradingview/symbol.rs, src/mcp/market/tools.rs, three docs, README, changes/bybit-inverse-perpetuals.json.
- Conflicts: the fork's 085d49723 edits the same Bybit files, so a plain merge conflicts in all of them. The fix is simple: take upstream and drop the fork code. 
- Later fork commits on those files since 085d49723: Bitget, Hyperliquid, KuCoin, Bitstamp and "read joined pairs" commits touch the shared grammar and TradingView symbol code. They do not touch the Bybit inverse code. Fork's grammar/perpetual.rs and src/model/tradingview/symbol.rs already differ from upstream (git diff: 14 and 90 lines), so these two need a hand merge. Nothing in the fork builds on the fork's is_inverse() or category_of() helpers outside the Bybit folder.
- Also in the Bybit folder: fork liquidations.rs and the fork's other Bybit code do not use the inverse helpers, so they do not break.
- Keep-fork option: take upstream, then re-apply one small fork patch (candles use the "turnover" field for inverse, 24h volume uses turnover with VolumeKind::Base). About 3 places: quotes.rs ticker(), klines.rs parse_row, candle_stream.rs parse_kline, plus their tests and the change note. This keeps the fork look and still gets everything else.

## What to check in the app (owner runs it)

1. Open BYBIT:BTCUSD.P. Compare the volume bars with TradingView for the same symbol and timeframe. Is TradingView in dollars or in BTC? This decides the question.
2. Compare the watchlist 24h volume of BTCUSD.P with BTCUSDT.P. Same unit or not?
3. Search "BTCUSD" in the picker. Check that only perpetuals show, no dated futures.
4. Import a TradingView list with BYBIT:BTCUSD.P. Check that it finds the market (this fails or is wrong in the fork today, as far as the code shows).
5. Open the order book on BTCUSD.P. Sizes should be in BTC (both versions).

## Suggested decision

Fork rule says a different look or behaviour means the fork stays. This item is NOT parity, so options are: (A) keep the fork as it is; (B) take upstream and accept dollar volume; (C) take upstream plus the small fork volume patch above (long-term alignment, fork look kept). C fits the owner's wish best.
