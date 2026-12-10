# Source logos

The marks in `assets/source_logos/` identify the provider a market's data comes from, in the symbol
picker, on chart cards and in watchlists. Each belongs to its owner and stands for that owner only:
Binance, Coinbase, OKX, Kraken, Bybit, Bitget, KuCoin, Gate.io, MEXC, Bitvavo, Bitstamp, Hyperliquid, CoinGecko, CoinMarketCap, DEXScreener, Alpaca, Tiingo, biquote, Polymarket and Kalshi. They are
not licensed under the application's GPL-3.0-only terms.

A new provider adds its mark here (one file named after the provider, `.svg` where the owner publishes one),
an arm in `ui::kit::source_logo::source`, and a line in this list. The OKX, Kraken, Bybit, Bitget, KuCoin, Gate.io,
MEXC, Bitvavo, Bitstamp and Tiingo files redraw the owners' marks as vectors. `kucoin.svg` is the owner's published compact mark with square corners.


| File | Source | Note |
| --- | --- | --- |
| `tradingview.svg` | TradingView | Placeholder monogram ("TV") drawn for this app in neutral gray. Not TradingView's mark; replace it only with the owner's published asset. |
| `yahoo.svg` | Yahoo Finance | Placeholder monogram ("Y!") drawn for this app in neutral gray. Not Yahoo's mark; replace it only with the owner's published asset. |
| `biquote.svg` | biquote | A plain stand-in (a white `bq` on near-black), not the owner's artwork: replace it with the published mark. |
