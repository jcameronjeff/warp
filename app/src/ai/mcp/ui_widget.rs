//! Extraction of MCP app widgets (MCP-UI / MCP Apps) from tool results.
//!
//! MCP servers can return a UI resource alongside a tool's data: an embedded resource whose
//! `mimeType` is `text/html` or `text/uri-list`, or one addressed by a `ui://` URI. Warp has no
//! HTML engine, so a widget is surfaced as a native card plus an action to open the real widget
//! externally; this module is the shared, UI-free half that decides what a result contains and
//! turns a widget into something the platform's URL opener accepts.

#[cfg(not(target_family = "wasm"))]
use std::io::Write;

#[cfg(not(target_family = "wasm"))]
use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rmcp::model::{CallToolResult, Meta, RawContent, RawResource, ResourceContents};
use serde_json::Value;

/// URI scheme MCP-UI uses to address widget resources.
const UI_URI_SCHEME: &str = "ui://";
const MIME_HTML: &str = "text/html";
const MIME_URI_LIST: &str = "text/uri-list";

/// Directory under the system temp dir where inline widget HTML is staged for the browser.
#[cfg(not(target_family = "wasm"))]
const WIDGET_STAGING_DIR: &str = "warp_mcp_widgets";

/// `_meta` keys carrying a human-readable widget title. These are ecosystem conventions
/// rather than stable spec, so they are listed here for cheap updating.
const TITLE_META_KEYS: &[&str] = &["title", "openai/widgetTitle", "mcpui.dev/ui-title"];

/// How a widget's presentation is delivered by the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpUiWidgetPayload {
    /// Inline HTML document source.
    Html(String),
    /// An externally hosted widget.
    Url(String),
}

/// Which tool call produced a widget. Supplied by the caller; a `CallToolResult` does not
/// carry its own provenance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpUiWidgetSource {
    pub server_name: Option<String>,
    pub tool_name: Option<String>,
}

/// A single MCP app widget recovered from a tool result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpUiWidget {
    pub title: String,
    pub uri: String,
    pub mime_type: String,
    pub source: McpUiWidgetSource,
    pub payload: McpUiWidgetPayload,
    /// The widget's data model — the tool result's `structuredContent`.
    pub structured_content: Option<Value>,
}

impl McpUiWidget {
    /// `"<server> · <tool> · <uri>"`, skipping parts that are unknown.
    pub fn subtitle(&self) -> String {
        let mut parts = Vec::with_capacity(3);
        if let Some(server) = &self.source.server_name {
            parts.push(server.as_str());
        }
        if let Some(tool) = &self.source.tool_name {
            parts.push(tool.as_str());
        }
        parts.push(&self.uri);
        parts.join(" · ")
    }
}

/// Extracts every MCP app widget carried by a successful tool result.
///
/// Errored results yield nothing: their content is a failure message, not a widget.
pub fn extract_widgets(result: &CallToolResult, source: &McpUiWidgetSource) -> Vec<McpUiWidget> {
    if result.is_error.unwrap_or(false) || result.content.is_empty() {
        return Vec::new();
    }

    let result_title = title_from_meta(result.meta.as_ref());

    result
        .content
        .iter()
        .filter_map(|content| match &content.raw {
            RawContent::Resource(embedded) => widget_from_embedded_resource(
                &embedded.resource,
                title_from_meta(embedded.meta.as_ref()),
            ),
            RawContent::ResourceLink(link) => widget_from_resource_link(link),
            RawContent::Text(_) | RawContent::Image(_) | RawContent::Audio(_) => None,
        })
        .map(|partial| {
            let title = partial
                .title
                .or_else(|| result_title.clone())
                .unwrap_or_else(|| default_title(&partial.uri, source.tool_name.as_deref()));
            McpUiWidget {
                title,
                uri: partial.uri,
                mime_type: partial.mime_type,
                source: source.clone(),
                payload: partial.payload,
                structured_content: result.structured_content.clone(),
            }
        })
        .collect()
}

/// Parses a widget out of a raw JSON tool result, as stored in a CLI agent's transcript.
/// Accepts either a full `CallToolResult` object or a bare content array.
pub fn extract_widgets_from_json(raw: &Value, source: &McpUiWidgetSource) -> Vec<McpUiWidget> {
    let normalized = if raw.is_array() {
        serde_json::json!({ "content": raw })
    } else {
        raw.clone()
    };

    match serde_json::from_value::<CallToolResult>(normalized) {
        Ok(result) => extract_widgets(&result, source),
        Err(_) => Vec::new(),
    }
}

/// Resolves a widget into a URL that [`warpui::AppContext::open_url`] can hand to the
/// platform. Inline HTML is staged into a file first, because there is nothing to open
/// otherwise.
#[cfg(not(target_family = "wasm"))]
pub fn open_target_for(widget: &McpUiWidget) -> Result<String> {
    match &widget.payload {
        McpUiWidgetPayload::Url(url) => Ok(url.clone()),
        McpUiWidgetPayload::Html(html) => {
            let path = stage_widget_html(html)?;
            url::Url::from_file_path(&path)
                .map(|url| url.to_string())
                .map_err(|()| anyhow!("Staged widget path is not a valid file URL: {path:?}"))
        }
    }
}

/// Writes widget HTML to a uniquely named file the browser can load. The file deliberately
/// outlives this call, so it is staged in a dedicated directory rather than left loose in
/// the system temp dir.
#[cfg(not(target_family = "wasm"))]
fn stage_widget_html(html: &str) -> Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join(WIDGET_STAGING_DIR);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("Failed to create widget staging directory {dir:?}"))?;

    let mut file = tempfile::Builder::new()
        .prefix("widget-")
        .suffix(".html")
        .tempfile_in(&dir)
        .context("Failed to create widget file")?;
    file.write_all(html.as_bytes())
        .context("Failed to write widget HTML")?;

    let (_, path) = file.keep().context("Failed to persist widget file")?;
    Ok(path)
}

/// A widget before its title and provenance have been resolved.
struct PartialWidget {
    title: Option<String>,
    uri: String,
    mime_type: String,
    payload: McpUiWidgetPayload,
}

fn widget_from_embedded_resource(
    resource: &ResourceContents,
    meta_title: Option<String>,
) -> Option<PartialWidget> {
    let (uri, mime_type, body, resource_meta) = match resource {
        ResourceContents::TextResourceContents {
            uri,
            mime_type,
            text,
            meta,
        } => (uri, mime_type, text.clone(), meta),
        ResourceContents::BlobResourceContents {
            uri,
            mime_type,
            blob,
            meta,
        } => {
            let decoded = STANDARD
                .decode(blob)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok());
            match decoded {
                Some(text) => (uri, mime_type, text, meta),
                None => {
                    log::warn!("Skipping MCP widget resource {uri}: blob is not UTF-8 text");
                    return None;
                }
            }
        }
    };

    let mime_type = mime_type.as_deref().unwrap_or_default();
    if mime_type != MIME_HTML && mime_type != MIME_URI_LIST && !is_ui_uri(uri) {
        return None;
    }

    let payload = if mime_type == MIME_URI_LIST {
        McpUiWidgetPayload::Url(widget_url_from_uri_list(&body)?.to_owned())
    } else {
        McpUiWidgetPayload::Html(body)
    };

    Some(PartialWidget {
        title: meta_title.or_else(|| title_from_meta(resource_meta.as_ref())),
        uri: uri.clone(),
        mime_type: if mime_type.is_empty() {
            MIME_HTML.to_owned()
        } else {
            mime_type.to_owned()
        },
        payload,
    })
}

/// A resource link points at content Warp has not fetched. Only an externally resolvable
/// link can be opened, so `ui://` links — which would need an MCP `resources/read` — are
/// skipped.
fn widget_from_resource_link(link: &RawResource) -> Option<PartialWidget> {
    let mime_type = link.mime_type.as_deref().unwrap_or_default();
    if mime_type != MIME_HTML || !is_external_url(&link.uri) {
        return None;
    }

    Some(PartialWidget {
        title: link
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .or_else(|| Some(link.name.clone()).filter(|name| !name.trim().is_empty())),
        uri: link.uri.clone(),
        mime_type: mime_type.to_owned(),
        payload: McpUiWidgetPayload::Url(link.uri.clone()),
    })
}

/// Parses a `text/uri-list` body (RFC 2483): the first line that is neither blank nor a
/// `#` comment is the URI.
pub fn widget_url_from_uri_list(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| is_external_url(line))
}

fn is_ui_uri(uri: &str) -> bool {
    uri.starts_with(UI_URI_SCHEME)
}

/// Whether a URI is something the platform's browser can open on its own. Deliberately
/// restrictive: a server-supplied URI must never turn into a `file://` or `javascript:` open.
fn is_external_url(uri: &str) -> bool {
    uri.starts_with("https://") || uri.starts_with("http://")
}

fn title_from_meta(meta: Option<&Meta>) -> Option<String> {
    let meta = meta?;
    TITLE_META_KEYS.iter().find_map(|key| {
        meta.0
            .get(*key)?
            .as_str()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_owned)
    })
}

/// Falls back to the widget URI's last path segment, then to the tool that produced it.
fn default_title(uri: &str, tool_name: Option<&str>) -> String {
    uri.trim_end_matches('/')
        .rsplit('/')
        .next()
        .map(str::trim)
        .filter(|segment| !segment.is_empty() && !segment.contains(':'))
        .map(str::to_owned)
        .unwrap_or_else(|| match tool_name {
            Some(tool) => format!("{tool} widget"),
            None => "MCP widget".to_owned(),
        })
}

#[cfg(test)]
#[path = "ui_widget_tests.rs"]
mod tests;
