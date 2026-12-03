# Source logos

The marks in `assets/source_logos/` identify the provider a market's data comes from, in the symbol
picker, on chart cards and in watchlists. Each belongs to its owner and stands for that owner only:
Binance, Coinbase, OKX, Kraken, Bybit, Gate.io, MEXC, Bitvavo, CoinGecko, CoinMarketCap, DEXScreener, Alpaca, Polymarket and Kalshi. They are
Binance (also Binance Futures, which reuses `binance.svg`), Coinbase, OKX, Kraken, Bybit, Gate.io, MEXC, CoinGecko, CoinMarketCap, DEXScreener, Alpaca, Polymarket and Kalshi. They are
not licensed under the application's GPL-3.0-only terms.

A new provider adds its mark here (one file named after the provider, `.svg` where the owner publishes one),
an arm in `ui::kit::source_logo::source`, and a line in this list. The OKX, Kraken, Bybit, Gate.io,
MEXC and Bitvavo files redraw the owners' marks as vectors.
an arm in `ui::kit::source_logo::source`, and a line in this list. The OKX, Kraken, Bybit, Gate.io and
MEXC files redraw the owners' marks as vectors.

| File | Source | Note |
| --- | --- | --- |
| `tradingview.svg` | TradingView | Placeholder monogram ("TV") drawn for this app in neutral gray. Not TradingView's mark; replace it only with the owner's published asset. |
| `yahoo.svg` | Yahoo Finance | Placeholder monogram ("Y!") drawn for this app in neutral gray. Not Yahoo's mark; replace it only with the owner's published asset. |
