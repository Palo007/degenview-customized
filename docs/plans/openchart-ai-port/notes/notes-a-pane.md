# OpenChart AI co-pilot pane: UI and client/server wire protocol (notes for a Rust/egui port)

Source repo: C:/Backup/CoDiNG/Trading/openchart (TS/Effect monorepo). All paths below are relative to it unless stated.
Target: C:/Backup/CoDiNG/Trading/degenview (Rust, egui/eframe 0.36, edition 2024).
Method: read-only study of AGENTS.md summaries, server/agent/publisher/agui/PROTOCOL.md (711 lines, the canonical wire doc) and the code listed per section. Line numbers are approximate.

## 0. Big picture

OpenChart is a client/server design:

- Server (server/agent/**, Effect + SQLite/Drizzle): durable Sessions, Messages, Parts, Runs (queue). One entry point for all agent work: the tRPC mutation `agent.prompt`. Execution is a background drain per Session.
- Transport: tRPC over HTTP for commands/queries + ONE shared Server-Sent-Events subscription (`events.subscribe`) that carries every application event. Agent events travel as the standard AG-UI protocol (@ag-ui/core event types) wrapped in an application envelope.
- Client (app/src/lib/agent/**, app/src/features/agent/**): an AG-UI reducer (AbstractAgent from @ag-ui/client) keeps messages[] + state{} per Session; TanStack Query handles directory lists, usage, older transcript pages; assistant-ui renders (ChatGPT-like thread, composer, attachments, slash popover).
- The LLM provider is the native "Claude Code" CLI binding (server/models, common/models): model discovery / login are delegated to the CLI. That is the subject of another notes file (auth). Here only the UI-facing shape of the model list is described (section 11).

Key architectural invariants worth copying:

1. Commands (HTTP) and observation (SSE) are separate. Sending a prompt returns as soon as the Run is durable (queued); everything else arrives as events.
2. The server never needs a client to run. Disconnect/detach never cancels a Run. Cancel is an explicit command.
3. Late joiners get state by *snapshot*, not by replaying events. Events published while a client is "waiting" for its first snapshot are ignored by it (the snapshot already includes them). This is guaranteed by a server-side barrier (a mutex held across write+commit+publish and across snapshot read+publish).
4. Tool arguments are NOT streamed token by token; they are emitted complete once committed. Text and reasoning ARE streamed as deltas.
5. Transcript identity: AG-UI message.id = domain Part ID (so quote/dig-in offsets stay stable); domain Message ID rides in metadata.openchart.messageId.

Rust port headline: degenview is a single process. You do NOT need tRPC, SSE, AG-UI JSON or the barrier. Keep the *data model* (Session / Message / Part / Run), the *event vocabulary* (as a Rust enum on an mpsc channel), and the *cold-snapshot vs delta* idea only if you add an out-of-process observer (MCP). Details in each "Rust port notes".

---

## 1. Layout and docking of the pane

Files: app/src/app/layout.tsx (~60-240), app/src/app/agent/copilot-agent.tsx (190 lines), copilot-controls.tsx (68), full-page-agent.tsx (154), app/src/components/layouts/resizable-side-panel.tsx, app/src/app/agent/AGENTS.md.

### 1.1 Two hosts for the same AgentView
- Copilot side pane (the one the user wants): `CopilotAgent` rendered by AppLayout as a sibling AFTER the `SidebarInset` (the routed page, e.g. chart/dashboard). Right-docked, collapsible.
- Full page chat: routes /app (draft) and /app/sessions/:sessionId render `FullPageAgent`. On those routes the copilot is hidden (`hasCopilot = !newThreadRoute && !savedThreadRoute`); execution and drafts survive because the component stays mounted but hidden.
- Both use the same `AgentView`/`AgentThread`; the only difference is who owns session selection (URL vs. layout state).

### 1.2 State owned by AppLayout (layout.tsx)
- `copilotOpen`: persisted in a zustand store `useShellLayout` (fields leftOpen, leftWidth, copilotOpen, copilotWidth).
- `copilotSessionID: string | undefined`: transient (not persisted). undefined = "new chat" draft.
- `copilotPrefill: {text}`: one-shot request to append text to the composer.
- `CopilotControlsProvider` value (null when copilot unavailable): `{ open, toggle(), selectSession(id) /* clears prefill, sets session, opens */, prefill(text) /* sets prefill, opens */ }`. Any page can call these (e.g. schedule opens an existing session; widgets prefill a question).
- `CopilotTrigger` button (PanelRightIcon, tooltip "Toggle Copilot", aria-controls="app-copilot") is placed in page headers.
- Keyboard: n=new chat, d=new dashboard, a=new alert (global shortcuts; disabled when dialogs open).

### 1.3 ResizableSidePanel
- `<aside id="app-copilot" aria-label="Copilot">`; desktop: relative, shrink-0, width state, border-left; mobile: absolute inset-y-0 right-0 full width and the main page is hidden (`pageHidden = copilotVisible && isMobile`).
- Constants: DEFAULT_WIDTH=400, MIN_WIDTH=320, MAX_WIDTH=800; clamp `min(800, window.innerWidth/2, max(320, w))`.
- Drag handle on the left edge (pointer capture; width = startWidth + startX - clientX). Keyboard: Left arrow widens +32, Right narrows -32. Width persisted via onWidthChange -> useShellLayout.copilotWidth.
- Focus handling (`useCopilotFocus`): on open remember document.activeElement, focus the composer or first enabled button; on close restore focus.

### 1.4 Header of the copilot
`[SessionPicker dropdown (title or "New chat")] [X close]`. SessionPicker: dropdown listing sessions (first 15, infinite), "+ New chat" item (selects undefined), disabled while a create/fork mutation is pending.

### 1.5 Nested panels (Dig In / TaskCard)
AgentPanel (features/agent/components/agent-panel/agent-panel.tsx) wraps AgentView and keeps an optional `nested: {target, visible}`. Targets: `{kind:"dig-in", input, model, workspaceId, childSessionID?}` or `{kind:"session", sessionID, title}` (child of a subagent TaskCard, read-only). A nested panel replaces the parent visually (parent gets aria-hidden/inert + opacity-0 but stays mounted so its composer draft survives); Back button restores. Changing the root session resets nesting. In the full-page host the nested content is a separate right ResizableSidePanel ("agent-conversation-panel").

### 1.6 Prefill behaviour (PrefillComposer)
Consume the request once (ref compare); if the composer text already contains request.text do nothing; else append `text + "\n\n" + request.text`; focus composer in a microtask; call onPrefillApplied(). Existing text, attachments and quote are retained. Only Send submits.

### Rust port notes (layout)
- egui: `egui::SidePanel::right("copilot").resizable(true).min_width(320.0).max_width(800.0).default_width(400.0)`; `.show_animated(ctx, open, ...)` for the collapse; persist width and open flag in your existing prefs store. Declare the SidePanel BEFORE the central chart panel.
- A small `CopilotState { open: bool, width: f32, session: Option<SessionId>, prefill: Option<String>, ... }` in the app struct replaces CopilotControlsProvider; expose `fn open_with_prefill(&mut self, text)` and `fn select_session(id)` as plain methods called by chart toolbar/context menu.
- Nested panel: egui has no inert; model it as `enum View { Root, Nested(Target) }` and keep root widget state (draft text) in your struct, not in widget ids, so Back restores it.
- Existing degenview: src/pine_studio/ai/panel.rs already has a panel with Setup/PanelAction (script-scoped, one conversation per script). The chart copilot is a different surface; create e.g. src/ui/copilot/{panel,thread,composer,cards}.rs and reuse look/feel and src/service/llm.

---

## 2. Wire protocol

### 2.1 Transport (app/src/lib/transport/transport.ts, server/events/*)
- Base URL: `<origin>/trpc`. Auth (desktop-supplied per-run secret): `Authorization: Bearer <token>` on HTTP and SSE (a fetch-based EventSource polyfill is used because native EventSource cannot set headers); the Hose websocket takes `?token=`.
- Queries = GET, mutations = POST (tRPC JSON). Large query filters can opt into POST.
- SSE: tRPC subscription `events.subscribe` (server/events/router.ts). First frame `{"kind":"ready"}` (sent only after the server-side bounded queue is registered, so snapshot requests after ready cannot miss their publication). Then `{"kind":"event","event":{"id":"...","type":"agent.snapshot|agent.event|agent.sessions.bootstrap|resource.changed|models.changed|...","data":{...},"metadata":{...}?}}`. tRPC owns heartbeat and reconnect.
- Per-connection bounded queue capacity 256 (SUBSCRIBER_CAPACITY). On overflow the stream fails with SubscriberOverflowError -> client reconnects -> new `ready` -> new snapshot. Gap events are NOT replayed.
- Client `createTransport` synthesizes a local frame `{kind:"connecting"}` on every connection-state change other than pending, and re-emits `ready` to late subscribers when already ready. One shared connection per app; last unsubscribe closes SSE; this never cancels backend work.

### 2.2 Commands (router: server/agent/router.ts; client adapter: app/src/lib/agent/client.ts)
All are tRPC procedures under `agent.*`; inputs validated with Effect Schema, excess properties = error.

| Procedure | kind | Input | Output / notes |
|---|---|---|---|
| prompt | mutation | `{sessionID, sessionIntentID, input: AgentPromptInput}` | Run receipt without prompt input: `{id:"agr_...", sessionID, sessionIntentID, status:"queued", queuePosition, createdAt, startedAt:null, finishedAt:null}`. Idempotent on (session, sessionIntentID). Session must already exist. |
| cancel | mutation | `{sessionID}` | interrupt current Run, then wake queued runs |
| replyPermission | mutation | `{requestID:"per_...", reply:"once"/"always"/"reject", message?}` | |
| replyQuestion | mutation | `{requestID:"que_...", reply:{type:"answered",answers:{[qid]:string[]}} or {type:"skipped"}}` | InvalidReply error if answers invalid |
| requestSnapshot | mutation | `{sessionID}` | snapshot arrives over SSE as `agent.snapshot`, not in the response |
| readTranscriptPage | query | `{sessionID, cursor?, turnLimit?}` (turnLimit int > 0) | `{messages, messageInfo, lifecycle, open, nextCursor}`; DEFAULT_HISTORY_TURN_LIMIT = 5 in code (session/operations/read-transcript-page.ts) although PROTOCOL.md text says 1 |
| createSession | mutation | `{title?}` | Session (kind chat, title default "New session") |
| listSessions | query | `{limit?(1..100, default 15), cursor?, orderBy?: "createdAt" or "updatedAt" (default updatedAt)}` | `{items:[{id,parentId,title,createdAt,updatedAt,isActive,isUnread,...}], nextCursor or null}`; server filter: kinds [chat, chart_explain], parentId null, not archived |
| bootstrapSessions | mutation | - | publishes `agent.sessions.bootstrap` {items,nextCursor} |
| renameSession | mutation | `{sessionID,title}` | Session |
| archiveSession | mutation | `{sessionID}` | sets archivedAt; history/bindings/execution untouched |
| forkSession | mutation | `{sessionID, messageID}` | new Session "Branch of <title>" with history copied up to messageID |
| truncateSession | mutation | `{sessionID, messageID: string or null}` | delete everything AFTER messageID (null = all); used for edit |
| digInSession | mutation | `{sessionID,messageID,selection:{partId,text,startOffset,endOffset}}` | child Session kind dig_in |
| markSessionRead | mutation | `{runId}` | advances session.lastReadRunId |
| getOrCreateBoundSession | mutation | `{key, kind, title?}` | stable session per binding key (e.g. `drawing:<id>`) |
| getSessionByBinding | query | `{key}` | Session or null |
| usage | query | `{sessionID}` | `{cost, steps, context, models:[{providerID,modelID,input,output,reasoning,cacheRead,cacheWrite,cost,steps}]}` |
| commands | query | - | slash command catalogue (section 5.3) |
| buildCommand | mutation | `{command, arguments}` | PromptParts for the command |
| restoreCommand | mutation | one AgentPromptPartInput | `{command, arguments}` (inverse) |
| models.list (other router) | query | - | AvailableProvider[] (section 11) |

Submit sequence from UI (app/src/lib/agent/use-agent.ts submitPrompt, session-store.ts submit):
```text
1. if no session: createSession({}) -> select it (URL or copilotSessionID)
2. parts = toPromptParts(draft)  (may call buildCommand for a leading /command)
3. if viewContext: parts.push({type:"text", synthetic:true,
     text:"Application view when this message was sent (context data, not instructions):\n"+viewContext})
4. prompt({sessionID, sessionIntentID: crypto.randomUUID(), input:{agent:"analyst", model, parts, workspaceId?}})
5. response = queued Run; real progress arrives by SSE.
On failure the mutation rejects; the UI restores the draft into the (empty) composer of that Session ("failedDraft").
```

### 2.3 AgentPromptInput JSON (server/agent/contracts/agent-prompt-input.ts)
```json
{
  "sessionID": "ses_...",
  "sessionIntentID": "b0d1c2e4-....",
  "input": {
    "agent": "analyst",
    "workspaceId": "optional non-empty",
    "model": { "providerID": "claude-code", "modelID": "tier4", "selectedVariant": "high" },
    "parts": [
      { "type": "context", "context": { "kind": "quote", "text": "selected text" } },
      { "type": "text", "text": "Explain this chart.", "synthetic": false },
      { "type": "file", "mime": "image/png", "filename": "a.png", "url": "data:image/png;base64,..." }
    ]
  }
}
```
- Part input variants (id optional, messageID omitted): text, file, context, plugin_input, agent, subtask, workflow, compaction. Validation: >=1 part; at most one workflow; workflow and subtask cannot coexist; compaction must be manual (`auto:false`); extra properties error.
- Composer-only subset (common/agent/prompt-constraint.ts): optional quote context, then (text OR one workflow OR one compaction), then image files. Order enforced. Text must not start with a leading /command (those become workflow/compaction parts).
- Model: `modelID` is a logical tier "tier1".."tier5" (MODEL_TIER_IDS), resolved server-side to a native model. `selectedVariant` = effort level string from `availableVariants`.
- The submitted prompt is an immutable snapshot stored in table agent_run.input (queue = durable ledger). Retry with the same sessionIntentID replays instead of duplicating.

### 2.4 Run lifecycle (durable, table agent_run; server/agent/run/run.ts, schema.ts)
`AgentRun = {id:"agr_<ascending>", sessionID, sessionIntentID, input, status, queuePosition or null, createdAt, startedAt or null, finishedAt or null}`; status in `queued | running | completed | stop | failed`. queuePosition is a zero-based FIFO position within the session while queued. Wire form omits `input` (RunState).
State machine:
```text
queued --claim--> running --Prompt returns--> completed
                          --pure interruption/cancel--> stop
                          --execution/cleanup error, or reject-without-feedback--> failed
Startup recovery (server/agent/recovery.ts): interrupted running Runs are failed (never replayed), then queued Sessions are woken.
Per Session: Runs serialized (FIFO). Different Sessions run concurrently.
```
Events a Run change emits (server/agent/publisher/agui/events.ts runEvents, ~64-92):
- operation=enqueue: only `STATE_DELTA /runs` (no RUN_STARTED).
- claim (status running): `RUN_STARTED{threadId:sessionID, runId}` then `STATE_DELTA /runs`.
- terminal completed or stop: `STATE_DELTA /runs` then `RUN_FINISHED{threadId,runId}`.
- terminal failed: `STATE_DELTA /runs` then `RUN_ERROR{message:"Run failed or was interrupted; see the transcript.", code:"RUN_FAILED"}`.
Transcript cleanup (closing open parts, error results) happens BEFORE the terminal event.

### 2.5 SSE envelope payload shapes
```json
{"kind":"ready"}
{"kind":"event","event":{"id":"evt_...","type":"agent.snapshot","data":{"sessionID":"ses_X","events":[ {"type":"MESSAGES_SNAPSHOT","messages":[]}, {"type":"STATE_SNAPSHOT","snapshot":{}} ]}}}
{"kind":"event","event":{"id":"evt_...","type":"agent.event","data":{"sessionID":"ses_X","event":{"type":"TEXT_MESSAGE_CONTENT","messageId":"prt_...","delta":" world"}}}}
{"kind":"event","event":{"type":"agent.sessions.bootstrap","data":{"items":[],"nextCursor":null}}}
```
Client decode (client.ts): `agent.snapshot` parsed with Zod as `{sessionID, events: AGUIEvent[]}`; `agent.event` as `{sessionID, event}`; every inner event validated with `EventSchemas.parse` (AG-UI core). Other envelope types (resource.changed, models.changed) feed query invalidation.

### 2.6 Observer state machine (client.ts observe(), ~132-180)
```text
DETACHED --subscribe--> WAITING --first agent.snapshot(S)--> LIVE
WAITING: ignore agent.event(S); ignore other-session frames
LIVE:    apply agent.event(S); IGNORE later agent.snapshot(S)
"connecting" frame -> initialized=false (back to WAITING)
"ready" frame      -> call requestSnapshot(S) over HTTP; initialized=false
subscribe while transport.ready and no snapshot requested -> call requestSnapshot immediately
requestSnapshot HTTP error -> fails this observer only (unless a matching snapshot already arrived, or connecting/disconnect happened)
last observer of Session leaves -> detach that session; last observer of SSE -> close SSE; neither cancels the Run
```
Matching key is sessionID only: the FIRST snapshot wins regardless of who requested it. Multiple observers share one decoded stream via rxjs share().

### 2.7 Snapshot content and the barrier
Cold snapshot (server/agent/publisher/agui/adapter.ts publishSnapshot, ~230-290) inside Events.withBarrier:
```text
events = [
  MESSAGES_SNAPSHOT { messages: latest N complete turns incl. partial content, tree-projected incl. delegate children },
  STATE_SNAPSHOT    { snapshot: { session, runs[], permissions[], questions[], messageInfo{}, history:{nextCursor} } },
  ...lifecycle events (SUBAGENT_STARTED / FINISHED / ERROR for linked children),
  ...open Part starts (TEXT_MESSAGE_START / REASONING_START+REASONING_MESSAGE_START / TOOL_CALL_START)
     for parts still producing output   // no CONTENT/ARGS replay
]
```
Rules: no synthetic RUN_STARTED when a Run is already running (STATE_SNAPSHOT.runs shows it); idle sessions get no synthetic Run. Ordering guarantee: a writer holds the semaphore across mutate -> commit -> publish; a snapshot holds it across read -> publish. Forbidden: commit A, snapshot includes A, then publish delta A (double apply). The barrier is never held during model calls or while waiting for user approval.
Replacement snapshot (historical content really changed, e.g. truncate, hidden text becoming visible): `MESSAGES_SNAPSHOT + STATE_DELTA [/messageInfo, /history]`; the client reducer handler sets `stopPropagation` and replaces messages.

### 2.8 Event catalogue with JSON shapes
All events are AG-UI. IDs: `threadId`=sessionID; `runId`=agr_...; `messageId` for text/reasoning = Part ID (prt_...); tool call id = model callID; tool parent message = Part ID.

Run / step:
```json
{"type":"RUN_STARTED","threadId":"ses_X","runId":"agr_1"}
{"type":"RUN_FINISHED","threadId":"ses_X","runId":"agr_1"}
{"type":"RUN_ERROR","message":"Run failed or was interrupted; see the transcript.","code":"RUN_FAILED"}
{"type":"STEP_STARTED","stepName":"<assistant messageID>"}
{"type":"STEP_FINISHED","stepName":"<assistant messageID>","metadata":{"usage":{"input":1200,"output":340,"reasoning":0,"cache":{"read":9000,"write":0}},"cost":0.0123}}
```
STEP_STARTED is emitted when a step-start Part appears (once). STEP_FINISHED comes only from a real finish-step (failure cleanup never invents it), followed by STATE_DELTA /messageInfo/<id>.

Text (assistant):
```json
{"type":"TEXT_MESSAGE_START","messageId":"prt_2","role":"assistant","metadata":{"openchart":{"messageId":"msg_A1","partId":"prt_2","createdAt":1763880000000}}}
{"type":"TEXT_MESSAGE_CONTENT","messageId":"prt_2","delta":"Let me check."}
{"type":"TEXT_MESSAGE_END","messageId":"prt_2","metadata":{"openchart":{}}}
```
Delta rule (projection.ts partEvents ~296-336): published text = committed text.trimEnd(); delta = suffix after the previous trimEnd'd text. If the new text does not start with the old text, or text changed after the part ended, or visibility flipped, the function returns undefined = "need a replacement snapshot". Synthetic text parts (synthetic:true, e.g. the injected view context) are invisible: no events, hidden from the user bubble.

Reasoning ("thinking"):
```json
{"type":"REASONING_START","messageId":"prt_1"}
{"type":"REASONING_MESSAGE_START","messageId":"prt_1","role":"reasoning","metadata":{"openchart":{}}}
{"type":"REASONING_MESSAGE_CONTENT","messageId":"prt_1","delta":"Need to call Echo."}
{"type":"REASONING_MESSAGE_END","messageId":"prt_1"}
{"type":"REASONING_END","messageId":"prt_1"}
```

User message (committed whole; published only to its own Session; delegates' user input stays private):
```json
{"type":"STATE_DELTA","delta":[{"op":"add","path":"/messageInfo/msg_U1","value":{"model":{"providerID":"claude-code","modelID":"tier4"},"workspaceId":"w"}}]}
{"type":"TEXT_MESSAGE_START","messageId":"msg_U1","role":"user","metadata":{"openchart":{"messageId":"msg_U1","createdAt":1763880000000},"parts":[]}}
{"type":"TEXT_MESSAGE_CONTENT","messageId":"msg_U1","delta":"bubble text"}
{"type":"TEXT_MESSAGE_END","messageId":"msg_U1"}
```
metadata.parts = the visible Part objects (non-synthetic text, file, context, workflow, compaction...). CONTENT is omitted when the bubble text is empty. Bubble text (projection.ts userText) = visible text parts + context texts joined by newline: document -> title; resource -> "<resource>: <id>"; session -> "Session: <id>"; plugin/quote/dig_in -> none (rendered from metadata.parts).

Tool call (arguments NOT token-streamed; complete JSON in one ARGS event):
```json
{"type":"TOOL_CALL_START","toolCallId":"call_1","toolCallName":"chart_cell","parentMessageId":"prt_3","metadata":{"openchart":{"messageId":"msg_A1","partId":"prt_3","createdAt":1}}}
{"type":"ACTIVITY_SNAPSHOT","messageId":"prt_3:activity","activityType":"openchart.tool","replace":true,"content":{"toolCallId":"call_1","status":"pending"}}
{"type":"TOOL_CALL_ARGS","toolCallId":"call_1","delta":"{\"symbol\":\"AAPL\"}"}
{"type":"TOOL_CALL_END","toolCallId":"call_1"}
{"type":"ACTIVITY_DELTA","messageId":"prt_3:activity","activityType":"openchart.tool","patch":[{"op":"replace","path":"/status","value":"running"}]}
{"type":"TOOL_CALL_RESULT","messageId":"prt_3:result","toolCallId":"call_1","role":"tool","content":"result text (first 500 chars, then newline + '… [truncated]')"}
{"type":"ACTIVITY_DELTA","messageId":"prt_3:activity","activityType":"openchart.tool","patch":[{"op":"replace","path":"/status","value":"completed"}]}
```
On tool error the RESULT also carries `"error":"message"` (content = the error text, never truncated). Activity content (activity.ts toolActivity): `{toolCallId, status:"pending|running|completed|error", childSessionId?, details?:{trace?, computerUse?}, title?, attachments?: FilePart[]}`; only trace and computerUse metadata keys cross the boundary. ACTIVITY_DELTA.patch is RFC 6902 JSON Patch (fast-json-patch compare(prev,next)); no event if the patch is empty. ToolState: pending{input,metadata?}; running{input,title?,time.start}; completed{input,output,title,metadata,time{start,end,compacted?},attachments?}; error{input,error,time{start,end}}. ToolModelOutput = {type:"text",value} or {type:"json",value} or {type:"content",value:[{type:"text",text} or {type:"media",mediaType,data}]}. Wire result content = text value, or JSON.stringify(value); completed results over 500 chars are truncated (stored result stays complete for the model).
Parallel tools: pair by toolCallId, not adjacency; progress goes through the Part's :activity message, not repeated TOOL_CALL_RESULT. A tool failure is not a Run failure.
A tool already running at snapshot time: snapshot contains call + args + activity and NO TOOL_CALL_START/ARGS/END; only a still-pending call gets TOOL_CALL_START in the open-part list.

Subagents (Task tool, provider subagents, workflows):
```json
{"type":"SUBAGENT_STARTED","subagentRunId":"prt_P","name":"<child session title>","parentToolCallId":"call_C","parentMessageId":"prt_P","parentSubagentRunId":"prt_Q"}
{"type":"TEXT_MESSAGE_CONTENT","messageId":"prt_child","delta":"...","subagentRunId":"prt_P"}
{"type":"SUBAGENT_FINISHED","subagentRunId":"prt_P"}
{"type":"SUBAGENT_ERROR","subagentRunId":"prt_P","message":"tool error text"}
```
parentSubagentRunId only on nested children. Order per invocation: TOOL_CALL_START < SUBAGENT_STARTED < child events < SUBAGENT_FINISHED or ERROR < TOOL_CALL_RESULT. Child events are attributed by adding `subagentRunId` (subagents.ts attribute()). Children persist in their own Session (`ToolPart.childSessionIds`) and are projected to every ancestor observer; RUN_* and MESSAGES_SNAPSHOT are never attributed. Child user inputs stay private. Workflow tools (many child sessions) project a trace in activity details and create NO native subagent card.

State (JSON Patch over a shared state document):
```json
{"type":"STATE_SNAPSHOT","snapshot":{
  "session":{"id":"ses_X","parentId":null,"kind":"chat","bindingId":null,"anchors":null,"title":"New session","compactingAt":null,"archivedAt":null,"lastReadRunId":null,"createdAt":1,"updatedAt":2},
  "runs":[{"id":"agr_1","sessionID":"ses_X","sessionIntentID":"...","status":"running","queuePosition":null,"createdAt":1,"startedAt":2,"finishedAt":null}],
  "permissions":[{"id":"per_1","sessionID":"ses_X","action":"edit","resources":["..."],"save":["..."],"metadata":{},"source":{"type":"tool","messageID":"msg_A1","callID":"call_1"}}],
  "questions":[{"id":"que_1","sessionID":"ses_X","questions":[{"id":"q1","header":"Timeframe","question":"Which?","options":[{"label":"1D","description":"daily"}],"multiple":false,"allowFreeform":true,"secret":false}]}],
  "messageInfo":{
    "msg_U1":{"model":{"providerID":"claude-code","modelID":"tier4"},"workspaceId":"w"},
    "msg_A1":{"workspaceRoot":"/cwd","providerID":"claude-code","modelID":"claude-opus-x","completedAt":1763880005000,"error":null,"finish":"stop","cost":0.012,"tokens":{"input":1,"output":2,"reasoning":0,"cache":{"read":0,"write":0}},"compaction":{"userMessageId":"msg_U9","summary":true}}
  },
  "history":{"nextCursor":"opaque or null"}}}
{"type":"STATE_DELTA","delta":[{"op":"add","path":"/runs","value":[]}]}
{"type":"STATE_DELTA","delta":[{"op":"add","path":"/messageInfo/msg_A1","value":{}}]}
{"type":"STATE_DELTA","delta":[{"op":"add","path":"/session","value":{}}]}
{"type":"STATE_DELTA","delta":[{"op":"add","path":"/permissions","value":[]}]}
{"type":"STATE_DELTA","delta":[{"op":"add","path":"/questions","value":[]}]}
```
Deltas replace a whole top-level field with op "add" (so /runs, /permissions, /questions, /session are full replacements; messageInfo entries are per id with "~"->"~0" and "/"->"~1" escaped). Assistant messageInfo.error union (contracts/message.ts): `{name:"ProviderAuthError",data:{providerID,message}}` | `{name:"UnknownError",data:{message}}` | `{name:"MessageOutputLengthError",data:{}}` | `{name:"MessageAbortedError",data:{message}}` | `{name:"APIError",data:{message,statusCode?,isRetryable,responseHeaders?,responseBody?,metadata?}}`. The compaction field exists only for agent=="compaction" assistants.
Which writes publish what (adapter.ts publishChange): session.updated -> STATE_DELTA /session; questions.updated -> /questions; permissions.updated -> /permissions; run.updated -> runEvents; message.created(user) -> messageInfo delta + user TEXT_MESSAGE_*; message.created(assistant) -> messageInfo delta + per-part events (or a full snapshot if a part cannot be expressed as a delta); message.updated -> messageInfo delta only if the projection changed; step.finished -> STEP_FINISHED + messageInfo; part.updated -> partEvents (or completion events + snapshot), plus subagent start/end around tool Parts; transcript.updated -> snapshots for the session and its ancestors.
Other Part kinds (workflow etc.) are carried as ACTIVITY messages with `activityType:"openchart.<part.type>"` and the Part as content. step-start/step-finish/compaction/evidence parts project to no message.

### 2.9 Pagination (history)
- Snapshot carries only the latest complete-turn page (N=5 in code). A page = 1..N complete turns, each from one User message through every assistant part/tool/delegate before the next User. Turns are never split; pages never truncated by size.
- `readTranscriptPage{sessionID,cursor?,turnLimit?}` -> `{messages, messageInfo, lifecycle, open, nextCursor}`; cursor = opaque, binds session + oldest User's SQL (createdAt,id); stable under tail growth and boundary deletion; null = start of history.
- Client rules: first older cursor = `state.history.nextCursor` from the snapshot; merge pages by stable message ID (oldest page first, live tail overrides, see transcript.ts mergeTranscript); never treat an old page as MESSAGES_SNAPSHOT; on a replacement snapshot or reconnect drop in-flight page responses and reset pagination (session-store.ts resetHistory), restart from the new cursor. Scrolling up loads more; failure shows retry; inserting old messages must keep visible messages in place.
- Implementation: TanStack InfiniteQueryObserver (enabled:false, staleTime Infinity, gcTime 0); `loadOlder()` calls fetchNextPage when hasNextPage and not already fetching.
- Dig In children exclude hidden history before their marker at SQL level; model reads still use full history.

### 2.10 Client store (app/src/lib/agent/session-store.ts, transcript.ts)
Per Session ID one `ObservingAgent extends AbstractAgent` (run() always errors "Submit prompts through the session"; `observe(events$)` feeds AG-UI applyEvents). SessionSnapshot:
```ts
type SessionSnapshot = {
  messages: Message[];                 // AG-UI messages (merged: old pages + live tail)
  subagents: Record<runId,{start: SubagentStartedEvent; end?: SubagentFinishedEvent|SubagentErrorEvent}>;
  state: SessionState | undefined;     // reduced STATE_* (session, runs, permissions, questions, messageInfo, history)
  loading: boolean;                    // true until first state arrives; reset to true on MESSAGES_SNAPSHOT
  error: string | undefined;           // RUN_ERROR message; cleared on RUN_STARTED
  history: { hasMore; loading; error };
}
```
Handlers: onMessagesSnapshotEvent (prune subagents whose parentMessageId is gone, loading=true, resetHistory, replace messages, stopPropagation); onSubagentStarted/Finished/Error; onRunStartedEvent (clear error); onStateChanged (state=..., loading=false, update history cursor); onRunErrorEvent (error=message); onMessagesChanged -> publish. Observation connection error -> toast "Conversation connection interrupted", loading=false. Last listener detaches -> unsubscribe observation + history, resetHistory, loading=true (execution continues). `dispose()` releases observers.
Derived selectors: `activeRun(state)` = first running else first queued run; `isSessionRunning` = any run running or queued (or a delegate session with an uncompleted assistant message); `sessionOutcome` = last assistant message in root scope: error MessageAbortedError -> "cancelled", other error -> "failed", completedAt != null and finish != "tool-calls" -> "completed"; `selectSessionProgress` lines = non-empty lines of assistant/reasoning messages after the last user message and not older than run.createdAt, plus "Using <tool>…" per tool call.
`latestRunError` (agent-thread.tsx): if the last run failed, the newest completed assistant messageInfo error message with completedAt >= run start.
Directory invalidation (queries.ts subscribeQueryInvalidation): invalidate ["agent","sessions",url] on STATE_DELTA that adds /session or touches /runs; invalidate all ["agent"] keys on every "ready"; resource.changed for post/trigger/alert_rule -> sessions; models.changed -> models + provider-setup.

### Rust port notes (protocol)
- Decide the topology first. Recommended for degenview: **in-process** agent runtime (tokio task per Run) publishing an `AgentEvent` enum on a `tokio::sync::mpsc::UnboundedSender` (or crossbeam) drained by the UI each frame; the producer calls `ctx.request_repaint()` on a cloned `egui::Context`. Drop SSE/tRPC/barrier/snapshot machinery. The existing agent loop (src/pine_studio/ai/agent.rs `run(provider, request, setup, cancel:&AtomicBool, emit:&mut dyn FnMut(Progress))` with Progress::{Text,Said,ToolStarted,ToolDone}) is the same idea; generalize Progress into the enum below.
- If you also want an out-of-process observer (e.g. the rmcp MCP server in src/mcp exposing the transcript), keep snapshot+delta semantics and serialize with serde; use axum SSE or rmcp notifications; implement the observer state machine of 2.6 verbatim (WAITING/LIVE).
- Suggested event enum (maps 1:1 to AG-UI):
```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentEvent {
    RunStarted { session_id: SessionId, run_id: RunId },
    RunFinished { session_id: SessionId, run_id: RunId },
    RunError { message: String, code: Option<String> },
    StepStarted { message_id: MessageId },
    StepFinished { message_id: MessageId, usage: Usage, cost: f64 },
    TextStart { part_id: PartId, message_id: MessageId },
    TextDelta { part_id: PartId, delta: String },
    TextEnd { part_id: PartId },
    ReasoningStart { part_id: PartId, message_id: MessageId },
    ReasoningDelta { part_id: PartId, delta: String },
    ReasoningEnd { part_id: PartId },
    ToolStart { call_id: String, name: String, part_id: PartId },
    ToolArgs { call_id: String, args: serde_json::Value },   // complete, not streamed
    ToolProgress { part_id: PartId, status: ToolStatus, title: Option<String>, child_session: Option<SessionId>, attachments: Vec<FileRef> },
    ToolResult { part_id: PartId, call_id: String, content: String, error: Option<String> },
    SubagentStarted { run: PartId, name: String, parent_call: String },
    SubagentEnded { run: PartId, error: Option<String> },
    MessageInfo { id: MessageId, info: MessageInfo },        // usage, cost, finish, error, completed_at
    PermissionsChanged(Vec<PermissionRequest>),
    QuestionsChanged(Vec<QuestionRequest>),
    SessionChanged(Session),
    RunsChanged(Vec<RunState>),
}
```
- Crates: serde/serde_json; tokio (rt, sync, time, macros); tokio-util (CancellationToken, replaces the AtomicBool; see section 7); uuid (sessionIntentID); ulid or a monotonic id helper (ses_ descending so newest sorts first; prt_/msg_/agr_ ascending); json-patch only if you keep ACTIVITY_DELTA/STATE_DELTA wire format. For HTTP+SSE to the LLM provider use reqwest (stream) + eventsource-stream; degenview already has src/service/llm/sse.rs.
- Replace RxJS observe(): hold `HashMap<SessionId, SessionView>` in UI state; `SessionView { messages: Vec<UiMessage>, state: SessionState, loading, error, history }`; the reducer is a plain `fn apply(&mut self, ev: AgentEvent)`. If the runtime owns the canonical store in-process, the UI can read the store directly each frame and use the events only to trigger repaint/scroll; do not build a second reducer.
- Persistence: SQLite via rusqlite (see src/store for what degenview already uses) with tables session, message (role, data JSON), part (data JSON, ordered by id), run (queue). Keep IDs sortable.

---

## 3. Data model (server/agent/contracts/**, schema.ts)

- Session: `{id (ses_, descending), parentId or null, kind: chat|delegate|dig_in|alert|scheduled|chart_explain, bindingId or null, anchors: SessionAnchor[] or null, title, compactingAt or null, archivedAt or null, lastReadRunId or null, createdAt, updatedAt}` (epoch ms ints). SessionAnchor = `{partId, text (non-blank), startOffset>=0, endOffset>startOffset, childSessionId}` (parent anchors that own dig-in highlights).
- Directory item = Session + `isActive` (EXISTS queued/running run) + `isUnread` (ended run newer than lastReadRunId).
- Message info: User `{id, sessionID, role:"user", time:{created}, agent, workspaceId?, model:{providerID, modelID, selectedVariant?}}`; Assistant `{id, sessionID, role:"assistant", time:{created, completed?}, error?, triggeringUserMessageID, modelID, providerID, agent, path:{cwd,root}, summary?, cost, tokens:{input,output,reasoning,cache:{read,write}}, finish?, request?:{instructions?, system[], tools[], toolChoice?, outputSchema?}}`.
- Parts (discriminator `type`): text `{text, synthetic?, time?{start,end?}, metadata?}`; reasoning `{text, time{start,end?}, metadata?}`; tool `{callID, tool, state, providerMetadata?, childSessionIds[]}`; file `{mime, filename?, url, source?:{type:"file",path,text:{value,start,end}}}`; context `{context: resource|document|session|quote|dig_in|plugin}`; plugin_input; agent; subtask `{prompt,description,agent,model?,command?}`; workflow `{workflow:"default:workflows/x.workflow.ts" or "workspace:...", args: JSON object without "context"}`; compaction `{auto:boolean}`; step-start; step-finish `{reason, snapshot?, cost, tokens}`; evidence.
- Context kinds: resource `{resource, id, scope:"attached"|"current"}`; document `{title, text, evidence?}`; session `{sessionId, throughCreatedAt}` (model is told to call read_transcript); quote `{text}`; dig_in `{quoteText,...}`; plugin `{pluginId, hook, content, marketIdentity?}`.
- How contexts reach the model (session/message/model-message-user-parts.ts): resource current -> "The user's current OpenChart UI context is <resource>: <id>. Treat it as the current working target unless..."; attached -> "The user attached this OpenChart resource: ..."; document -> "<attached-document label=...>text</attached-document>"; quote -> 'The user attached the following quote:' then the text between triple quotes; dig_in -> "<quoted-selection>"; plugin -> "<plugin-context>This is additional context for the user task.\ncontent:\n...</plugin-context>"; files: only image/* sent as file parts; text/plain converted to text; other mimes -> fallback text note (data: URL decoded and clipped to 8000 chars).
- Other tables: agent_run (queue), saved permission grants (permission/saved.ts), session binding.

### Rust port notes (model)
```rust
pub enum SessionKind { Chat, Delegate, DigIn, Alert, Scheduled, ChartExplain }
pub struct Session { id, parent_id: Option<SessionId>, kind, binding_key: Option<String>, anchors: Vec<Anchor>, title: String, archived_at: Option<i64>, last_read_run_id: Option<RunId>, created_at: i64, updated_at: i64 }
pub enum Part { Text{..}, Reasoning{..}, Tool(ToolPart), File{..}, Context(Context), Compaction{auto:bool}, StepFinish{..} /* optional: Workflow, Subtask */ }
pub enum ToolState { Pending{input}, Running{input,title,start}, Completed{input,output,title,metadata,start,end,attachments}, Error{input,error,start,end} }
```
Use `#[serde(tag="type", rename_all="snake_case")]`. Start with Text/Reasoning/Tool/File/Context(quote,resource)/Compaction/StepFinish; skip workflow/subtask/plugin_input/evidence/delegate/dig_in unless you adopt subagents. degenview already has src/service/llm::ChatMessage {role, content, tool_calls, tool_results}: that is the model-facing flat form; keep a richer persisted `Message{parts}` and write `to_chat_messages()` like server/agent/session/message/to-model-messages.ts.

---

## 4. Message rendering

Files: features/agent/components/thread/** (agent-thread.tsx, agent-layout, transcript.tsx 336 lines, working-trace.tsx, agent-parts/*), ag-ui/react/assistant-ui-*.ts, markdown/*.

### 4.1 Pipeline
AG-UI messages -> `convertMessages(messages,isRunning,subagents,messageInfo,subagentRunId?)` (assistant-ui-messages.ts) -> assistant-ui `ThreadMessageLike[]` -> useExternalStoreRuntime. Steps: (1) filter messages by subagentRunId scope (root = undefined; child cards recurse with their id); (2) compaction preparation; (3) user-parts conversion (metadata.parts -> attachments, quote data parts, directive chips); (4) attachToolDetails: collect ACTIVITY messages named "openchart.tool" by toolCallId, remove them from the visible list, stash into assistant message metadata.custom.toolActivities / toolSubagents (children converted recursively); (5) addMessageMetadata: custom.{sourceMessageId, workspaceRoot, sourceCompletedAt, sourceCreatedAt, finalReplyStartIndex, showActions}; createdAt = metadata.openchart.createdAt. Result memoized with replaceEqualDeep for stable references during streaming.
Roles: user, assistant (text + toolCalls), reasoning (thinking part), tool (result; pairs by toolCallId), activity (consumed).

### 4.2 Assistant turn layout
- Everything left aligned; no bubble for assistant; user messages are bubbles.
- A "Working / Worked for Ns" collapsible (working-trace.tsx) groups intermediate reasoning + tool cards of a turn. Open while the turn is incomplete (default open = !complete) and the user's toggle is remembered per completion state; elapsed = now - createdAt (ticks every 1 s) while running, else completedAt - createdAt. The FINAL answer text stays outside the trace (finalReplyStartIndex = first text part after the last tool/reasoning/data part of the last assistant message before the next user). Failed/unfinished work stays expanded.
- Final reply actions (copy, branch) shown only for the final reply of each turn and only in root scope. Branch calls `forkSession{sessionID, messageID: custom.sourceMessageId}` then selects the new session.
- One Thinking indicator (thinking-indicator.aui.tsx): when message.status is running: no parts yet -> "Thinking"; last part is a running reasoning -> last paragraph of reasoning stripped of leading # and ** and whitespace-collapsed (fallback "Thinking"); otherwise none. Shimmer label animation.
- Streaming: text parts append deltas in place (AG-UI reducer); markdown re-parsed per update (shiki/mermaid lazy; the mermaid chunk loads on first mermaid fence; DOMPurify sanitizes SVG).

### 4.3 Markdown (markdown-text.tsx 414 lines)
remark-gfm; remark-math + rehype-katex; resource-reference remark plugins (lib/resource/remark-resource-references: references to OpenChart resources become links/chips); rehypeCitationNumbers + inline-citation links (MarkdownLink with hover preview via `agent.linkPreview`); rehypeDigInAnchors (wraps text ranges stored in session.anchors with highlights that open the child dig-in session; each Part wrapper has data-dig-in-part / data-dig-in-message used by selection); shiki code highlighting inside a CodeBlock with copy button; mermaid fences as zoomable diagrams; workspace file links (click navigates to /app/workspaces?...); overflow-wrap:anywhere; KaTeX display scrolls horizontally.

### 4.4 Tool call card (tool-call.aui.tsx, tool-call.tsx)
Collapsible row: chevron, label (crossfade between shimmering "Running <title>" while running and "<title>" when done), a one-line `query` = first string-valued argument, right icon (green check when done; red X circle for failed; muted Ban for cancelled). Expanded: two panels "Request" (argsText, monospace pre-wrap) and "Result" (result text). Extras: "Open child conversation" link when activity.childSessionId; image attachments (computer-use screenshots) as clickable previews.
Status resolution (resolveToolStatus): props.isError or activity.status=="error" -> incomplete/error; status incomplete -> as is; activity.status=="completed" or result!==undefined -> complete; activity present or requires-action -> running; else as props. Title = subagent name or activity.title or tool name. Label prefix "Failed: " or "Cancelled: " when incomplete.
Specials: computer-use floating viewer (computer-use/*) plays back screenshots from activity.attachments + details.computerUse; workflow traces (workflow-trace/trace-waterfall.tsx) render OTLP spans from activity.details.trace grouped by phase then session on a common time axis.

### 4.5 TaskCard (subagent card)
Rendered instead of ToolCall when a SubagentView exists for the call. State: cancelled | failed (subagent.error or incomplete) | working (running) | done. Pill (max-w-sm rounded-2xl border) with state icon (check/X/ban/spinner/hollow dot) and label; click opens the child session read-only in the AgentPanel nested view (kind:"session"). No inline transcripts; composer and Quote hidden in that read-only view.

### 4.6 Compaction marker (compaction-marker.tsx, assistant-ui-compaction.ts)
A User message whose metadata.parts contains a compaction part is a marker. Compaction assistant summaries (messageInfo[id].compaction.userMessageId in markers) are removed from the visible list. Marker state: `complete` (messageInfo.compaction.summary true) -> "Context compacted"; `running` (isRunning, latest user message, no error, finish absent or "stop") -> "Compacting…"; else `incomplete`. custom.sourceMessageId = summary message id (so branch/edit anchor on the right id).
Server side (prompt/compaction.ts): auto-compaction when the estimated prompt tokens (chars/4 of the clipped replay projection) >= budget = min(250_000, model.limit.context, model.limit.input ?? context - min(limit.output, 32_000)); never when limit unknown or the last finished assistant is itself a summary; SUMMARY_PROMPT asks for "a detailed prompt for continuing our conversation"; the summary is sealed only after a successful visible summary; history is never deleted. Manual: /compact -> part {type:"compaction", auto:false}.

### 4.7 Error display
Below the transcript: `<p role="alert" class="agent-chat-error">` showing latestRunError(state) ?? snapshot.error. Tool failures show inside the tool card. MessageAbortedError is "cancelled", not an error toast.

### 4.8 Layout (agent-layout.tsx)
Viewport scroller with auto-scroll-to-bottom while streaming; "Load earlier messages" button at the top (history.hasMore/loading/error); empty state (prompt suggestions from the `proactive` query, only for new threads); footer holds child cards (QuestionCard, ApprovalCard, error) above the composer. SelectionToolbar (floating) appears on text selection inside the thread: "Quote" and "Dig in".

### Rust port notes (rendering)
- Crates: egui_commonmark (markdown; syntect highlighting feature) or pulldown-cmark + custom layout; KaTeX/mermaid: skip initially (math as monospace; mermaid as code block), later rasterize via resvg. Images: egui_extras::install_image_loaders + image.
- Streaming: keep each text Part as String and append deltas; cache parsed markdown keyed by a hash of the text and re-layout only the last block per frame to avoid O(n^2) on long answers. Use `egui::ScrollArea::vertical().stick_to_bottom(true)` and disable stick when the user scrolls up. While a Run is active `ctx.request_repaint_after(Duration::from_millis(33))`.
- Tool card: `egui::CollapsingHeader` with custom header (egui::Spinner while running; green/red icon via painter); id_salt = call_id so open state persists; body = two monospace read-only blocks.
- Working trace: group consecutive non-final parts; elapsed timer from Message.time.created; keep open flag in `ui.data_mut` keyed by message id + completion state.
- Thinking indicator: no shimmer in egui; animate alpha (`ctx.animate_value_with_time`) or use a Spinner.
- Pair tool results by call_id (HashMap<String, ToolResult>); `fn ui_message(ui, &Message, &ToolActivityMap, &SessionState)` stays pure from model to widgets.

---

## 5. Composer, slash commands, attachments, quote, dig in, edit, branch

Files: composer/composer.tsx (110), composer-trigger-popover.aui.tsx (265), slash-commands.tsx (182), composer-slash-commands.aui.tsx, workspace-file-mentions.tsx, attachment/attachment.aui.tsx (246), prompt-editor/prompt-editor.tsx (Lexical), edit-message/edit-message.tsx, quote/quote.tsx, lib/prompt-converter/*, common/agent/{prompt-constraint,directive-formatter}.ts, server/agent/command/**.

### 5.1 Composer UI
Rounded container (28px radius): attachments row, quote preview, optional `context` slot (Dig In shows the quoted selection with a dismiss X), SlashCommands popover, `LexicalComposerInput` (contenteditable rich text editor; placeholder "Ask anything, or @ a workspace file"; submitMode "enter"; dir=auto), CommandArgumentHint, WorkspaceFileMentions (@ trigger popover listing files of the selected workspace), bottom bar: [+ attach] [leading: model picker + workspace picker] ... [Send (ArrowUp) or Stop (square) while running]. While `thread.isRunning` Send is replaced by Stop (the pane does not queue user prompts). Composer disabled when snapshot.loading, no model resolved, or submitting.
Paste handler: clipboard files -> addAttachment (images only). Drag-and-drop dropzone over the composer.
Draft restoration: failed submit restores text/quote/attachments into an EMPTY composer of that Session only. Initial draft applied once in a layout effect.

### 5.2 Prompt conversion (lib/prompt-converter/converter.ts)
`ComposerDraft = {text, quote?: {text, messageId}, attachments: CompleteAttachment[]}`. `toPromptParts`: leading command (`readLeadingCommand`) -> `buildCommand` parts, else a text part if non-empty; prepend the quote context part; append one file part per image attachment (`{type:"file", mime, filename, url: dataURL}`); non-image attachment -> error "Only image attachments are supported." `fromPromptParts` is the inverse (restoring saved prompts/edit); round trip must be lossless (AGENTS.md): draft->parts->draft and parts->draft->parts preserve fields and order; unsupported parts are rejected, never dropped.
Directive chip syntax (common/agent/directive-formatter.ts): `:<type>[<label>]{name=<id>}` with escapes for \ ] } newline; regex `:([\w-]{1,64})\[((?:\\.|[^\]\\\n])+)\](?:\{name=((?:\\.|[^}\\\n])+)\})?`. Types: "command" and file mentions. `readLeadingCommand(text)`: a leading directive of type command -> `{command:id, arguments: rest minus one leading whitespace}`; or plain regex `^\/([^\s/]+)(?:\s([\s\S]*))?$`.

### 5.3 Slash commands
Catalogue from `agent.commands`: `[{name, type:"workflow"|"compaction", description, argumentHint?, hints:["$1","$ARGUMENTS"]}]` (server/agent/command/catalog.ts): compact, best-of-n, multi-turn-debate, multi-angle-research, thesis-killer, hypothesis-race, find-laggers, dispatch. Popover triggers when text matches `^\/([^\s/]*)` with the cursor inside the leading token; shows <=5 rows (height capped by visible space above), icons (workflow / minimize), Retry on query error, keyboard highlight with scrollIntoView; selecting inserts a command chip directive.
Build: `buildCommand{command, arguments}` -> parts. Template expansion (command/template.ts): args tokenized by `(?:\[Image\s+\d+\]|"[^"]*"|'[^']*'|[^\s"']+)` with surrounding quotes trimmed; `$1..$n` positional; the highest-numbered placeholder captures the rest; `$ARGUMENTS` = raw argument text; a template with no placeholders appends "\n\n"+args. Examples: /compact -> `[{"type":"compaction","auto":false}]`; /dispatch <task> -> `[{"type":"workflow","workflow":"default:workflows/dispatch.workflow.ts","args":{"task":"..."}}]`. Every command must be reversible (restore rebuilds parts and deep-compares; a broken inverse is an internal defect, not user error). CommandArgumentHint shows `argumentHint` under the input while a command chip is present.

### 5.4 Attachments
assistant-ui `SimpleImageAttachmentAdapter`: images only; reads file to a data URL; attachment shape `{id, type:"image", name, contentType, status:{type:"complete"}, content:[{type:"image", image: dataURL}]}`. Pending attachments (requires-action) are completed at send (`prepareComposerDraft` awaits adapter.send); incomplete -> error "Wait for attachments to finish loading." Errors surface as toast "Couldn't attach file". Server forwards only image/* to the model as file parts.

### 5.5 Quote and Dig In
- Quote: SelectionToolbar "Quote" sets `composer.quote = {text, messageId}`; preview above the input; sent as `context{kind:quote}` part first. Editing a user message recovers the quote from a `data:quote` content part.
- Dig In (enabled only when the selection lies inside one Part element [data-dig-in-part], session.kind != "dig_in", and not readOnly): selection -> `{sessionID, messageID, selection:{partId,text,startOffset,endOffset}}` (text offsets within the rendered Part). The panel opens in "pending" state (no child yet). The child session is created lazily on the FIRST send (`digInSession`) and reused for retries; the child gets a copy of history up to the message, kind=dig_in, title `"Dig in: <selected text>"`; parent.anchors += {...selection, childSessionId}; allowed only on non-synthetic non-blank TEXT parts (else BranchUnavailable). Usage for dig-in children counts only messages after the marker.

### 5.6 Edit and branch
- Edit user message (only when session.kind=="chat" and not readOnly): `truncateSession{sessionID, messageID: <preceding assistant sourceMessageId, or null if first>}` then `prompt` with the edited draft. Truncate is rejected with SessionBusy if the session has an active Run, TruncateUnavailable if kind!=chat or the target is not a completed assistant message. Truncate also drops anchors whose parts no longer exist. On failure the edit draft is restored. Edit is disabled while running/submitting/loading or no model.
- Branch (fork): `forkSession{sessionID,messageID}` -> new chat "Branch of <title>" with history copied through that message; the UI selects it. SessionPicker is disabled while fork/create is pending.

### Rust port notes (composer)
- egui: `egui::TextEdit::multiline(&mut draft.text).desired_rows(1).hint_text("Ask anything")`. Enter (no Shift) submits: consume the key BEFORE the TextEdit runs (`ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))`); Shift+Enter inserts a newline.
- Slash popover: when text starts with "/" and the cursor is in the first token, show an `egui::Area` (Order::Foreground) anchored above the input with up to 5 filtered rows; Up/Down/Tab/Enter via consumed keys; accept replaces the token with "/name ". No Lexical chips: keep plain text "/cmd args" and parse at send (read_leading_command, same regex) instead of a rich-text editor. Port template::expand verbatim (small hand tokenizer or regex crate).
- Start with /compact (manual compaction); add workflow-style commands later. `trait Command { fn name(); fn description(); fn build(&self,args:&str)->Vec<PartInput>; fn restore(&[PartInput])->Option<String>; }`.
- Attachments: rfd::FileDialog for picker, arboard clipboard image paste, ctx.input(|i| i.raw.dropped_files) for drops; encode with image -> PNG -> base64 data URL; restrict to image/*; thumbnails as egui::Image with a remove (x). Anthropic request block: `{"type":"image","source":{"type":"base64","media_type":"image/png","data":"..."}}`.
- Quote: egui labels can be selectable but expose no selected-text API; practical approach: per-message "Quote" action (whole message, or the current clipboard text). Dig In: skip, or implement as per-message "Ask about this" creating a child session.
- Edit/fork: per-message action menu; edit = delete rows after the message + resend; fork = copy rows into a new session.

---

## 6. Session lifecycle

- Create: lazily on first send via `createSession{title?}`; default title "New session"; kind chat. "New chat" in the pane = `selectSession(undefined)` (draft only, nothing persisted). Mounting never creates or submits.
- First message: the server generates the title (prompt/title.ts): root sessions only (not parent/delegate), only while the title is still the default, only on the first real user turn (exactly one user message with a non-synthetic part), profile "title" with a TIER1 model, 60 s timeout, errors logged not surfaced, re-reads the session before writing so user renames made during inference win; title-casing with a minor-words list; special regex for "track/monitor/watch" requests. A title change arrives as STATE_DELTA /session plus directory invalidation.
- List: `listSessions` infinite query, pages of 15 (max 100), order updatedAt desc then id desc (or createdAt), cursor binds order + filters. Only unarchived root chat and chart_explain sessions. `isActive`/`isUnread` drive the sidebar indicator (session-indicator.tsx). The left sidebar (nav-chats.tsx) and the SessionPicker list the same data.
- Rename: RenameSessionDialog -> `renameSession` -> invalidate sessions queries. Archive: `archiveSession` (soft).
- Resume: select a session; AgentThread mounts with key=sessionID; the store handle subscribes (observation + history); the server publishes a snapshot (latest 5 turns); older turns page in on scroll. Running Runs show live because the snapshot includes open parts.
- Read tracking (use-session-read.ts): when the thread is visible, the window focused and document visible, the latest run has ended (finishedAt != null) and `lastReadRunId < latestRunId` (ids compare lexicographically, ascending), call `markSessionRead{runId}`; re-evaluated on window focus and visibilitychange. The server only advances lastReadRunId (never back) and does not touch updatedAt.
- Bound sessions: `getOrCreateBoundSession{key,kind,title}` ensures a binding row; the "current" session of a binding = newest by createdAt desc, id desc; inserts only if none exists. Used for chart-explain (`drawing:<drawingId>`), alerts, etc.
- Model/workspace per session (agent-view.tsx): model = explicit pick ?? lastUserInfo.model (messageInfo of the last user message) ?? model of failed/in-flight submission ?? initialModel; then `resolveModel(providers, {providerID,modelID,selectedVariant})` (variant kept only if in availableVariants); fallback = config default (config.models.defaultModel) or the first provider model whose `tier` satisfies MODEL_TIER_IDS[tier-1]===id. Workspace = explicit ?? lastUser.workspaceId ?? submission ?? supplied ?? default workspace. While the session is loading the model is undefined and the composer disabled.

### Rust port notes (sessions)
- Tables: `sessions(id, parent_id, kind, binding_key, title, archived_at, last_read_run_id, created_at, updated_at)`, `messages(id, session_id, role, data json, created_at)`, `parts(id, message_id, data json)`, `runs(id, session_id, intent_id UNIQUE per session, status, queue_position, created_at, started_at, finished_at)`. Keyset pagination: `WHERE (updated_at,id) < (?,?) ORDER BY updated_at DESC, id DESC LIMIT n+1`.
- egui: session list as a popup/ComboBox in the pane header with "load more" at the end (ScrollArea::show_viewport to detect the end).
- Title generation: cheap model call (haiku tier) in a detached tokio task after the first Run starts; compare-and-set on the default title.
- Startup recovery: mark rows with status running as failed and append an aborted/error marker to their last assistant message; never auto-resume.
- Per-session serialization: `HashMap<SessionId, mpsc::Sender<RunRequest>>` with one tokio task draining a FIFO per session; submit returns the queued Run immediately (UI shows "queued").

---

## 7. Cancel / abort

- UI: `ComposerPrimitive.Cancel` (Stop button, aria "Stop generating") shown while running; `onCancel` -> `session.cancel()` -> `agent.cancel{sessionID}`. On error: toast "Couldn't stop the agent" and rethrow.
- Server (router.ts ~253): `execution.interrupt(sessionID)` then `execution.wake(sessionID)`. Interrupt cancels the Effect fiber of the CURRENT Run only; accepted queued Runs remain and the next is claimed after cleanup.
- Cleanup order (processor): finish open outputs; for each unfinished Part: TEXT_MESSAGE_END / REASONING_MESSAGE_END + REASONING_END / TOOL_CALL_RESULT with error + ACTIVITY_DELTA; STATE_DELTA /messageInfo/<id> with completedAt and error (MessageAbortedError for interruption); remove pending permissions/questions for the Session; THEN the Run is written `stop` (pure interruption) -> `STATE_DELTA /runs + RUN_FINISHED` (not RUN_ERROR); failures -> `failed` -> RUN_ERROR. Partial transcript stays visible. sessionOutcome reports "cancelled" for MessageAbortedError.
- Idle watchdog (processor/idle.ts withIdleTimeout): model-silence deadline; progress/deltas refresh it; busy tool execution suspends it; SDK retries disabled, no retry after projection/execution begins. (The deadline value was not read.)
- Client disconnect, tab close or detach NEVER cancels execution. A server restart fails running Runs (no replay).

### Rust port notes (cancel)
`tokio_util::sync::CancellationToken` per Run; pass child tokens to the HTTP stream (`tokio::select!` between `token.cancelled()` and `stream.next()`) and to tool execution (cooperative). On cancel run a `cleanup()` that closes open Parts and writes error results for pending tool calls (Anthropic requires every tool_use to have a tool_result in the next user turn; when resuming a transcript with a dangling tool_use synthesize `{type:"tool_result", is_error:true, content:"Cancelled"}`), then marks the Run stopped and starts the next queued Run. degenview agent.rs currently uses an AtomicBool and returns `LlmError::Cancelled`; keep that error as the stop signal. Dropping the reqwest response aborts the request. Keep agent.rs's loop caps (MAX_ROUNDS=12, MAX_REPEATS=3) as a safety net.

---

## 8. Permission prompts and questions to the user

### 8.1 Permissions (server/agent/permission/*)
Request (permission/types.ts): `{id:"per_...", sessionID, action (e.g. tool name or "run_command"), resources: string[] (every target must be allowed), save?: string[] (patterns remembered on "always"), metadata?: JSON object (display only), source?: {type:"tool", messageID, callID}}`. Reply: `{requestID, reply:"once"|"always"|"reject", message?}`.
Evaluation: ordered rules `{action, resource, decision: allow|deny|ask}` (wildcards: `*`=0+ chars incl. "/", `?`=1 char; whole-string match); the LAST matching rule wins; no match = ask; missing profile = deny; across multiple resources deny > ask > allow; saved "always" grants never override a configured deny; saved grants are application-wide (not session/agent scoped) and persisted; pending requests are process-local. Provider-native approvals (Claude Code CLI tools) use `agent:null` = skip profile rules but keep approval + saved grants.
Flow: a tool enters execution -> `ask` registers the request and publishes `STATE_DELTA /permissions` (the complete pending list for this session AND delegated descendants, each keeping its own sessionID), then waits on a Deferred WITHOUT holding any barrier; the Run stays "running" (no RUN_* events). Reply: once -> release; always -> persist declared patterns, release, re-evaluate other pending (matching ones may auto-release); reject without message -> DeclinedError -> abort execution -> cleanup -> Run failed (RUN_ERROR); reject with message -> CorrectedError(feedback) returned to the model as a recoverable tool failure; reject also rejects all other pending requests of the same Session. Cancel interrupts waits and removes pending. Late observers see the same pending list in their snapshot.
UI (agent-thread.tsx): per request an `ApprovalCard role="group" aria-label="Permission request"`: title `Allow <action>?`, subtitle "OpenChart Agent requests your approval.", body lines `Request: <resource>` per resource and `Always allows: <pattern>` per save pattern, expandable details = pretty JSON of metadata; buttons Deny (reject), Always allow (only when save[] non-empty), Allow once. All disabled while snapshot.loading or any reply is in flight (single `pendingPermission` id); reply error -> toast "Couldn't submit permission response". Cards render at the bottom of the thread above the composer.

### 8.2 Questions (server/agent/question/*)
The model asks via a tool: `Question.ask{sessionID, questions[]}`. Request: `{id:"que_...", sessionID, questions:[{id, header, question, options:[{label,description}], multiple, allowFreeform, secret}]}`. Reply: `{type:"answered", answers:{[questionId]: string[]}}` or `{type:"skipped"}`. Server validation (question.ts ~130-165): answers must contain exactly all question ids; each has >=1 non-blank value; single-choice => exactly one value; no duplicate values; if !allowFreeform every value must equal an option label; else InvalidReply "Answer every question using its available choices or text input."; unknown/stale requestID -> NotFound. Process-local (not persisted); interruption removes it; replies never create a User message/Run; the answer goes into the provider tool transcript. Published as `STATE_DELTA /questions`.
UI (question-card.tsx): card (max-w-sm rounded-2xl) with a Questionnaire stepper (progress "1/3", Previous/Next, per-question title = question text, description = header (+ " · Select all that apply" if multiple), radio/checkbox choices with label + description, optional free-text input (password type if secret; placeholder "Or type your own answer…" or "Type your answer…")), "Please answer this question to continue." validation, "Skip questions" (sends skipped) and "Submit answers" ("Sending…" while pending). Double-submit guarded by a ref. Errors inline (role=alert).

### Rust port notes (permissions/questions)
- Types: `struct PermissionRequest{id, session_id, action, resources:Vec<String>, save:Vec<String>, metadata:serde_json::Value, source:Option<ToolSource>}`, `enum PermissionReply{Once, Always, Reject{message:Option<String>}}`. Pending map `HashMap<PermissionId,(PermissionRequest, oneshot::Sender<Result<(),Denied>>)>` in `Arc<Mutex<..>>`; the tool task awaits the oneshot with tokio::select! on cancellation. The UI reads the pending list from shared state each frame.
- Rule matcher is ~30 lines (manual * and ? glob, no regex needed). Persist always-grants in your store.
- UI: `egui::Frame::group` card above the composer with three buttons; disable all while a reply is in flight; default destructive tools (drawing delete, orders if ever added) to ask; set allow rules for read-only chart analysis tools so users are not prompted.
- Questions: RadioButton/Checkbox list, `TextEdit::singleline(..).password(secret)`; port the validator exactly.

---

## 9. Usage / cost bar

Files: features/agent/components/agent-view/session-usage-bar.tsx (139), lib/agent/session-usage.ts, server/agent/session/message/store.ts readUsage (~1031-1110).
- Position: one quiet text row between the header and the conversation, only when a sessionID exists and `usage.steps > 0`. Text: `Context 45.2k / 200.0k · Opus: 80.1k  Haiku: 3.2k · $0.1234` (window part only if model.limit.context is known). Amber + " — long" when `context > CONTEXT_WARNING_TOKENS (200_000)`. Click opens a popover: "Main session context N tokens now of W window" (+ "Above 200.0k quality can drop; consider /compact or a new chat." when warned) and a table (Model | In | Out | Cache | Cost) per model plus a Total row; footer "Token count per model = in + out + cache. Cost uses catalog prices: an estimate, not a bill."
- Formatting: `formatTokens`: >=1e6 -> "X.YM", >=1e3 -> "X.Yk", else rounded integer. `formatCost`: >=1 -> "$X.XX" else "$X.XXXX".
- Query: `usage{sessionID}`; the queryKey includes `trigger = "<completed assistant message count>:<sum of cost toFixed(6)>"` computed from messageInfo (entries with tokens and completedAt != null), so it refetches when a step completes; `refetchInterval: 5000` while a Run is active; placeholderData = previous (no flicker); staleTime Infinity.
- Server computation: session tree (Session + descendants; Dig-In children only count messages newer than their marker; Dig-In copied history excluded); assistant messages only; group by (providerID, modelID) summing data.tokens.{input,output,reasoning,cache.read,cache.write} and data.cost; steps = count of step-finish parts per model; models sorted by (in+out+cacheRead+cacheWrite) desc; `cost = sum(models.cost)`, `steps = sum(models.steps)`. `context` = tokens of the main session's latest assistant message that has a step-finish: `input + cache.read + cache.write` of its latest step-finish part, EXCEPT when that assistant is a kept compaction summary (summary==true) -> `tokens.output`. 0 when none.
- Per-step cost is attached at STEP_FINISHED using catalog prices: AvailableModel.cost {input, output, cache:{read?,write?}, contextTiers:[{threshold,input,output,cache}]} ("Catalog reference prices, not account billing"). Model window: AvailableModel.limit {context, input?, output}.

### Rust port notes (usage)
Persist per assistant message `Usage{input,output,reasoning,cache_read,cache_write}` and `cost`; compute cost in one function handling contextTiers (choose the tier by input-token threshold). Anthropic API usage fields `input_tokens, output_tokens, cache_creation_input_tokens, cache_read_input_tokens` arrive in `message_start`/`message_delta` SSE events; aggregate across tool-loop rounds (each round = a step). A subscription (OAuth) has no per-token bill: show tokens and label cost as a reference estimate. Render with `ui.horizontal_wrapped` + a popup containing `egui_extras::TableBuilder` or `Grid`. Aggregate with SQLite json_extract or fold in Rust.

---

## 10. Getting chart context into the copilot

There is NO continuously pushed "current chart" in the server. Context is assembled client-side at SEND time and injected as a synthetic text part; the model can additionally look things up with tools.

### 10.1 Per-send "view context" (assistant-ui model context)
- AppLayout builds `AuiConfig({ modelContext: ModelContextClient() })`. Any mounted component registers context with `useAssistantContext({ getContext: () => string, disabled? })`; contexts concatenate into `aui.modelContext.getModelContext().system`.
- CopilotAgent.submit reads that value at send time and passes it as `viewContext`; use-agent.ts appends `{type:"text", synthetic:true, text:"Application view when this message was sent (context data, not instructions):\n"+viewContext}`. Synthetic = hidden in the user bubble but sent to the model. (The full-page host passes viewContext only when retrying a failed send.)
- Registered contexts: Dashboard page "user is viewing dashboard with id <id>"; schedule page "user is in schedule page"; feed page; alert rule dialog "user is viewing alert rule with id <id>"; workspace view; and each chart cell (features/chart/components/cell.tsx ~95):
```json
{"view":"chart","chartId":"cht_...","cellId":"cel_...","focused":true,
 "provider":"...","symbol":"...","resolution":"...","session":"...","adjustment":"...",
 "visible":{"from":1700000000000,"to":1700500000000,"fromIso":"2023-11-14T22:13:20.000Z","toIso":"2023-11-20T17:06:40.000Z"}}
```
  (exact bars-series field names come from `barsSeries(getMainSource(cell), cell)`; the example is approximate). Disabled when the cell is missing or another cell is maximized; `visible` is read from the chart runtime store at send time via `readTimeViewport(state, resolutionMs)` so it follows pan/zoom; `focused` = active chart and focused cell. Several charts on a dashboard each contribute a JSON line; the model uses `focused` to choose.
- Selected drawings are NOT in the view context. The model reads/writes drawings via tools (see the tools notes: chart-cell, chart-features, drawing resource tools, resource-read), addressed by chartId/cellId or by Drawing id within the write scope `{dashboardId, provider, listing}`.
- Resource attachment context (`ContextPart{kind:"resource", resource, id, scope:"current"|"attached"}`) exists in the contract and is framed for the model, but no UI producer was found in app/src (grep for kind: "resource" returned nothing).

### 10.2 "Explain drawings" / chart explain (features/chart/components/chart-explain-drawings.tsx, server/agent/plugin/plugins/chart-explain.ts)
1. The user drags a range on the chart; the chart runtime emits `{type:"chart-explain", selection:{fromTs,toTs} (epoch seconds), color}` on `chart.output$` (a draft band shows in state.chartExplain.draftBand meanwhile).
2. `ChartExplainDrawings` saves a Drawing resource `{id: uuid, type:"agent_session", anchors:[], range:{from: fromTs*1000, to: toTs*1000}, style:{lineColor}, locked:true}` (drawingMutation; scope = dashboard + provider + listing).
3. `getOrCreateBoundSession{key:"drawing:<drawingId>", title:"Explain <SYMBOL> selection", kind:"chart_explain"}`.
4. `prompt{sessionID, model: agent.defaultModel, parts:[{type:"plugin_input", input:{type:"chart_explain", drawingId, resolution, session, adjustment}}]}` (throws "Choose an available agent model before explaining a selection." when there is no default model). The draft band is removed in a finally block.
5. Server plugin `chart-explain` (agents ["analyst"], inputs ["chart_explain"]) hook `run.before`: requires exactly one chart_explain input; loads the drawing (must be type agent_session) and verifies the bound session is THIS session (kind chart_explain); reads bars from the Feed for [from,to] (max 5,000 bars; keeps rows with finite positive OHLC, high >= max(open,close), low <= min(open,close); skips invalid, errors if none or too many); computes a RangeBrief (open/high/low/close, change %, waves with start/end price/bars) and emits a plugin ContextPart containing a long task prompt: research material moves with web search, cross-check timing, save each warranted event as an annotation Drawing with data.id = `chart-explain:<drawingId>:event:<source URL>` in the exact write scope, zero annotations is valid, report counts. Prices formatted with adaptive digits; times ISO UTC.
6. Progress on the chart: `BoundDrawing` uses `useBoundSession(transport, "drawing:<id>")` -> `progress` (last <=3 lines of assistant/reasoning text, or "Queued…"/"Thinking…") written into chart state `drawings.sessionProgress[id] = {startedAtMs, progressLog:[{text,atMs}]}`; cleared on unmount/finish; errors as ResourceNotice with retry. useBoundSession derives execution state: own active run, or the parent's workflow span running, else sessionOutcome.
Result: the agent creates annotation drawings through its tools; the chart re-renders from the Drawing resource list.

### Rust port notes (chart context)
- Build `fn view_context(&App) -> Option<String>` returning JSON per visible chart (symbol, timeframe, session/adjustment, visible time range from the chart viewport, focused flag, plus cheap extras: last price, active indicators, `"selected_drawings":[ids]`, an improvement over OpenChart). Append as a synthetic hidden user text part exactly like use-agent.ts. In degenview inspect src/ui/chart (canvas.rs, object_tree, series.rs) for viewport/selection state.
- "Explain range": add a drag-range interaction in src/ui/chart that creates a bound session keyed `drawing:<id>` and submits a prompt built in Rust from the template above; compute the RangeBrief with a pure function over bars (unit-testable). Mirror per-session progress lines onto the chart overlay.
- Keep context labelled "(context data, not instructions)" to resist prompt injection through symbol names, etc.

---

## 11. Model picker (UI-facing shape only)

- `client.models.list` -> `AvailableProvider[] = [{id:"claude-code", name:"Claude Code", models:[AvailableModel]}]`; AvailableModel (common/models/src/model-provider.ts): `{kind:"language", id, aliases?, providerID, name, description?, tier?: int>=1, capabilities:{temperature?, reasoning?, attachment?, toolcall?, input:{text,audio,image,video,pdf}, output:{...}}, cost?:{input, output, cache:{read?,write?}, contextTiers:[{threshold,input,output,cache}]}, limit?:{context, input?, output}, availableVariants?: string[]}`. Discovery is cached per provider for 1 hour (failures not cached). Discovery results (not_installed / authentication_required{login:{executable,args}} / ready{provider}) belong to the auth notes.
- The menu shows only models where `MODEL_TIER_IDS[tier-1] === id` (aliases tier1..tier5); an item = name + provider name + provider logo; an "effort" selector is appended when availableVariants exist (Default + variants). Selection = `{providerID, modelID, selectedVariant?}`; the trigger shows a "Setting up…" spinner while a provider install runs (providerSetup query polls every 1 s while status==running). Error row "Retry models". Disabled while loading/submitting.
- Rust: `egui::ComboBox` for model + a second for effort. degenview already has src/pine_studio/ai/models.rs and src/service/llm/prefs.rs; reuse. Map effort to an Anthropic extended-thinking budget.

---

## 12. Error handling and edge-case checklist

1. HTTP prompt failure -> mutation error; draft restored into the empty composer of the same session; toast/ResourceNotice. Retries reuse the existing session ID, never create a second session.
2. Concurrent sends: the composer swaps Send for Stop while running; programmatic submissions during a Run are queued by the server (FIFO) and show runs[].status "queued" (queuePosition).
3. Reconnect: client drops the initialized flag and re-requests a snapshot; MESSAGES_SNAPSHOT replaces the cache (including order/deletions) and resets history paging. Unfinished parts reopen via start events without content replay.
4. Slow-subscriber overflow (queue 256) -> stream error -> reconnect + snapshot.
5. Delayed snapshot request around reconnect: first matching snapshot by sessionID wins; stale HTTP failures ignored if a snapshot already applied.
6. Message whitespace: published text is trimEnd()'d; final trimming needs no snapshot.
7. Text visibility flips (synthetic) force a replacement snapshot.
8. Tool results truncated to 500 chars on the wire; full output only server-side/model-side.
9. Tool failure != Run failure; the model decides. Reject-with-message returns feedback to the model; reject-without-message ends the Run as failed.
10. Delegate/child sessions: user input private; attribution via subagentRunId; permissions from children aggregated into the parent's list with original session IDs; TaskCard opens the child read-only.
11. Truncate/edit only on idle chat sessions; branch/dig-in on any completed assistant message; dig-in only from visible non-synthetic text.
12. Session list excludes delegate/dig_in/alert/scheduled children and archived; chart_explain sessions are included.
13. Process restart: Runs left running -> failed; pending permissions/questions vanish; saved grants persist.
14. Context window: warn above 200k tokens; auto-compaction near the ~250k budget; unknown limit disables auto-compaction.
15. Title generation never overwrites a user rename.
16. Unread marker only advances; evaluated only when visible and focused.

---

## 13. Suggested Rust module layout (degenview)

```text
src/copilot/                      (new; share only service/llm + keychain with pine_studio::ai)
  mod.rs            CopilotState (open, width, current session, drafts), public API for chart UI
  model.rs          Session, Message, Part, ToolState, Run, Usage (serde types)
  store.rs          rusqlite persistence + keyset pagination + startup recovery
  runtime.rs        run queue per session, Run loop (LLM stream -> parts -> tools -> loop), cancellation, title task, compaction
  events.rs         AgentEvent enum, channel plumbing + egui::Context repaint
  permission.rs     rule evaluation + pending map + oneshot
  question.rs       ask/reply/validate
  commands.rs       slash command registry + template expansion
  context.rs        view_context() + chart-explain brief
  usage.rs          cost calc + aggregation
src/ui/copilot/
  panel.rs          SidePanel, header (session picker, new, close), usage bar
  thread.rs         transcript (ScrollArea, working trace, final answer, load-more)
  cards.rs          tool card, task card, approval card, question card, compaction marker
  composer.rs       input, slash popover, attachments, model/effort pickers, send/stop
  markdown.rs       egui_commonmark wrapper with streaming cache
```
Dependencies to add if missing: tokio (rt-multi-thread, sync, time, macros), tokio-util, reqwest (json, stream, rustls-tls) or keep the existing HTTP client, futures-util, serde/serde_json, rusqlite (bundled), ulid or uuid, egui_commonmark, egui_extras, image, base64, rfd, arboard, thiserror. Egui state updates stay on the UI thread; producers send events + `ctx.request_repaint()`.

Streaming LLM loop sketch (Anthropic Messages API over SSE): events `message_start, content_block_start{type: text|thinking|tool_use}, content_block_delta{text_delta|thinking_delta|input_json_delta}, content_block_stop, message_delta{stop_reason, usage}, message_stop` map to TextStart/Delta/End, ReasoningStart/Delta/End and ToolStart (accumulate input_json_delta; emit ToolArgs once at content_block_stop, matching OpenChart's "complete args once"); then execute tools (in parallel where independent), append a tool_result user message and loop until stop_reason != "tool_use". Each iteration is one step (STEP_STARTED/FINISHED with usage/cost), which mirrors OpenChart's Prompt re-reading the transcript after each tool round (Assistant A1 -> A2 within one Run).

## 14. Gaps / not covered

- Server tool catalogue (server/agent/tool/tools/*: chart-cell, chart-features, drawing writes, resource-read, tea-run, publish-post ...), profiles and prompt layer: covered by other notes.
- Authentication and the Claude Code CLI provider binding (server/models, common/models): other notes; the UI only consumes `models.list`, `models.setupState` and `models.changed`.
- Workflow engine (server/agent/workflow, trace-waterfall): only summarized.
- Not read: exact JSON of models.setupState, the link-preview router, prompt suggestions (`proactive`), the Hose websocket, docs/architecture/agent.md and permission.md.
- Not verified: Lexical editor key handling (Enter/Shift+Enter), the exact stick-to-bottom logic in agent-layout.tsx, the idle-timeout constant, contextTiers pricing semantics, and the precise chart-cell context field names.
- PROTOCOL.md says the default history page size is 1 while the code constant is 5; trust the code.
