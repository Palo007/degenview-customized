# Next Review Prompt — Ledger-Aware Fresh High-Accuracy Review (template)

> **Copy-paste this entire file as a single user message to start a new review cycle.**
> Replace every `{{placeholder}}` with concrete values for your project.
> The Example block at the bottom shows filled-in values for reference.

---

You are Prometheus, a planning consultant. Load the ulw-plan skill first — call skill(name="ulw-plan") and read it before anything else.

Context:
- Project root: C:\Backup\Tools\TTS
- Plan to review: C:\Backup\CoDiNG\Trading\degenview\.omo\plans\session-regular-extended.md (0 lines, N todos + F1-F4, patched 2026-11-19)
- Decision ledger (MUST READ FIRST): C:\Backup\CoDiNG\Trading\degenview\.omo\plans\session-regular-extended.review-ledger.md — §2 has 12 LOCKED decisions D1-D12 (D9 now 3-tuple `tuple[str,int,bool]` with `applied` propagation), §3 has full timeline (0 review cycles (first review)), §5 has exact patches
- Draft (for drift check): C:\Backup\CoDiNG\Trading\degenview\.omo\drafts\session-regular-extended.md (superseded-by plan — do not treat as source of truth)
- Today is 2026-11-19. Previous review (REVIEW-CLOSED (baseline)) was the expected baseline — a clean fresh review should match this or improve, not regress. See ledger §1 table and last history analysis for rating evolution; do NOT count lens-change as a flip-flop.

Your job — FRESH HIGH-ACCURACY REVIEW, ledger-aware:

1. Read the ledger §2 and treat D1-D12 as constraints. A finding that contradicts a LOCKED decision must be labeled `LT-1 (ledger tension)` and requires new code evidence (failing acceptance, changed file, disk mismatch) to count — otherwise it is a reviewer error, not a plan defect. Do not re-open D1-D12 without such evidence. Pay special attention to D9 (now 3-tuple with `applied` propagation) — do not flag the helper as 2-tuple. D6 is NFKC before explicit `clean_text` (not "before respell" generically).

2. Read the full plan file (0 lines) and verify every cited source anchor on disk: (reviewer must identify from plan). Report any fabricated/misplaced line numbers. Review nuances: path CWD-insensitive for benchmarks; preview endpoint returns 3 keys `{input, output, replacements}` so acceptances must use key-subset not exact-equality; validate_text truthiness is `assert ...[0]` not `is True` (numpy.bool_ risk); direction of line corrections matters; pytest.ini `[pytest]` vs `pyproject.toml [tool.pytest.ini_options]` — do not flag the pytest.ini form as wrong; benchmark scripts must be Path CWD-insensitive; heading levels `##` vs `###` must match plan intent; bypass header is always-emitted.

3. Dispatch TWO parallel read-only subagents (do not use category= — use subagent_type=):
   - task(subagent_type="metis", description="Metis gap analysis", prompt="TASK: act as Metis... DELIVERABLE: gap analysis grouped by CRITICAL/MAJOR/MINOR with line citations and one-line fix, split NEW vs LT-1. SCOPE: hidden intentions, ambiguities, AI failure points, digit→len precedence (step 0 digit precedes len≥5), NFKC count semantics (NFKC-only counts), threadpool pairing with applied propagation (single run_in_threadpool caps+respell), benchmark executability on pwsh (Path CWD-insensitive, no newlines in python -c), preview exclusion (3-key), word-list static-data vs runtime (D3 — not loaded), chunking helper reuse, plus review-specific nuances from §2 anchors. VERIFY: cite plan line numbers + source paths. CHECK ledger D1-D12 first.")
   - task(subagent_type="momus", description="Momus plan critic", prompt="TASK: act as Momus... DELIVERABLE: rigorous adversarial review against clarity/verifiability/completeness/decision-complete, per-todo PASS/PASS WITH MINORS/FAIL, findings with severity + line citation + repair, split NEW vs LT-1, overall verdict. SCOPE: TL;DR↔Scope↔Todos↔Success alignment, acceptance executability (every python -c / pytest / httpx / curl must be runnable on Windows pwsh without newlines in python -c), parallelization (matrix vs per-todo Wave), Must NOT have guardrails, evidence paths (.omo/evidence/.../task-*.log), plus review-specific nuances. VERIFY: cite plan lines + source paths. CHECK ledger D1-D12 first.")
   - If available, also run the independent Oracle high-accuracy review in parallel and label its findings separately.

4. To consider today's history, also run:
   - session_search(query="session-regular-extended", limit=20)
   - session_list(limit=20)
   - glob for continuation files via glob(pattern="**/*.json", path="C:\Backup\Tools\TTS/.omo") — then read 3-5 samples to confirm no product-code edits occurred (plan mode sticky was honored; all should be idle/empty, no code file writes)
   Summarize whether this fresh review finds NEW CRITICALs vs only LT-1 tensions vs PASS. Use ledger §3 rating evolution as baseline. A new CRITICAL on the same file is latent only if you can cite new executability evidence; otherwise it is a false alarm.

4a. Rating flip-flop guard — apply the guard from # Flip-Flop Guard (reusable, ≤8 content lines)
Build a 1-table rating evolution from ledger §3 + session_search hits and answer explicitly:
| Decision | Cycle N | Cycle N+1 | Verdict |
(a) Repeated opposite findings on SAME locked decision (D1-D12) causing PASS↔FAIL oscillation? Y/N — if Y, list decision + sessions.
(b) Was a prior lens-change (e.g. `no CRITICALs → 4 CRITICALs`) counted as a circle? Label **latent discovery (template vs executability lens), NOT flip-flop** — do NOT count lens-change as circular re-litigation.
(c) Within-cycle opposite findings (e.g. Metis 1 MAJOR vs Momus PASS on same file) are **expected MINOR divergence**, label `within-cycle split, MINOR-only`.
Flip-flop check: repeated opposite findings causing PASS↔FAIL oscillation? Y/N — if N, state "No repeated opposite findings — Cycle-N→M was latent-discovery, within-cycle splits are MINOR-only".
 verbatim. Build a 1-table rating evolution from ledger §3 + session_search hits and follow the guard's Y/N checks exactly.

5. Synthesize both subagent outputs into one report:
   - Overall verdict: PASS / PASS WITH MINORS / CONDITIONAL PASS / FAIL
   - Anchor table (one row per cited anchor, ✓/WRONG) — include any config-form nuances (e.g. pytest.ini vs pyproject.toml)
   - Per-todo verdicts (PASS/PASS WITH MINORS/FAIL)
   - Fix list ordered by severity, each marked [NEW] or [LT-1] with ledger D-reference if LT-1
   - Explicit statement: "Ledger check: D1-D12 re-litigated? Y/N — if Y, list LT-1 items"
   - Explicit statement: "History check: Today's circle check: new CRITICALs found? Y/N — if N, declare REVIEW-CLOSED and recommend $start-work without further cycles"
   - Explicit statement: "Flip-flop check: repeated opposite findings causing PASS↔FAIL oscillation? Y/N — if Y, table the repeated decision; if N, state 'No repeated opposite findings — rating stable since ledger; Cycle-N→M was latent-discovery, within-cycle splits are MINOR-only'"
   - Cycles overview table (ALL cycles incl. this run — built from ledger §3 + §5, severities recalibrated: MAJOR only if the worker would fail or go wrong, else MINOR):
     | Cycle | Date | Reviewers | Verdict | C / M / m | NEW vs LT-1 | Novelty |
   - Explicit statement: "Stop check: 2 consecutive cycles with 0 new CRITICALs? Y/N — if Y, declare REVIEW-CLOSED and recommend $start-work without further cycles"
   - Keep the final report under ~100 lines plus the verdict tables. Keep subagent outputs as CLAIMS until you verify line numbers yourself.

Constraints: You are a PLANNER — never edit product code. You may read and you may propose plan-ledger patches. Do not re-derive decisions already locked in D1-D12. Keep the final report under ~100 lines plus the verdict tables.

Today's date is 2026-11-19. The plan's last patch already applied at 2026-11-19 — so a clean fresh review should return PASS or only LT-1 tensions + at most MINOR divergence (Metis stricter). If it returns new CRITICALs, they are genuine latent defects requiring new executability evidence — not a circle.

---

<!-- Example values block — fill in your concrete values here before copy-pasting -->
<!-- ``` -->
<!-- Example values (concrete, for reference only): -->
<!--   project_root:      C:\Backup\Tools\TTS -->
<!--   plan_path:         C:\Backup\Tools\TTS\.omo\plans\all-caps-normalization.md -->
<!--   line_count:        170 -->
<!--   todo_count:        7 -->
<!--   date:              2026-08-31 11:25 for Review-8 MJ-1+M1-M6 -->
<!--   ledger_path:       C:\Backup\Tools\TTS\.omo\plans\all-caps-normalization.review-ledger.md -->
<!--   locked_count:      12 -->
<!--   draft_path:        C:\Backup\Tools\TTS\.omo\drafts\all-caps-normalization.md -->
<!--   today:             2026-08-31 -->
<!--   previous_verdict:  Review-8, 11:25, CONDITIONAL PASS (0 CRITICAL, 1 MAJOR, 5 MINOR, 0 LT-1) via Metis ses_fa8829e3 + Momus ses_fa87788c + Oracle ses_fa87336 -->
<!--   review_cycle_ids:  8 review cycles (Review-1 through Review-8) -->
<!--   slug:              all-caps-normalization -->
<!--   anchor_list:       app.py:279-294/391-413/721/739-782/814-847/322-335/342-382, jobs.py:36-82, static/index.html:449/460/659/699/732/473/1015, speak_clipboard.py:243/256, respelling.py:28-29/136-146/163-167, README.md, tests/ -->
<!--   flip_flop_guard:   NEW — from last history analysis -->
<!-- ``` -->

---

## What changed vs v8 prompt (delta)

- **Placeholders:** all concrete paths, counts, and dates replaced with `{{}}` placeholders — no project-specific leakage outside Example blocks.
- **Plan metadata:** `0 lines, N todos + F1-F4, patched 2026-11-19` — reviewer checks current line/todo count against plan state.
- **Ledger D-count:** `D1-D12` parametrized — D9 3-tuple `tuple[str,int,bool]` with `applied` propagation, D6 NFKC before `clean_text` both retained.
- **Step 1:** D9 tuple[str,int,bool] + D6 NFKC ordering before `clean_text` retained; LT-1 tension labeling retained.
- **Step 2:** 9 nuances retained: pytest.ini `[pytest]` vs pyproject, digit probe `PRM423GDDML2354`, Path CWD-insensitive, heading `##` vs `###`, bypass header always-emitted, preview 3 keys, truthy `assert ...[0]` not `is True`, 734→732 direction, D9 3-tuple.
- **Step 3:** `subagent_type="metis"` and `subagent_type="momus"` retained; split NEW vs LT-1 retained; review-specific nuances injected from placeholder.
- **Step 4:** `session_search(query="session-regular-extended" limit=20)` + `session_list` + `glob` retained; circle detection and rating evolution baseline retained.
- **Step 4a:** `# Flip-Flop Guard (reusable, ≤8 content lines)
Build a 1-table rating evolution from ledger §3 + session_search hits and answer explicitly:
| Decision | Cycle N | Cycle N+1 | Verdict |
(a) Repeated opposite findings on SAME locked decision (D1-D12) causing PASS↔FAIL oscillation? Y/N — if Y, list decision + sessions.
(b) Was a prior lens-change (e.g. `no CRITICALs → 4 CRITICALs`) counted as a circle? Label **latent discovery (template vs executability lens), NOT flip-flop** — do NOT count lens-change as circular re-litigation.
(c) Within-cycle opposite findings (e.g. Metis 1 MAJOR vs Momus PASS on same file) are **expected MINOR divergence**, label `within-cycle split, MINOR-only`.
Flip-flop check: repeated opposite findings causing PASS↔FAIL oscillation? Y/N — if N, state "No repeated opposite findings — Cycle-N→M was latent-discovery, within-cycle splits are MINOR-only".
` placeholder for the rating flip-flop guard — 3 explicit Y/N checks under 8 lines.
- **Step 5:** 6 output lines retained: overall verdict, anchor table, per-todo verdicts, fix list, ledger check, history check, flip-flop check.
- **No hardcoded project paths** outside Example values fenced block.
