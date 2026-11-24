# Phase 5 mirror gaps: OpenChart co-pilot vs DegenView

Read-only study, 2026-11-23. OpenChart paths are under `C:\Backup\CoDiNG\Trading\openchart`; degenview paths under the repo root. Sizes: S under a day, M a few days, L a week or more. Line numbers are from a quick read, not a full audit.

Short version: the pane skeleton is mostly there (title menu, usage row, Worked-for block, tool rows, slash commands, model and effort chips). The big gaps are on the chart (a **news note** drawing with sources, sentiment, favicons and an expandable card) and in the agent (**no web access**, because `--tools ""`; no web-source model).

## 1. Pane (during a conversation)

| Element | OpenChart | degenview now | Gap | Size |
| --- | --- | --- | --- | --- |
| Header: title, chevron menu, close | `app/src/features/agent/components/agent-panel/agent-panel.tsx:127` (title near :172, close `XIcon` :247); `sessions/session-picker/session-picker.tsx:30` | `src/ui/copilot/mod.rs:199` `header_bar`, `session_menu` :258 (rename, chats, new) | None of substance. Close exists as the tab/pane close; check it matches (x at right) | S |
| Usage row "Context 237.0k / 1.0M — long · sonnet: 610.0k · $0.3145" | `agent-view/session-usage-bar.tsx:48-130` (warn above 200k, window size from model limit, per-model table popover :94-128); `app/src/lib/agent/session-usage.ts:5` | `src/ui/copilot/usage.rs:85` `row`, `src/model/copilot/usage.rs:112-124` (`Context 45.2k — long · Sonnet 80.1k · ≈$0.12`, orange when long) | Missing: "/ 1.0M" context window (needs model limit), exact dollar figure style (`$0.3145`; ours is "≈$ reference"), hover table with input/output/cache per model. Lower-case model names ("sonnet:") are cosmetic | S |
| User bubble, right-aligned | `thread/transcript/transcript.tsx:318` | `src/ui/kit/chat.rs:7` `user_bubble` | None | - |
| "Worked for 53s ▾" collapsible | `thread/transcript/working-trace.tsx:15-70` (open while running, folds on completion, keeps manual toggle) | `src/ui/copilot/transcript.rs:283-301` `working_label`, `working_block` | Verify fold-on-complete and manual-toggle reset match; otherwise present | S |
| Assistant text between tool runs | `transcript.tsx` + `markdown/` | `transcript.rs:143` `assistant` via `kit::markdown_view` | None for text; check heading (`## What moved NVDA`) and lists render the same | S |
| Inline source citations in replies | `transcript/markdown/inline-citation/inline-citation.tsx`; `server/agent/contracts/parts/evidence-part.ts:51` (`WebSearchEvidenceSource`: title, url, hostname, faviconUrl) | None | New message part for web sources and a citation chip in markdown | M |
| Reply actions (branch/fork, copy, retry) | `transcript/branch-action.tsx:8` | `src/ui/copilot/mod.rs` session menu only | No per-reply fork or copy. Not in the screenshot; optional | M |
| Question card (AskUserQuestion) | `components/question-card/question-card.tsx:26` | Approval card only (`transcript.rs:81`) | Out of the screenshot; defer | M |
| Dig-in / quote selection | `components/dig-in`, `components/quote` | None | Out of the screenshot; defer | L |

## 2. Tool rows

| Element | OpenChart | degenview now | Gap | Size |
| --- | --- | --- | --- | --- |
| Row: chevron, label, mono argument chip, green check; expandable | `thread/transcript/agent-parts/tool-call/tool-call.tsx:28-70` (chip: `font-mono text-[11px] rounded bg-foreground/[0.06]` :65; Collapsible :43; `CheckIcon`) | `src/ui/copilot/transcript.rs:435-543` `tool_card`: spinner/check/x icon, label, argument shown as plain tertiary text via `query_of`, click to open Request/Result mono blocks | Argument is plain text, not a chip (rounded fill, mono). No leading chevron that rotates. Both small restyles. Check `query_of` picks `query`, `url`, and "drawing" like the screenshot | S |
| Labels: "ToolSearch", "WebSearch", "Search symbols", "Read resource", "Market data: NVDA", "WebFetch", "Mutate resource" | tool titles come from each tool's `result("Mutate resource", ...)` e.g. `server/agent/tool/tools/resource-mutate.ts:55`; `resource-read.ts`, `symbology-search.ts`, `market-data.ts` | `transcript.rs:544` `tool_label` strips `degenview_` and spells words ("Get candles") | Native tools (WebSearch, WebFetch, ToolSearch) show their raw name already; fine. Need a label for the new news-note tool and "Market data: SYMBOL" style suffix chip | S |
| Group of rows folded behind "Worked for" | same as pane table | present | none | - |
| Tool needing approval | `server/agent/permission`; webfetch asks via `common/models/src/providers/claude-code/binding.test.ts:386` (permission "webfetch", pattern = URL) | `transcript.rs:81` approval card, `src/mcp/session/approvals.rs` | Approval exists for chart tools only; web tools would need an approval route (see section 5) | M |

## 3. Composer

| Element | OpenChart | degenview now | Gap | Size |
| --- | --- | --- | --- | --- |
| Placeholder "Ask anything, or @ a workspace file" | `composer/composer.tsx:67` | `src/ui/copilot/composer.rs:75` "Ask about markets or trading" | Text only; becomes "Ask anything, or @ a chart or script" if @ lands | S |
| "+" button (attachments) | `app/src/features/agent/components/attachment`, `composer/composer-controls.tsx:12` | none | Image/file attachment. The CLI path accepts images over stream-json; not needed for news notes | M |
| @ mentions of workspace files | `composer/workspace-file-mentions.tsx` (filenames only, no contents read), `composer-trigger-popover.aui.tsx` | none; slash popup exists (`composer.rs:156-231`, `src/model/copilot/composer.rs`) | degenview has no workspace file tree. Meaning must be chosen: Pine scripts, saved layouts, watchlists, open charts (open question 3) | M |
| Model button "Sonnet 5.5 Default ▾" with logo | `model-picker/model-picker.tsx:36,75` | `composer.rs:231-339` model chip + effort chip, list from CLI (`src/service/llm/claude_code/models.rs`) | No provider logo; label shape "Name Default". Small | S |
| Workspace/project button "default ▾" | `workspace-picker/workspace-picker.tsx:27` | none; the copilot is bound to the tab's chart | Probably map to degenview Workspace (`list_workspaces` exists) or leave out | S-M |
| Round send button | `composer.tsx` | send via icon in `composer.rs` (check round) | Verify shape only | S |

## 4. Chart drawings (the news note)

OpenChart model: `type: "annotation"` drawing, `common/chart-core/src/drawing/types.ts:157-185`: `time` (epoch seconds), `title` (pill), `body` (card text), `sources[] {title, url}` (http(s) only), `sentiment` in [-1, 1], optional user `labelAnchor`, `anchors: []` (position derived from `time`). Created by the model through `resource_mutate` with resource "drawing" (`server/agent/tool/tools/resource-mutate.ts:48`, schema `server/resources/drawing/entity.ts`). Layout and paint: `common/chart-core/src/annotation/` (`layout.ts` 2007 lines, `render.ts` 683 lines: `paintPill` :415, `paintSourceBadges` :212, `paintLeader` :129, `resolveAnnotationSentimentColor` :77, `paintExpandAffordance` :368; rules in `INVARIANTS.md`). Card: `app/src/features/chart/components/annotation-card.tsx` (sources block :143-170 "3 sources"). Favicons: `app/src/features/chart/components/annotation-source-badges.tsx` (one query per hostname, `staleTime: Infinity`) and `server/favicon/favicon.ts` (fixed provider `icons.duckduckgo.com/ip3/<host>.ico`, 5 s, no redirects, image MIME check, data URL).

| Element | OpenChart | degenview now | Gap | Size |
| --- | --- | --- | --- | --- |
| Pill label anchored to a candle ("Nov 12: Huang resigns as CEO") | `annotation/render.ts:415` `paintPill`, `layout.ts` auto placement avoiding candles and other labels (`placement-raster.ts`) | `Tool::Note`/`Callout`/`Post` in `src/model/drawings/tool.rs`; renderer `src/ui/drawing/render.rs`. Notes are positioned by the user, not by time; no auto de-collision | New drawing kind keyed by time (anchor at one time, price taken from the candle), pill style, auto-stacking so many notes do not overlap | L |
| Red/green outline by sentiment | `render.ts:77` `resolveAnnotationSentimentColor` | Post card uses theme stroke | Add sentiment field (-1..1) and colour mapping (data colours only: red/green/neutral) | S |
| Stacked source favicons on the pill | `render.ts:212` `paintSourceBadges` + `preloadAnnotationSourceBadgeImages` :351 | none; the only fetched images are X avatars (`src/service/annotation/link_fetch.rs`, host allow-list `pbs.twimg.com`) | Needs source list, a favicon cache, and painting of overlapped circular badges (initials fallback) | M |
| Leader line to a diamond marker on the candle | `render.ts:129` `paintLeader`, `leaderPointUnderPill` :173 | Post has "line with a dot to the candle of the post time" (`docs/annotation-tools.md` section Post, `src/model/annotation/link_card.rs`, `src/workspace/drawing/links.rs`) | Reuse the time-to-candle resolution; swap dot for diamond; leader follows pill drag | M |
| Click opens card: title, favicons + "3 sources · 2026-11-23", summary, ×, green top border | `annotation-card.tsx` (React overlay), expanded placement `layout.ts:1685` | Post card is a drawing body, not an expandable popup | New egui popup anchored to the pill: title, source row (clickable, open via `ctx.open_url`, deliberate click), body, close, sentiment top border | M |
| Drag the pill, label offset persists | `labelAnchor`, `layout.ts:1956` `previewChartAnnotationDragPlacements` | drawings drag; no label-offset concept | Store pill offset relative to its time | S-M |
| Model-authored, de-duplicated | `data.id = chart-explain:<drawingId>:event:<url>` idea (`openchart-ai-port.md:350`); `materializationKey` in annotation Record | MCP `degenview_add_drawings` (`src/mcp/chart/drawings.rs`, kinds map `src/mcp/chart/data.rs:1331-1342`: text, note, price_note, callout, post, ...) has no news kind, no sources | New MCP tool or new kind with `time`, `title`, `body`, `sources[]`, `sentiment`, plus a dedupe key; validation of URLs (http(s) only) | M |
| Sync and layouts | drawings are Resources | drawings sync via iCloud (`docs/icloud-sync.md`) | A new kind touches the store schema and CloudKit records: treat as a release-candidate change per AGENTS.md | M |
| Other kinds the agent can make | `agent_session` range band (`drawing/types.ts:190`), volume profile, anchored VWAP/volume profile (:208-230), shapes, text | All drawing tools through `degenview_add_drawings` already (fib, patterns, etc.) | Only the range band ("AiRunBand") and the news note are missing. Band is Phase 6 in the plan | M |

## 5. Agent tools and web

| Element | OpenChart | degenview now | Gap | Size |
| --- | --- | --- | --- | --- |
| WebSearch and WebFetch available to the model | Claude Code preset keeps native tools; web is governed by the permission callback (`common/models/src/providers/claude-code/binding.ts:382-409`, `canUseTool` -> permission "webfetch" with URL pattern, `binding.test.ts:386`); other providers: `providers/codex/adapter/translate.ts:105`, `grok/adapter/translate.ts:97` | `src/service/llm/claude_code/mod.rs:207` `--tools ""`; argv test `tests.rs:392,467`; `--allowedTools` lists only MCP tools; `--permission-prompt-tool stdio` already routes asks to the app | Allow exactly `WebSearch,WebFetch` via `--tools "WebSearch,WebFetch"` (fallback: confirm the CLI honours a selective list; the plan flags this as unverified at `openchart-ai-port.md:1637`), add them to `--allowedTools` only after the user's one-time consent, and route their permission requests through `src/mcp/session/approvals.rs` with the URL shown | M |
| Web for API-key path | none needed (CLI native) | API-key path has no web tool (`openchart-ai-port.md:1646`) | Decide: CLI only | S |
| Result translation of web tools | `evidence-part.ts` | `src/service/llm/claude_code/translate.rs` maps tool_use to `Part::Tool` | Show WebSearch query and WebFetch URL in the argument chip (works once chip exists); map results to sources for citations | S |
| Read/Search resources, ToolSearch | `resource-read.ts`, `resource-search.ts`, `symbology-search.ts`, `market-data.ts` | MCP: `degenview_get_candles`, `list_*`, analysis tools (`src/mcp/chart/analysis.rs`); symbol search tool not listed | A "search symbols" tool for the model (resolve a company to a market) is missing; check `src/mcp/market/` | S-M |
| System prompt for news research | profile prompt segments `server/agent/profiles/prompt/segments/` | `src/host/copilot/prompt.rs:52` | Add news-note instructions: one note per well-supported event, cite sources, zero notes allowed, say when no catalyst | S |
| Favicon service | `server/favicon/router.ts`, `favicon.ts` | none | Fetch `icons.duckduckgo.com` from the app (new host in a service module next to `link_fetch.rs`, on `work_queue::LINKS`) | S-M |

## 6. Proposed slices (each buildable and testable alone)

1. **Tool row chip** (S). Mono rounded chip for the argument, rotating chevron. Files: `src/ui/copilot/transcript.rs` (`tool_card`, `query_of`), `src/ui/copilot/tests.rs`.
2. **Pane polish** (S). Usage row window ("/ 1.0M", hover table), composer placeholder, model chip label. Files: `src/model/copilot/usage.rs`, `src/ui/copilot/usage.rs`, `src/ui/copilot/composer.rs`, `src/service/llm/claude_code/models.rs` (context window if reported).
3. **Web tools behind consent** (M). `--tools "WebSearch,WebFetch"`, consent setting, approval card with the URL, tests of argv. Files: `src/service/llm/claude_code/mod.rs`, `tests.rs`, `src/host/copilot/tools.rs`, `src/mcp/session/approvals.rs`, `src/ui/settings/claude_code.rs`, `src/ui/copilot/transcript.rs`, `docs/ai-assistant.md`, `docs/copilot.md`.
4. **News note model** (M). Pure data: time, title, body, sources, sentiment, URL validation, sentinel dedupe key, serde, store schema, sync policy. Files: `src/model/annotation/news_note.rs` (new), `src/model/drawings/mod.rs`, `src/model/drawings/tool.rs`, `src/sync/record/policy.rs`, `docs/agent-guides/storage.md` path.
5. **News note MCP tool** (M). `degenview_add_news_notes` (or a kind in add_drawings), confirmation, undo as one step, listing and deletion. Files: `src/mcp/chart/drawings.rs`, `src/mcp/chart/data.rs`, `src/mcp/tools.rs`, `src/mcp/types.rs`, `src/mcp/session/mod.rs` (permission), `src/mcp/tests/`, `src/host/copilot/prompt.rs`.
6. **Pill and leader paint** (L). Time-anchored pill, sentiment outline, leader to diamond, collision stacking. Files: `src/ui/drawing/render.rs` (or a new `src/ui/drawing/news_note.rs`), `src/workspace/drawing/links.rs` (time-to-candle), snapshot renderer `src/ui/snapshot_studio/capture.rs`, `docs/annotation-tools.md`.
7. **Favicon cache and badges** (M). Fixed-provider fetch, 5 s, no redirects, MIME check, size cap, cache per host, initials fallback, stacked badges. Files: `src/service/annotation/favicon.rs` (new), `src/service/work_queue.rs`, the slice 6 paint file, `docs/network-proxy.md` (honour proxy).
8. **Card popup** (M). Title, "N sources . date", body, open links, close, sentiment top border; reachable by keyboard. Files: `src/ui/drawing/` (new popup), `src/ui/kit/` (reuse), `docs/agent-guides/ui-style.md` check (flat, no blue; sources are gray underlined links).
9. **Inline citations and @ mentions** (M each, optional). Files: `src/ui/kit/markdown_view.rs`, `src/model/copilot/composer.rs`, `src/ui/copilot/composer.rs`.
10. **Explain-range band** (M). Plan Phase 6; not required for the mirror.

Order rationale: 1-2 are visible and risk-free; 3 unlocks research; 4-5 give the model a way to draw before the look exists (shows as plain pins first); 6-8 make it look like OpenChart.

## 7. Open questions and risks

1. **Web access security.** WebFetch lets the model request any URL: SSRF to localhost or the MCP server on loopback, prompt injection from page text steering tool calls. Mitigate: ask per URL (or per host) through the existing permission prompt, deny private and loopback ranges, keep MCP chart tools gated by their own confirmations, and treat fetched text as data. Verify the CLI honours a selective `--tools` list (unverified, `openchart-ai-port.md:1637`). The user's proxy settings (`docs/network-proxy.md`) apply to the CLI child too: check.
2. **Favicon privacy.** A third-party icon provider learns every host the user's research touches. OpenChart sends hostnames to DuckDuckGo from its server. Options: ask once (like the Post preview consent in `content.prefs`), fetch only when a card is expanded, or ship initials only. Cache on disk, never store in the drawing.
3. **"@ a workspace file" in degenview.** There is no file workspace. Candidates: Pine scripts, saved layouts, watchlists, open charts. Needs an owner decision; contents must not be read without a visible chip.
4. **Where the news note lives.** New drawing kind (sync, store schema, release-candidate rule in AGENTS.md) versus an AI overlay not persisted. OpenChart persists it as a Drawing resource. Persisting means iCloud records and a migration.
5. **Source URL safety.** Only http(s), length caps, never auto-opened, open on deliberate click, gray underlined links (AGENTS.md "Never blue"). The pill's red/green is data colour and allowed.
6. **Model hallucinated sources and dates.** Notes should carry only URLs that appeared in a tool result this run; validate server-side against the run's WebSearch/WebFetch outputs, and cap notes per run.
7. **Copyright/ToS** of showing headlines and summaries from news sites: keep to the model's own summary plus link.
8. **Claude Code subscription terms** for using the CLI's web tools from a third-party app: the existing backend already relies on the CLI; no new account use, but confirm.
9. **Pane parity vs flat style.** Copy the structure, not OpenChart's styling: degenview rules (flat, no gradients, bare icons) win; chips use faint fill, hairline.
10. **Performance.** Hundreds of notes need the collision raster (`placement-raster.ts` idea) rather than per-frame O(n^2).
