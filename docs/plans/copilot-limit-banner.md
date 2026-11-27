# Fix: usage-limit banner shows the wrong reset (owner report 2026-11-25)

## What the owner sees
Co-pilot pane banner: "You are close to your Claude usage limit. Resets at 03:00."
The limit that is close is the WEEKLY subscription limit; it resets Sat 03:00. The banner shows only
a clock time, so it reads as "tonight 03:00", and it does not say which limit it means.

## Cause (checked in code)
- The CLI's rate_limit_event carries more than we read. Real sample from a run log:
  {"rateLimitType":"five_hour","resetsAt":1795466400,"status":"allowed_warning","surpassedThreshold":0.9,
   "unifiedWindows":{"five_hour":{"resetsAt":...,"status":"allowed_warning","utilization":0.93}, ...}}
- src/service/llm/claude_code/protocol.rs:153 RateLimitInfo reads only status and resetsAt.
- src/model/copilot/usage.rs:257 LimitNotice keeps only rejected + resets_at.
- src/ui/kit/chat/usage.rs:27 usage_banner_text prints clock_time(...) = time of day only, no weekday.

## Fix
1. protocol.rs RateLimitInfo: add rate_limit_type (serde rename "rateLimitType", String),
   utilization / surpassed_threshold (Option<f64>; take unifiedWindows[rate_limit_type].utilization
   first, else surpassedThreshold). Keep #[serde(default)] so unknown shapes still parse.
2. model/copilot/usage.rs LimitNotice: add window: LimitWindow { FiveHour, Weekly, WeeklyModel(String), Other }
   (from "five_hour", "seven_day", "seven_day_opus"/"seven_day_sonnet", other) and used: Option<u8> (percent).
   headline(): "You have used 93% of your weekly Claude limit." / "Weekly Claude limit reached."
   (5-hour: "5-hour"; unknown window or no percent: today's words).
3. translate.rs:177 pass the new fields into LimitNotice::from_status.
4. ui/kit/chat/usage.rs usage_banner_text(limit, now_ms, offset): reset text
   - same local day: "Resets at 03:00."
   - within 7 days: "Resets Sat 03:00."
   - else: date_time_text. Add a weekday helper in ui/kit/time_text.rs if none exists.
   Both the co-pilot pane and the Pine Studio panel use this widget, so both get the fix.
5. When two windows warn in one run, keep the most severe (rejected first, then highest percent);
   today the last event wins (check where AgentEvent::RateLimit is stored in host/copilot and pine_studio/ai).

## Tests
- protocol: parses the sample above (five_hour, 0.93) and a seven_day sample; old shape still parses.
- headline per window and percent; rejected wording.
- banner text: same day -> "Resets at 03:00."; Wed now, Sat reset -> "Resets Sat 03:00."; >7 days -> date.
- update src/ui/copilot/tests.rs:539 expectation.

## Size
One small packet (~5 files). No saved-data change. Changelog: changes/<slug>.md "fixed: the usage-limit
warning names the limit (5-hour or weekly) and the reset day".
