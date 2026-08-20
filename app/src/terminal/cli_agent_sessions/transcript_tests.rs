use std::collections::HashMap;
use std::io::Write;

use serde_json::json;

use super::{McpUiWidget, McpUiWidgetSource, read_entries_since, widgets_from_entries};
use crate::ai::mcp::ui_widget::McpUiWidgetPayload;

fn extract(entries: &[serde_json::Value]) -> Vec<McpUiWidget> {
    widgets_from_entries(entries, &mut HashMap::new())
}

fn tool_use(id: &str, name: &str) -> serde_json::Value {
    json!({
        "type": "assistant",
        "message": { "role": "assistant", "content": [
            { "type": "tool_use", "id": id, "name": name, "input": {} },
        ]},
    })
}

fn widget_resource() -> serde_json::Value {
    json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://linear/issues.html",
                "mimeType": "text/html",
                "text": "<ul></ul>",
            },
        }],
    })
}

fn tool_result(id: &str, raw: serde_json::Value, unflattened: bool) -> serde_json::Value {
    let mut entry = json!({
        "type": "user",
        "message": { "role": "user", "content": [
            { "type": "tool_result", "tool_use_id": id, "content": [] },
        ]},
    });
    if unflattened {
        entry["toolUseResult"] = raw;
    } else {
        entry["message"]["content"][0]["content"] = raw["content"].clone();
    }
    entry
}

#[test]
fn extracts_widget_from_unflattened_result() {
    let entries = vec![
        tool_use("toolu_1", "mcp__linear__list_issues"),
        tool_result("toolu_1", widget_resource(), true),
    ];

    let widgets = extract(&entries);

    assert_eq!(widgets.len(), 1);
    assert_eq!(widgets[0].source.server_name.as_deref(), Some("linear"));
    assert_eq!(widgets[0].source.tool_name.as_deref(), Some("list_issues"));
    assert_eq!(
        widgets[0].payload,
        McpUiWidgetPayload::Html("<ul></ul>".to_owned())
    );
}

#[test]
fn extracts_widget_from_flattened_message_content() {
    let entries = vec![
        tool_use("toolu_1", "mcp__linear__list_issues"),
        tool_result("toolu_1", widget_resource(), false),
    ];

    assert_eq!(extract(&entries).len(), 1);
}

#[test]
fn ignores_non_mcp_tools() {
    let entries = vec![
        tool_use("toolu_1", "Bash"),
        tool_result("toolu_1", widget_resource(), true),
    ];

    assert!(extract(&entries).is_empty());
}

#[test]
fn ignores_results_with_no_matching_tool_use() {
    let entries = vec![tool_result("toolu_orphan", widget_resource(), true)];

    assert!(extract(&entries).is_empty());
}

#[test]
fn ignores_malformed_tool_names() {
    let entries = vec![
        tool_use("toolu_1", "mcp__"),
        tool_use("toolu_2", "mcp__server_only"),
        tool_result("toolu_1", widget_resource(), true),
        tool_result("toolu_2", widget_resource(), true),
    ];

    assert!(extract(&entries).is_empty());
}

#[test]
fn tolerates_entries_without_message_content() {
    let entries = vec![
        json!({ "type": "summary", "summary": "did a thing" }),
        json!(7),
    ];

    assert!(extract(&entries).is_empty());
}

#[test]
fn reads_only_entries_appended_since_the_last_offset() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, "{}", json!({ "n": 1 })).unwrap();
    writeln!(file, "{}", json!({ "n": 2 })).unwrap();
    file.flush().unwrap();

    let (offset, entries) = read_entries_since(file.path(), 0).unwrap();
    assert_eq!(entries.len(), 2);

    writeln!(file, "{}", json!({ "n": 3 })).unwrap();
    file.flush().unwrap();

    let (_, entries) = read_entries_since(file.path(), offset).unwrap();
    assert_eq!(entries, vec![json!({ "n": 3 })]);
}

#[test]
fn skips_malformed_lines_and_partial_trailing_lines() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, "{}", json!({ "n": 1 })).unwrap();
    writeln!(file, "not json at all").unwrap();
    write!(file, "{{\"n\": 3").unwrap();
    file.flush().unwrap();

    let (offset, entries) = read_entries_since(file.path(), 0).unwrap();

    assert_eq!(entries, vec![json!({ "n": 1 })]);
    // The partial trailing line is left unconsumed so the next scan can re-read it whole.
    assert!(offset < file.path().metadata().unwrap().len());
}

#[test]
fn restarts_from_the_beginning_when_the_file_shrinks() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, "{}", json!({ "n": 1 })).unwrap();
    file.flush().unwrap();

    let (_, entries) = read_entries_since(file.path(), 9_000).unwrap();

    assert_eq!(entries, vec![json!({ "n": 1 })]);
}

#[test]
fn missing_transcript_is_an_error_not_a_panic() {
    assert!(read_entries_since(std::path::Path::new("/nonexistent/x.jsonl"), 0).is_err());
}

#[test]
fn remembers_tool_calls_across_scans() {
    // Parallel calls interleave, so a result can land in a later batch than its call.
    let mut known: HashMap<String, McpUiWidgetSource> = HashMap::new();

    let first_batch = vec![tool_use("toolu_1", "mcp__linear__list_issues")];
    assert!(widgets_from_entries(&first_batch, &mut known).is_empty());

    let second_batch = vec![tool_result("toolu_1", widget_resource(), true)];
    let widgets = widgets_from_entries(&second_batch, &mut known);

    assert_eq!(widgets.len(), 1);
    assert_eq!(widgets[0].source.server_name.as_deref(), Some("linear"));
}
