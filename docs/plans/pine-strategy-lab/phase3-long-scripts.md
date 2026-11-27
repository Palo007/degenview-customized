# Phase 3 plan: long scripts in pieces (owner picked Option 1, 2026-11-25)

Branch: feat/pine-studio-claude-code (after ff00bb3d). Applies to BOTH assistant backends (API key and Claude Code).

## Problem
src/pine_studio/ai/prompt.rs:17 MAX_SOURCE_CHARS = 200_000; ai_send (src/pine_studio/ai/host.rs:340) refuses longer scripts ("This script is too long to send to the assistant."). The owner's X11.pine has 6,645 lines / 346,584 chars. Below the cap, every request still pastes the whole script into the last message (prompt::build_messages -> user_turn), ~100k tokens a request for such a script.

## Design
1. Cap: use crate::mcp::pine::MAX_SOURCE_CHARS (1_000_000, src/mcp/pine/mod.rs:138) instead of the local 200_000 copy (its comment claims they match; they do not). Delete the local const; if layering forbids pine_studio -> mcp, keep a local const = 1_000_000 with a test asserting equality.
2. INLINE_SOURCE_CHARS = 40_000 (prompt.rs). Script at or under it: unchanged (pasted whole). Over it: user_turn sends, instead of the script, an OVERVIEW: name of the declaration line (indicator/strategy/library + its line), total lines and characters, an outline with line numbers (top-level functions/methods/types with their line ranges, input.* declarations, strategy.* order calls, plot/plotshape count), the compiler diagnostics as today, and one sentence: "The script is long, so it is not pasted: use outline_script, find_in_script and read_script to see the parts you need." Build the outline from an existing source of truth: pine_studio::editor::symbols (SymbolTable, lexer-based, works on broken code) and/or the parser's top-level statements; no new parser. Cap the outline (e.g. 300 lines) with "…N more".
3. New read tools in src/pine_studio/ai/tools.rs (Kind::Read, every mode):
   - outline_script: no args, returns the same outline for the CURRENT draft (after edits).
   - find_in_script {query: string, regex?: bool, max?: int (default 40, cap 80)}: matching lines as "12: text", plus total match count; plain substring by default (case-sensitive), regex via the regex crate only if it is already a dependency (check Cargo.toml; do NOT add crates — else substring only, no regex arg).
   Labels in ToolBox::label ("Outlining the script", "Searching for …"). Specs in spec(). These are run-scoped tools for the Claude Code path automatically (PineRunTools uses toolbox.specs()).
4. write_script on a draft over INLINE_SOURCE_CHARS: refused as an error answer telling the model to use edit_script (sending a whole long script back costs as much as the script).
5. Prompts (agent_system_prompt, all modes): the "current script is in the last message" sentences become "the current script, or for a long script an overview, …"; mention outline_script and find_in_script. Keep the text short.
6. Fallback with no tools (server refused tools; prompt::system_prompt whole-script path): for a script over INLINE_SOURCE_CHARS, the request fails with a clear notice: "This script is too long for a model without tools. Choose Claude Code or a model that supports tools." Find where the fallback is chosen (agent.rs refused_tools) and handle it there or before sending.
7. The line under the composer may say "long script: sent in parts" when over INLINE (only if it fits the existing pattern cheaply).
8. Tests: overview instead of script above the threshold (and whole script below), outline content on a small fixture with functions/inputs/strategy calls, find_in_script (hits, no hits, cap, line numbers 1-based, CRLF), write_script refused on a long draft, edit_script still works on a long draft, cap now 1,000,000 (a 346k script is accepted by ai_send), fallback refusal for long scripts.
9. Docs: docs/ai-assistant.md (long scripts section: threshold, overview, tools, cap). changes/pine-assistant-long-scripts.md: "new: The Pine Studio assistant works with long scripts (up to a million characters): it reads them in parts instead of sending the whole script each time."
