# Storage and sync guidance

See [iCloud Sync](../icloud-sync.md) and [Tabs and state](tabs-state.md) for feature details.

- **SQLite.** All user data through `store::Store` with bundled `rusqlite`. Market data kept for good (a
  rationed provider's downloaded history) is not user data and has a file of its own,
  `candle-archive.sqlite` beside the store (`store::candle_archive`, reached by venues through
  `degenview_market::ports::archive`); it is neither synced nor cleared with the caches. It is kept across builds, so its layout is stamped in `PRAGMA user_version` and a newer layout is refused untouched. Settings ▸ Tiingo shows its size and deletes its candles (`service::archive::delete_history_in_background`), keeping the record of requests. Document tables hold ordered `id/position/payload` JSON rows; `setting` and `window_group` hold keyed values.
- **Schema.** `Store::create_schema` is idempotent. No versioned migrations or legacy readers. Never overwrite a collection with empty data if any row fails to decode.
- **Derived state.** Decode entries individually with `Store::setting_entries`. Keep user-entered
  data strict. For an unreadable portfolio mark or stale-day entry, request a rebuild from
  its known start or first transaction. For an unreadable map, mark every portfolio with stored
  points stale from its first transaction. An unreadable entry must trigger work.

- **Derived state is read leniently.** What the app worked out about the person's data (the portfolio's unpriced marks, which say what to ask a venue again, and the days its history is stale from) is not the person's data: read it per entry with `Store::setting_entries` and decode each, so an entry this version cannot read costs that entry and never blocks a load. The reader stands in an entry that says only "rebuild this" (from the portfolio's first transaction, when the entry does not even say where its stretch began); a setting that is no map stands in for each portfolio that has stored points (a stale day, from the first transaction, so the history is asked for again). A derived entry that stays unreadable must never read as "nothing to do". What the person entered stays strict.
- **iCloud classification.** Classify every document table and `setting` key in `sync::record::policy`; unclassified data is local-only. Write via `replace_documents` / `set_setting`, which atomically queue sync uploads; never bypass with raw SQL. See [iCloud Sync](../icloud-sync.md).
- **Transactions.** A write of more than one statement goes through `Store::in_transaction`, never
  a hand-written `BEGIN` or `SAVEPOINT`. It takes the write lock before reading: a transaction that
  reads and only then writes is refused with `database is locked` at once when another process (the
  background alert service) is writing, whatever the busy timeout.
  Whatever decides what the write replaces or removes (a strict read, "is it still empty") is read
  inside the closure; before the lock another connection can still change it
  (`store::other_writer` tests this).
- **A write can wait on the UI thread.** It waits up to the 5 s busy timeout for another connection.
  The app's own writers hold the lock for milliseconds (measured on a 4 MB store on macOS: every
  snapshot save under 7 ms), so the long wait needs a hung process or an outside tool.
- **Writes a click must not wait for.** A write waits up to the 5 s busy timeout for another
  writer's lock, and holding the `SharedStore` mutex meanwhile stalls every reader of it.
  `store::deferred` (`set_setting_deferred` / `pending_setting`) applies a setting in memory at once
  and saves it on a thread with its own connection. Only the new tab's animation pause uses it so
  far; other settings are still written on the UI thread. A quit while a write waits loses it.
- **Cross-Mac IDs.** Portfolio and paper-trading IDs use per-Mac counters tagged per database (`sync::record::ids`). Engines must mint IDs below `2^24` (`model::ids::LEGACY_LIMIT`). Persist through `save_portfolio_ledger` / `save_paper_trading` or their hosts. `PaperHost` must never fill another Mac's orders until the user takes ownership.
- **Per-frame reads.** Use `store::frame_cache` accessors (`ChangeCached` or `ChangeCachedMap`).
  `ChangeStamp` combines `total_changes` and `PRAGMA data_version` to catch all writers,
  including sync and raw SQL. Reads inside transactions are never cached. A host caches
  higher-layer types (e.g. `net.proxy`) with `Store::change_stamp`; the store stays independent.
  Read the uncached form before editing and writing back.
- **Derived writes.** Only write marks, stale days or rebuilt points for a portfolio still in
  the store. A stale background ledger must never revive one deleted by sync.
  `move_to_new_device` preserves unreadable derived settings.
- **Pine Studio preview files.** `script_preview_inputs.json` (input values) and `script_preview_properties.json` (strategy Properties overrides, ids in `pine_studio::properties`, including the Bars count) and `script_preview_optimizer.json` (optimizer settings, keys in `pine_studio::optimizer`) in the data dir, all `pine_studio::inputs::InputsStore`, per script, saved 500 ms after an edit, local only. Strategy run history is `script_preview_history/<script>.json` (`pine_studio::run_history`, one file per script, versioned, local only, not synced; up to about 4.5 MB per script, see [Pine](pine.md#strategy-run-history)).
- **Reads a frame repeats.** A read the UI makes every frame goes through a cached accessor in `store::frame_cache`: `layout_index`, `pine_subscriptions_cached`, `webhook_endpoints_cached`, `muted_alerts_cached`, `webhook_delivery_summary`, `pinned_timeframes_cached` (the `timeframePicker.pinned` setting), `proxy_config_cached` (the `net.proxy` setting), `drawing_favorites_cached` and `favorites_bar_cached` (the `drawing.favorites` and `drawing.favoritesBar` settings), `pine_defaults_cached` (the `pine.defaults` setting), `default_chart_template_cached` (the `chart.defaultTemplate` setting, resolved to its look). Each keeps its value with a `ChangeStamp` (this connection's `total_changes` plus `PRAGMA data_version`) and rebuilds after any write, from any writer (sync, another connection, raw SQL); nothing read inside an open transaction is kept. Add a new per-frame read there (`ChangeCached`, or `ChangeCachedMap` for per-key answers) rather than calling the parsing read from `ui`. Code that edits and writes back reads the uncached form.
- **A derived entry belongs to a portfolio that exists.** The marks and stale days are written for the portfolios the store holds (`set_marks`), and a rebuild's points only for one it holds: the ledger a background write comes from may be older than a sync that deleted a portfolio, and must not bring it back. Moving the database to new hardware (`move_to_new_device`) leaves a derived setting it cannot read as it is.
