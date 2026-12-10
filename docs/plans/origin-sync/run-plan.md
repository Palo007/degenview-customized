# Overnight run plan: origin-sync steps 5 to 26

Owner answers: [owner-questions.md](owner-questions.md). Steps and commits: [port-plan.md](port-plan.md). Fork-only parts to keep on top of upstream: [fork-only/](fork-only/) (diff-*.md; "KEEP" items are re-added, "DROP" items go).

## Where the work goes
- Integration branch `port/origin-sync`, made from `main` (e737233eb). Owner R7 = B: after a wave passes tests and review, it is merged into `main` (fast-forward or merge commit) that night. Backup: `backup/main-before-origin-sync` = e737233eb.
- One branch per step, `port/origin-step<N>`, merged into `port/origin-sync` after its wave passes.
- Cherry-pick with `-x` in upstream date order. Drop hunks for files the fork lacks and say so in the commit. Locale files: regenerate, never hand-merge.
- No push, no PR.

## Who does what (cheapest model that works)
| Role | Agent / model | Runs cargo? |
|---|---|---|
| Coordinator | main thread (opus): starts helpers, checks one claim each, logs | no |
| Port helper (one per lane) | general-purpose / sonnet, in its own git worktree `../dv-<lane>` (59 MB each) | no (edit-only, rustfmt on own files) |
| Integrator (one per wave) | general-purpose / sonnet, in the main tree | yes, the only one |
| Review (one per wave) | built-in /code-review, level medium, on the wave diff | no |
| Fixes from review | the next integrator (sonnet) | yes |

Only one cargo runs at a time (one shared `target/`). Worktrees are never built.

## Waves
| Wave | Lanes in parallel (each lane = one helper, steps in order) | Build rounds |
|---|---|---|
| 1 | A: steps 5, 7, 8, 9 (markets, data) · B: step 6 (store) · C: steps 14, 15 (Pine check) | 1 |
| 2 | A: steps 10, 11 (Yahoo, biquote) · B: steps 16, 17 (Pine runtime) · C: step 13 (time axis) | 1 |
| 3a | A: steps 18, 19, 20, 12 (header, legend, crosshair, delayed marks) | 1 |
| 3b | A: steps 21, 22, 23 (drawings) | 1 |
| 4a | A: step 24 (Volume Candles) | 1 |
| 4b | A: steps 25, 26 (egui 0.37, Windows code) | 1 |

Lanes in one wave own disjoint file sets. A file both lanes need goes to the integrator.

## One build round (integrator)
1. Merge the lane branches into `port/origin-sync` in step order.
2. `cargo check --all-targets` and fix (repeat until clean).
3. `cargo build --tests`, then `cargo test -- --skip a_connection_to_this_machines_own_address_is_recorded_as_this_machine`.
4. `cargo clippy --all-targets` once.
5. Filter all output in a script: only "test result", FAILED, errors.
Build env: PATH and RUSTFLAGS from `run.bat` (w64devkit, mingw-shim).

## Disk
- Before each build: free space on C: must be 4 GB or more. If less: delete `target/debug/incremental`; if still less, `cargo clean`.
- After each wave passes: delete `target/debug/incremental`, remove the wave's worktrees (`git worktree remove`), delete old `target/*.log`.

## When something fails
- A step that does not compile after 2 fix rounds, or that needs an owner decision: leave its branch, log an owner question in the progress file, skip it and the steps that depend on it, go on.
- A test that also fails on `main`: note it, do not fix it.
- Never drop a fork-only part not listed as DROP in fork-only/.

## Done means
All waves merged into `main`, each reviewed, tests green, a list of skipped items, and a morning check list for the owner (screenshots to take).
