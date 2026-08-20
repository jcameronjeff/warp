//! Recovery of MCP app widgets from a CLI agent's own session transcript.
//!
//! The OSC 777 plugin protocol reports that a tool completed but never what it returned, so a
//! widget produced by `claude` running in a pane is only visible in the agent's transcript
//! JSONL. Reading is incremental and strictly best-effort: the transcript format is an
//! implementation detail of the agent, so an unexpected shape yields no widgets rather than an
//! error.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::ai::mcp::ui_widget::{McpUiWidget, McpUiWidgetSource, extract_widgets_from_json};

/// Prefix Claude Code gives tools served by an MCP server: `mcp__<server>__<tool>`.
const MCP_TOOL_PREFIX: &str = "mcp__";

/// Reads JSONL entries appended since `offset`.
///
/// Returns the new offset alongside the parsed entries. A file shorter than `offset` has been
/// rotated or truncated, so reading restarts from the beginning. Malformed lines are skipped.
pub(super) fn read_entries_since(path: &Path, offset: u64) -> Result<(u64, Vec<Value>)> {
    let mut file = File::open(path).with_context(|| format!("Failed to open {path:?}"))?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let start = if len < offset { 0 } else { offset };
    file.seek(SeekFrom::Start(start))
        .with_context(|| format!("Failed to seek {path:?} to {start}"))?;

    let mut reader = BufReader::new(file);
    let mut entries = Vec::new();
    let mut consumed = start;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader
            .read_line(&mut line)
            .with_context(|| format!("Failed to read {path:?}"))?;
        if read == 0 {
            break;
        }
        // A final line without a trailing newline may still be being written; leave it for the
        // next scan rather than parsing a truncated object.
        if !line.ends_with('\n') {
            break;
        }
        consumed += read as u64;
        if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
            entries.push(value);
        }
    }

    Ok((consumed, entries))
}

/// Upper bound on remembered tool calls. A call whose result never arrives would otherwise
/// pin an entry forever; dropping the whole map only costs attribution for calls still in
/// flight, which the next assistant entry re-establishes.
const MAX_REMEMBERED_TOOL_CALLS: usize = 512;

/// Extracts MCP app widgets from transcript entries.
///
/// A tool call and its result live in separate entries and can be separated by an arbitrary
/// number of others — parallel calls interleave — so `known_sources` carries the id-to-tool
/// mapping across scans rather than rebuilding it from each batch alone.
pub(super) fn widgets_from_entries(
    entries: &[Value],
    known_sources: &mut HashMap<String, McpUiWidgetSource>,
) -> Vec<McpUiWidget> {
    if known_sources.len() > MAX_REMEMBERED_TOOL_CALLS {
        known_sources.clear();
    }

    for entry in entries {
        for block in message_content(entry) {
            let (Some("tool_use"), Some(id), Some(name)) = (
                block.get("type").and_then(Value::as_str),
                block.get("id").and_then(Value::as_str),
                block.get("name").and_then(Value::as_str),
            ) else {
                continue;
            };
            if let Some(source) = mcp_source_from_tool_name(name) {
                known_sources.insert(id.to_owned(), source);
            }
        }
    }

    if known_sources.is_empty() {
        return Vec::new();
    }

    entries
        .iter()
        .flat_map(|entry| {
            message_content(entry)
                .into_iter()
                .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
                .filter_map(|block| {
                    let id = block.get("tool_use_id").and_then(Value::as_str)?;
                    let source = known_sources.get(id)?;
                    // Claude stores the unflattened MCP result alongside the message when it
                    // has one; the message's own `content` is the flattened fallback.
                    let raw = entry
                        .get("toolUseResult")
                        .or_else(|| block.get("content"))?;
                    Some(extract_widgets_from_json(raw, source))
                })
                .flatten()
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Splits `mcp__<server>__<tool>` into its parts. Returns `None` for the agent's own tools.
fn mcp_source_from_tool_name(name: &str) -> Option<McpUiWidgetSource> {
    let (server, tool) = name.strip_prefix(MCP_TOOL_PREFIX)?.split_once("__")?;
    if server.is_empty() || tool.is_empty() {
        return None;
    }
    Some(McpUiWidgetSource {
        server_name: Some(server.to_owned()),
        tool_name: Some(tool.to_owned()),
    })
}

fn message_content(entry: &Value) -> Vec<&Value> {
    entry
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)
        .map(|blocks| blocks.iter().collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "transcript_tests.rs"]
mod tests;
