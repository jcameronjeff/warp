# Render MCP app widgets — Tech Spec

Product spec: `specs/mcp-app-widgets/PRODUCT.md`

## Context

Warp is a tools-and-resources-only MCP client built on `rmcp` 1.6 (`crates/mcp/`, managed by
`app/src/ai/mcp/`). MIME types travel end to end but nothing branches on them, and widget
payloads are dropped at three points:

- `mcp_result_to_renderable()` — `app/src/ai/blocklist/inline_action/requested_command.rs:203`.
  Prefers `structured_content`, else joins only `RawContent::Text`. Embedded resources, images,
  and resource links never reach the UI.
- `convert_mcp_tool_call_result()` — `crates/ai/src/agent/action_result/convert.rs:1115`. Maps
  `Text`/`Image`/`Resource`, logs-and-drops `Audio` and `ResourceLink`.
- `convert_mcp_resource_content()` — `convert.rs:924`. Carries `mime_type` on the wire; no
  consumer reads it.

Repo-wide greps for `ui://`, `mcp-ui`, `mcp_ui`, and `openai/widget` return nothing.

There is no HTML rendering surface anywhere in the client: no `wry`, CEF, WebKit, WebView2, or
servo. `crates/warpui_core/src/scene.rs:30` shows the whole primitive set reaching the GPU —
`rects`, `images`, `glyphs`, `icons`.

The two surfaces where Claude Code runs inside Warp:

- **Agent Mode.** MCP results arrive as `CallMCPToolResult` and render in
  `RequestedCommandView`. Warp's Claude Code harness
  (`app/src/ai/agent_sdk/driver/harness/claude_code.rs`, `serialize_claude_mcp_config` ~:841)
  passes Warp's MCP servers to Claude with `--mcp-config`, so its tool results land here too.
- **Terminal pane.** `app/src/terminal/cli_agent_sessions/` tracks `claude` in a pane via OSC 777
  notifications (`crates/warp_core/src/cli_agent_protocol.rs`, sentinel `warp://cli-agent`)
  emitted by the `warpdotdev/claude-code-warp` plugin. Those notifications carry `tool_name` and
  `tool_input` but never a tool *result*, and the plugin lives in another repo. They do carry
  `transcript_path`, parsed into `CLIAgentEventPayload` at `event/v1.rs:51` and unused until now.

## Proposed changes

### 1. Feature flag

`FeatureFlag::McpUiWidgets` in `crates/warp_features/src/lib.rs`, added to `DOGFOOD_FLAGS`. No
Cargo-feature wiring, matching the neighbouring `McpJsonTreeView` flag, which is runtime-only.

### 2. Shared extraction — `app/src/ai/mcp/ui_widget.rs` (new)

UI-free and dependency-light so it is trivially unit-testable. Lives under `app/src/ai/mcp/`
rather than beside the view because both surfaces consume it.

```rust
pub enum McpUiWidgetPayload { Html(String), Url(String) }
pub struct McpUiWidgetSource { server_name: Option<String>, tool_name: Option<String> }
pub struct McpUiWidget {
    title: String, uri: String, mime_type: String,
    source: McpUiWidgetSource, payload: McpUiWidgetPayload,
    structured_content: Option<serde_json::Value>,
}

pub fn extract_widgets(&CallToolResult, &McpUiWidgetSource) -> Vec<McpUiWidget>;
pub fn extract_widgets_from_json(&Value, &McpUiWidgetSource) -> Vec<McpUiWidget>;
pub fn widget_url_from_uri_list(&str) -> Option<&str>;
pub fn open_target_for(&McpUiWidget) -> anyhow::Result<String>;
```

Detection matches `RawContent::{Resource, ResourceLink}` explicitly and ignores
`Text`/`Image`/`Audio` by name — no `_` wildcard. `is_external_url` is the single gate keeping a
server-supplied URI from becoming a `file:` or `javascript:` open (product invariant 3).

`extract_widgets_from_json` normalizes a bare content array into `{"content": […]}` and
deserializes through `CallToolResult`, so the terminal-pane path reuses 100% of the detection
logic rather than reimplementing it against transcript JSON.

`open_target_for` returns an `http(s)` URL as-is. Inline HTML is written under
`std::env::temp_dir()/warp_mcp_widgets/` via `tempfile::Builder`, `.keep()`-ed so it outlives the
call, and converted with `url::Url::from_file_path` (never hand-formatted, so the path is
percent-encoded correctly on all platforms).

### 3. Shared card — `app/src/ai/blocklist/inline_action/mcp_widget_card.rs` (new)

`render_mcp_widget_card(widget, open_button, app)`. Styling follows
`app/src/terminal/view/plugin_instructions_block.rs`: `Container` + `Border` + `CornerRadius`,
theme colors via `surface_1()` / `outline()` / `active_ui_text_color()`.

The `ViewHandle<ActionButton>` is a parameter, not built here: a handle must be created once on
the owning view, never during render (`AGENTS.md:77`).

### 4. Surface A — `requested_command.rs`

- `McpRenderable` gains `Empty`, returned by `mcp_result_to_renderable` when the joined text is
  empty. Previously that produced `Tree(Value::String(""))`, an empty-string row that would sit
  awkwardly under a widget card.
- `RequestedCommandView::mcp_widget()` — flag-gated, resolves `McpUiWidgetSource` from the
  existing `mcp_server_name()` (:1158) and `mcp_tool_name` fields and returns the first widget.
- The card renders into `tree_column` immediately above the response element, inside the block
  already guarded by `should_render_mcp_content` and `FeatureFlag::McpJsonTreeView`.
- New `RequestedCommandViewAction::OpenMcpWidget`; the handler re-resolves the widget from the
  action result and calls `AppContext::open_url` (`crates/warpui_core/src/core/app.rs:4734`).
  Resolution happens on click, not on render, so no temp file is written per frame.

### 5. Surface B — terminal pane

**`app/src/terminal/cli_agent_sessions/transcript.rs` (new).** `read_entries_since(path, offset)`
tails JSONL incrementally, skipping malformed lines, restarting on shrink, and leaving a partial
trailing line unconsumed. `widgets_from_entries` indexes assistant `tool_use` blocks by id,
keeps only `mcp__<server>__<tool>` names, then pairs each `tool_result` with its call and feeds
`toolUseResult` (Claude's unflattened result) or the block's own `content` into
`extract_widgets_from_json`. Every accessor is `Option`-chained: an unexpected shape yields no
widgets, never a panic.

**State.** `McpWidgetState { widgets, transcript_path, scan_offset, scan_in_flight }` in a
`HashMap<EntityId, _>` on `CLIAgentSessionsModel`, deliberately *not* on `CLIAgentSession` —
same reasoning as the existing `CtrlCCancelState`, which is also synthesized client-side rather
than reported by the protocol. This also avoids touching the ~15 `CLIAgentSession` literals
across the app and its tests.

**Trigger.** `update_from_event` calls `scan_transcript_for_mcp_widgets` on `ToolComplete` and
`Stop` (the latter catches a last tool call that raced its hook). Reading runs on the background
executor via `ctx.spawn`; `scan_in_flight` is load-bearing, since `tool_complete` can fire
several times a second and two scans from the same offset would duplicate every widget between
them. Results emit `CLIAgentSessionsModelEvent::McpUiWidgetsUpdated`.

**Rendering.** `app/src/terminal/view/mcp_widget_block.rs` (new) is a `RichContentType::McpWidgetBlock`
inserted by `TerminalView::sync_mcp_widget_block` with
`RichContentInsertionPosition::Append { insert_below_long_running_block: true }`, modeled on the
`PluginInstructionsBlock` insertion at `app/src/workspace/view.rs:19305`. `handle_cli_agent_sessions_event`
(`terminal/view.rs:13459`) is the only wiring point — the terminal view already subscribes to
`CLIAgentSessionsModel`, so no event bubbling through `input` → `terminal_pane` → `pane_group` →
`workspace` is needed. The block owns one button per widget and appends on later scans.

## Testing and validation

Unit tests follow the repo convention (`${filename}_tests.rs` + a `#[path]` module at the end of
the file, enforced by `./script/check_no_inline_test_modules`).

`app/src/ai/mcp/ui_widget_tests.rs` — invariants 1–9 and 12. Inputs are built by deserializing
wire-shaped JSON through `CallToolResult`, which also pins the serde contract. Covers: inline
HTML; `text/uri-list` with comments and blanks; a uri-list with no usable line; `ui://` with no
mime type; base64 blob decode and non-UTF-8 blob rejection; `_meta` title precedence and both
fallbacks; `structured_content` propagation; external and `ui://` resource links; text-only and
non-`ui://` results; errored results; scheme rejection for `file:` and `javascript:`; both raw
JSON shapes; and `open_target_for` round-tripping HTML through a readable `file://` URL.

`app/src/terminal/cli_agent_sessions/transcript_tests.rs` — invariants 13 and 15–18. Covers:
extraction from `toolUseResult` and from flattened `message.content`; non-MCP tools skipped;
orphan `tool_result` skipped; malformed `mcp__` names skipped; entries with no message content;
incremental reads across an append; malformed and partial trailing lines; restart on shrink; and
a missing transcript returning `Err` rather than panicking.

Invariants 10, 11, 14, and 19 are visual/wiring and are covered by manual testing.

## Follow-ups

- Resolve `_meta` widget templates (`openai/outputTemplate`) through
  `ReconnectingPeer::read_resource` (`app/src/ai/mcp/reconnecting_peer.rs`), cached per action so
  the fetch stays off the render path.
- Stop dropping `RawContent::Image` in tool results. Warp already renders images in AI blocks,
  but insertion needs a `&mut` context, so decode belongs on the `FinishedAction` subscription
  rather than in `render`.
- Preserve `structuredContent`, `_meta`, and resource mime types across the conversation
  round-trip (`app/src/ai/agent/api/convert_conversation.rs:1012` rebuilds results with
  `CallToolResult::success`, and `crates/ai/src/agent/action_result/convert.rs:1149` drops
  `ResourceLink` outbound), so restored conversations keep their widgets.
- Prune staged widget HTML older than a day if this reaches Preview.
