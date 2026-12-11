# N8 parity: upstream invert scale and volume colours against the fork

Verdict: NOT PARITY. Alt+I is close to parity (upstream is a small superset). Volume is NOT parity: upstream has 3 volume settings, the fork has about 12.

Compared: fork `port/rc50-sync` and `upstream/main` (commits 4200d0d2c 2bf15ba6f e28839638 29cd15be6 6b46f8bb2). Read only. The app was not run. Checks are by code and grep.

## Alt+I (invert scale)

| Behaviour | Fork | Upstream | Same? |
|---|---|---|---|
| Key Alt+I, corner-menu row "Invert scale" | Yes (`SCALE_INVERT`, `scale_menu.rs`) | Yes | Same |
| Flag lives in the price scale (`PriceScale::inverted`), drawings, alerts, clicks follow | Yes | Yes | Same |
| Drag direction, margins swap | Yes (`navigation`, `view.rs`) | Yes | Same |
| Drawing fixes (positions size toward profit, patterns) | Yes (in `ui/drawing/layer`) | Yes | Same |
| Saved per chart | Key `price_inverted` | Key `scale_inverted` | Different key name |
| Switch in Settings > Appearance | No | Yes | Upstream only |
| Columns hang from the top, areas fill to the bottom | No code found (`series.rs`) | Yes (`series.rs`) | Upstream only |
| Pine above-bar / below-bar markers keep their price side | No code found (`ui/pine/chart_render.rs`) | Yes (5 places) | Upstream only |
| Snapshot images, snapshot studio | No | Yes | Upstream only |
| Part of the layout fingerprint (`ChartContext`) | No | Yes | Upstream only |
| Tests | 4 small ones | 245-line `invert_scale_tests.rs` (each chart type, both ways), grid tests, settings tests | Upstream more |

Note: the fork's `docs/price-scale.md` already describes the upstream behaviour (Pine, columns, Appearance switch, `scale_inverted`) but the fork code does not do it yet. The doc is ahead of the code.

## Volume

| Behaviour | Fork (own dialog) | Upstream | Same? |
|---|---|---|---|
| Where you set it | Volume dialog: open from the legend, indicator pick or context menu. Tabs Inputs, Style, Visibility. Cancel / OK, live preview, one undo step | Settings > Indicators > Volume Bars card. No dialog | Different place |
| Volume bars on/off | Yes | Yes (switch) | Same |
| Rising and falling colour | Yes, with opacity (colour picker with alpha) | Yes, own line per colour, Reset at right edge, grey while default, picker snaps to whole pixels | Same function, upstream nicer UI |
| Default colour (follows chart colours at 89/255 opacity) | Yes | Yes (same 89) | Same |
| Colour by previous close | Yes | Yes (switch row) | Same |
| Volume MA line on/off | Yes | No | Fork only |
| MA length (1-500) | Yes | No | Fork only |
| MA colour, width, dash | Yes | No | Fork only |
| MA value in status line | Yes | No | Fork only |
| Show on which timeframes (Visibility tab) | Yes | No | Fork only |
| Defaults menu: Reset settings, Save as default, Remove my default | Yes. Saved in the store, synced between devices. New Volume indicators start from it | No | Fork only |
| Per chart or global | Per chart. Default is global | Per chart only | Fork more |
| Saved in layouts | Yes, nested `indicators.volume` | Yes, 3 flat keys `volume_up`, `volume_down`, `volume_by_previous_close` | Different shape |
| Pine / other indicators | Own settings, no link | No link | Same |
| Volume Candles chart type, volume-profile drawings | Not touched by either | Not touched | Same |

## You lose with upstream

- The Volume MA line: no moving average of volume at all, no length, colour, width, dash.
- The MA value in the status line.
- Per-timeframe visibility of volume (for example volume only on daily and up).
- The Defaults menu: you cannot save your volume look once and get it on every new chart. Reset to your default is gone.
- The Volume dialog with Cancel, live preview and one undo step. Upstream edits apply at once in Settings.
- The synced "volume default" setting (it stops syncing).
- Open volume settings from the legend gear: it would open Settings instead, or nothing.

## You gain with upstream

- Alt+I on every chart type is checked and tested; Pine markers stay on the right price side; columns hang correctly; snapshots and the Appearance switch work.
- Volume colours sit in Settings next to the Volume Bars switch, with Reset per colour. Cleaner for new users.
- Fewer fork-only files; later upstream merges are easier (about 574 + 49 + 211 lines of fork code gone).
- The two rc50 items that wait (`4c6e75513`, `533e314a3`) and the watchlist docs / name_beside code get `card::card_below` and `color_sub_row`. These helpers can be taken without replacing the dialog.

## Saved layouts (migration risk)

- Volume: a fork layout has `indicators.volume = {ma_length, growing, falling, show_ma, ...}`. Upstream has no such field. The reader ignores it (no `deny_unknown_fields` found), so layouts still open. But every chart silently loses its MA, custom colours and colour-by-previous-close. No migration upstream. A converter (growing to volume_up, falling to volume_down, previous close flag) is about 15 lines; the MA parts cannot map.
- Alt+I: fork key `price_inverted`, upstream `scale_inverted`. If you take upstream as is, every chart you saved inverted opens upright. Fix: one line `#[serde(alias = "price_inverted")]` on the upstream field. Layout sync between fork builds is safe with the alias.
- The saved default in the store (`volume_default`, synced) would be orphaned: harmless data, no reader.

## Port cost

- Take upstream whole (A): 58 files in the first commit plus 4 small ones. Fork has diverged in the same files (`indicators/mod.rs`, `card/frame.rs`, `card/paint.rs`, `settings/*`, `shortcut.rs`, `scale_menu.rs`): expect conflicts in about 15 files. Must delete or rewire `volume_dialog.rs`, `workspace/pine/volume.rs`, `store/volume_default.rs`, sync policy line, `ConfigureVolume` action (legend, indicator pick, context, grid). Needs the strong-rule owner OK: it removes fork features.
- Option C (below) is far smaller.

## Pick

Option B (keep the fork Volume dialog) for volume. Do not take upstream's volume replacement: it removes 6 fork features and gives only a nicer colour row.

Option C (recommended): keep the fork Volume dialog and Defaults, and take upstream's useful parts on top:
1. UI helpers `card::card_below`, `color_sub_row`, colour-picker whole-pixel snap and reset-at-edge (from e28839638, 29cd15be6, 6b46f8bb2): about 130 lines in 5 files (`settings/card.rs`, `settings/style.rs`, `kit/color_picker/*`). Low conflict. Unblocks rc50 `4c6e75513` and `533e314a3`.
2. Alt+I extras: Appearance switch (about 25 lines), Pine marker side (about 50 lines in `chart_render.rs`, but that file differs by 4000 lines, so a hand port), column/area handling (about 20 lines in `series.rs`), snapshot (about 10 lines), layout fingerprint (about 10 lines), plus the invert tests (about 250 lines, copy). Medium cost, mostly one hand port in `chart_render.rs`.
3. Optional: show the fork's growing / falling colours as colour rows in Settings > Indicators, bound to `indicators.volume.growing/falling`. Small (about 40 lines). Both screens then edit the same value.
4. Keep the key `price_inverted` and add `#[serde(alias = "scale_inverted")]` so a later upstream layout still opens. No migration.

Fork stays exactly as it is in look and behaviour (strong rule). Owner decision needed only if he wants A.
