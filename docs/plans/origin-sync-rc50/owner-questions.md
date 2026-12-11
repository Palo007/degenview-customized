# Owner questions: origin-sync rc.49 to rc.50

Four new questions. Each has two options, a short reason and my pick. Nothing below is done until you answer. Evidence: [evaluation.md](evaluation.md).

## Not asked again (answers applied)
- Yahoo client with fork extras (Q2 B, R1 A), new markets (Q12 A, Q13 A), and the rc49 answers N12 to N16 (including N16a 5,000 bars): the rc50 rows follow them.

## N17. Bybit inverse perpetuals (8182bf14e)
The fork already lists BTCUSD.P with its own code (085d49723, 5 Dec). Upstream built the same feature again on 10 Dec in different code. I cannot prove the candle volume and 24h volume are the same, so it is not "equivalent".
- A: keep the fork code. Take only the TradingView .P split fix (separate row).
- B: replace the fork code with upstream's, after you check BTCUSD.P volume and order book in the app.
- Pick: **A**.
- **Owner answer (2026-12-11): B. Take upstream as is (dollar volume), after the parity check [n17-bybit-inverse-parity.md](n17-bybit-inverse-parity.md). Owner compares BTCUSD.P volume with TradingView once.**

## N18. Watchlist extended price (134e4adf1 522b3b2b4 07a04eda4)
Now a row shows an extended-hours dot with a tooltip (this is upstream's rc41 code, not a fork change). Upstream now shows the extended price under the last price, its move under the change column, and an optional Ext column. The look of every US stock row changes.
- A: keep the dot only; take no part.
- B: take upstream's rows and the Ext column.
- Pick: **B**.
- **Owner answer (2026-12-11): B.**

## N19. Script settings popover size (48a554834 8279e468d df3cd11bf 830dd1c5e)
Upstream makes the popover grow with the window, use the full height, keep clear of the tab strip, and stay open when its height changes. The fork edited this popover (input points, settings preview).
- A: keep the fork size and place.
- B: take upstream's size rules; the fork input points and preview stay.
- Pick: **B**.
- **Owner answer (2026-12-11): B.**

## N20. Formula symbols as one feature (14 commits plus 13 fixes)
Chart a formula such as BTCUSDT/ETHUSDT. New and large (new crate directories, about 4,000 lines). It also changes how every market is named in the chart menu and panels (0c0500f23) and adds a description column entry in the picker.
- A: port all, as the last steps (9a to 9c).
- B: skip the whole feature; keep only the script pair fixes in a smaller form.
- Pick: **A**.
- **Owner answer (2026-12-11): A.**
