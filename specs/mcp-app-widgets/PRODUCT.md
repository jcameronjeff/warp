# Render MCP app widgets — Product Spec

Issue: not yet filed. This spec lives at `specs/mcp-app-widgets/` following the same
non-numbered convention as `specs/warp-control-cli/` and `specs/cloud-mode-auth-secrets/`;
move it to `specs/GH<issue-number>/` once an issue exists.

## Summary

MCP servers increasingly return **app widgets** alongside a tool's data: a `ui://` resource
carrying `text/html` or `text/uri-list`, as used by MCP-UI and the MCP Apps work. Warp
recognizes none of it today — widget payloads are silently discarded, so a user working with a
widget-bearing MCP server sees a JSON tree (Agent Mode) or nothing at all (a `claude` session in
a terminal pane) where the widget should be.

Warp has no HTML engine: the scene graph is rectangles, images, glyphs, and icons. So a widget
is surfaced as a **native card** identifying it, plus an explicit action that opens the real
widget in the user's default browser. Nothing opens automatically.

Everything below is behind `FeatureFlag::McpUiWidgets` (dogfood).

## Goals / Non-goals

In scope:

- Agent Mode MCP tool results, which is also the path Warp's Claude Code harness uses (it hands
  Warp's MCP servers to Claude via `--mcp-config`).
- `claude` running in a Warp terminal pane, where widgets are recovered from the agent's own
  session transcript.

Out of scope:

- Rendering widget HTML inside Warp. That needs an embedded browser engine.
- Interactive MCP-UI transports (`postMessage`, `remote-dom`). A widget opened in the browser
  has no channel back to Warp.
- `_meta`-referenced widget templates (`openai/outputTemplate`) whose HTML lives in a separate
  resource. Resolving those needs an async `resources/read` per result.
- Conversations restored from the server. The stored representation drops `structuredContent`
  and `_meta` and rewrites resource mime types, so widgets are not recoverable from it.
- The TUI front-end (`crates/warp_tui`) gets no widget UI from this change.

## Behavior

1. When a successful MCP tool result carries an embedded text resource whose `mimeType` is
   `text/html` — or whose URI uses the `ui://` scheme — Warp treats it as an app widget.

2. When that resource's `mimeType` is `text/uri-list`, the widget's target is the first line of
   the body that is neither blank nor a `#` comment. A body with no such line yields no widget.

3. A widget target is only accepted when it is an `http://` or `https://` URL. `file:`,
   `javascript:`, and every other scheme are rejected, so a server-supplied URI can never cause
   Warp to open a local file or execute script through the URL opener.

4. A `resource_link` content block pointing at an `http(s)` URL with `mimeType: text/html` is
   also a widget. A `resource_link` pointing at `ui://` is not: it carries no content and
   resolving it would require an MCP resource read.

5. Base64 (`blob`) resources are decoded as UTF-8 before the rules above apply. A blob that is
   not UTF-8 text yields no widget and is logged, not surfaced as an error.

6. A result flagged `isError` yields no widgets: its content is a failure message.

7. The widget card shows: a title, and a subtitle reading `<server> · <tool> · <uri>` with any
   unknown part omitted.

8. The title is taken from the resource's `_meta` (`title`, `openai/widgetTitle`, or
   `mcpui.dev/ui-title`), else the result's `_meta`, else the last path segment of the widget
   URI, else `"<tool> widget"`.

9. The card carries one **Open widget** action. Activating it opens an `http(s)` widget's URL
   directly, and writes an inline-HTML widget to a file under the system temp directory which is
   then opened as a `file://` URL. Nothing opens without that explicit activation.

10. **Agent Mode:** the card renders above the existing MCP response JSON tree, inside the same
    expanded tool-call detail. The request tree, the response tree, and every other part of the
    tool-call view are unchanged.

11. **Agent Mode:** when a result carries only widget resources and no text or structured
    content, no response tree is rendered. Previously this drew an empty-string row.

12. **Agent Mode:** a result carrying more than one widget renders the first; the rest are
    logged. (A result carrying several is not a shape observed in practice.)

13. **Terminal pane:** when `claude` in a pane completes an MCP tool call, Warp reads the new
    entries of the agent's transcript and recovers any widgets from them. Recovered widgets
    appear as a card block below the agent's block, with the same layout and the same
    **Open widget** action. Later widgets append to that same block.

14. **Terminal pane:** the card block has a close button. Closing it removes the block; a
    subsequent widget creates a fresh one.

15. **Terminal pane:** transcript reading is incremental — each scan starts where the previous
    one stopped. A transcript that shrank (rotated or truncated) restarts from the beginning. A
    partially written trailing line is left for the next scan rather than parsed.

16. **Terminal pane:** a scan already in flight suppresses another, so rapid tool completions
    cannot double-count widgets.

17. Recovery is best-effort in every failure mode: a missing, unreadable, or unexpectedly shaped
    transcript, a malformed JSONL line, or a tool result with no matching tool call all yield no
    widgets and leave the pane exactly as it is today. None of them surfaces an error to the
    user.

18. Only tools named `mcp__<server>__<tool>` are considered in a transcript; the agent's own
    built-in tools are skipped.

19. With `FeatureFlag::McpUiWidgets` disabled, both surfaces behave exactly as they do on
    `master`: no card, no transcript reading, and the empty-result response tree returns to its
    previous rendering.

## Security notes

An opened widget is server-authored HTML running in the user's browser, at a `file://` origin
for the inline case. That is the accepted trade for having no sandboxed webview. It is
mitigated by invariants 3 and 9: only explicit user activation opens anything, and the card
always names the originating server, tool, and URI so the user knows whose code they are about
to run.
