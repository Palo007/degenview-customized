# Task: evaluate origin (upstream) changes against the fork

You are a senior agent. Work in `C:\Backup\CoDiNG\Trading\degenview` (fork: Palo007/degenview-customized). "origin" in the project rules means the git remote `upstream` (degenview/degenview). The git remote named `origin` is the fork itself.

## Read first
1. `CLAUDE.local.md` (project rules, both rules). They override everything below.
2. `AGENTS.md` and `docs/agent-guides/` for how to add markets, tests and changelog notes.
3. `docs/plans/origin-sync/appendix-commits.md` (the commit lists).
4. Memory notes: never launch the app or move the mouse (ask the user to open it); judge the user-visible change before overwriting fork code.

## Goal
Decide, feature by feature, what to take from upstream, what to keep from the fork, and what to replace. Reason for the replace rule: the fewer places the fork differs from upstream, the easier future upstream merges are.

## The two rules (summary; the full text is in CLAUDE.local.md)
- **Fork wins:** if upstream and fork differ in look or behaviour, the fork stays as it is. Never drop or replace a fork feature because "upstream has an equivalent".
- **Equivalent means converge:** if the same feature exists in both and, after evaluation, they are *equivalent in look and behaviour*, replace the fork's custom code with upstream's, so that future merges are easy. Example: "time axis past the newest bar" (fork: `time-axis-future`; upstream: `d23ec14` and related commits).
- If you are not sure they are equivalent, they are **not** equivalent. Fork stays. Put the item in the "ask the owner" list.

- **Lean to origin when it covers a fork feature (owner decision 2026-12-11):** long term, the owner wants to align with origin. When origin ships a feature the fork built for itself, do not stop at "not proven equal, keep fork". Check parity point by point (data, units, look, behaviour, tests). If not full parity, tell the owner in plain words what he loses and what he gains with origin's version, with a pick. The owner then decides. Never replace the fork code before that answer.

## Scope
Evaluate **Group A (partly in fork)** and **Group B (not found in fork)** in the appendix. Group B holds real new features, but some may be fork features built with other code. Check before you call one new.
Skip iCloud sync (Mac only) unless a change also touches shared code. Report skipped items in one line.

## Method (per feature, not per commit)
1. **Group** commits into features. Use the upstream release notes (`git show upstream/main:release-notes.json`, versions 0.6.0-rc.43 to rc.46) and commit messages. A feature often spans 5 to 20 commits.
2. **Find the fork twin.** Search `main` for the feature by behaviour, not by line text. Look at `changes/*.md` (fork change notes), `src/ui`, `src/model`, `crates/market*`. Candidates I already suspect:
   - time axis past newest bar (`time-axis-future`), crosshair and OHLC line (`pane-crosshair`, `tv-legend`), indicator rows (`indicator-value-labels`, `tv-legend`), Shift measure, Alt+R reset, header change (`6e00c467` already ported), Volume Candles (`volume-settings`), Windows window code (`remember-window-frame`, `fullscreen-*`), Bybit and Tiingo (fork has its own), drawings (`pane-drawings`, `drawing-keeps-last-look`), watchlist (`watchlist-move-top-bottom`).
3. **Compare** look and behaviour: read both code paths and their tests. Do not run the app. If you need a screenshot or a live check, write it as a request to the owner.
4. **Classify** each feature into exactly one:
   - **ALREADY**: fork has it, same behaviour. No action.
   - **EQUIVALENT, REPLACE**: same look and behaviour. Plan to drop the fork code and take upstream's.
   - **DIFFERENT, KEEP FORK**: fork differs on purpose or visibly. No port. Note what upstream does so the owner can see it.
   - **NEW, PORT**: no fork twin. Plan a port.
   - **NEW BUT TOUCHES FORK**: new, but it changes code or looks of a fork feature. Ask the owner.
5. **Rank by risk** for the port plan: data fixes and new markets first, then Pine fixes, then UI, then drawings (largest, about 17,000 changed lines in `src/ui`), then Windows window code.

## Output (write files, do not paste them in chat)
- `docs/plans/origin-sync/evaluation.md`: one table row per feature: name, upstream commits, fork twin (file or change note), classification, evidence (2 lines), effort (S/M/L), risk.
- `docs/plans/origin-sync/port-plan.md`: ordered steps for NEW, PORT and EQUIVALENT, REPLACE items, with the order, branch names and checks. Use one branch per step, as in the earlier `port/origin-step*` branches.
- `docs/plans/origin-sync/owner-questions.md`: only the items that need the owner. Each has two options at most, a short reason, and your pick.
- Final chat message: 15 lines or fewer. Counts per class, the top 5 risks, the link to the three files.

## Do not
- Do not edit source code, merge, cherry-pick or push in this task. It is evaluation only.
- Do not launch DegenView or move the mouse.
- Do not mark any fork feature LEFT, retired or dropped without the owner's answer, except in the EQUIVALENT, REPLACE class, and then only as a plan, not as an action.
- Do not rely on the "% in fork" number alone. It misses features built with other code.

## Checks before you finish
- Every commit in the appendix is in one feature row, or listed as test/format noise.
- Every EQUIVALENT, REPLACE row says which test or code shows the equivalence, and what look or behaviour you compared.
- Run `git status`: only files under `docs/plans/origin-sync/` changed.
