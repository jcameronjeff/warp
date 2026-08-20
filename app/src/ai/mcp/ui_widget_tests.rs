use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rmcp::model::CallToolResult;
use serde_json::json;

#[cfg(not(target_family = "wasm"))]
use super::open_target_for;
use super::{
    McpUiWidgetPayload, McpUiWidgetSource, extract_widgets, extract_widgets_from_json,
    widget_url_from_uri_list,
};

fn result_from(value: serde_json::Value) -> CallToolResult {
    serde_json::from_value(value).expect("valid CallToolResult")
}

fn source() -> McpUiWidgetSource {
    McpUiWidgetSource {
        server_name: Some("weather".to_owned()),
        tool_name: Some("forecast".to_owned()),
    }
}

#[test]
fn extracts_inline_html_widget() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://weather/today.html",
                "mimeType": "text/html",
                "text": "<h1>72F</h1>",
            },
        }],
    }));

    let widgets = extract_widgets(&result, &source());

    assert_eq!(widgets.len(), 1);
    assert_eq!(widgets[0].uri, "ui://weather/today.html");
    assert_eq!(widgets[0].mime_type, "text/html");
    assert_eq!(widgets[0].source, source());
    assert_eq!(
        widgets[0].payload,
        McpUiWidgetPayload::Html("<h1>72F</h1>".to_owned())
    );
    assert_eq!(
        widgets[0].subtitle(),
        "weather · forecast · ui://weather/today.html"
    );
}

#[test]
fn extracts_uri_list_widget() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://dashboard",
                "mimeType": "text/uri-list",
                "text": "# comment\n\nhttps://example.com/widget\n",
            },
        }],
    }));

    let widgets = extract_widgets(&result, &source());

    assert_eq!(widgets.len(), 1);
    assert_eq!(
        widgets[0].payload,
        McpUiWidgetPayload::Url("https://example.com/widget".to_owned())
    );
}

#[test]
fn decodes_blob_resources() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://app/main",
                "mimeType": "text/html",
                "blob": STANDARD.encode("<div>hi</div>"),
            },
        }],
    }));

    let widgets = extract_widgets(&result, &source());

    assert_eq!(widgets.len(), 1);
    assert_eq!(
        widgets[0].payload,
        McpUiWidgetPayload::Html("<div>hi</div>".to_owned())
    );
}

#[test]
fn skips_blob_resources_that_are_not_utf8_text() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://app/main",
                "mimeType": "text/html",
                "blob": STANDARD.encode([0xff, 0xfe, 0x00]),
            },
        }],
    }));

    assert!(extract_widgets(&result, &source()).is_empty());
}

#[test]
fn treats_ui_scheme_without_mime_type_as_html() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": { "uri": "ui://app/main", "text": "<div/>" },
        }],
    }));

    let widgets = extract_widgets(&result, &source());

    assert_eq!(widgets.len(), 1);
    assert_eq!(widgets[0].mime_type, "text/html");
}

#[test]
fn prefers_meta_title_then_falls_back_to_uri_segment() {
    let titled = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://app/main",
                "mimeType": "text/html",
                "text": "<div/>",
                "_meta": { "openai/widgetTitle": "Sales dashboard" },
            },
        }],
    }));
    assert_eq!(
        extract_widgets(&titled, &source())[0].title,
        "Sales dashboard"
    );

    let untitled = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": { "uri": "ui://app/main", "mimeType": "text/html", "text": "<div/>" },
        }],
    }));
    assert_eq!(extract_widgets(&untitled, &source())[0].title, "main");
}

#[test]
fn falls_back_to_tool_name_when_uri_has_no_segment() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": { "uri": "ui://", "mimeType": "text/html", "text": "<div/>" },
        }],
    }));

    assert_eq!(
        extract_widgets(&result, &source())[0].title,
        "forecast widget"
    );
}

#[test]
fn carries_structured_content_onto_every_widget() {
    let result = result_from(json!({
        "structuredContent": { "temp": 72 },
        "content": [{
            "type": "resource",
            "resource": { "uri": "ui://w", "mimeType": "text/html", "text": "<div/>" },
        }],
    }));

    assert_eq!(
        extract_widgets(&result, &source())[0].structured_content,
        Some(json!({ "temp": 72 }))
    );
}

#[test]
fn extracts_externally_hosted_resource_link() {
    let result = result_from(json!({
        "content": [{
            "type": "resource_link",
            "uri": "https://example.com/app",
            "name": "app",
            "title": "Example app",
            "mimeType": "text/html",
        }],
    }));

    let widgets = extract_widgets(&result, &source());

    assert_eq!(widgets.len(), 1);
    assert_eq!(widgets[0].title, "Example app");
    assert_eq!(
        widgets[0].payload,
        McpUiWidgetPayload::Url("https://example.com/app".to_owned())
    );
}

#[test]
fn skips_resource_link_that_needs_an_mcp_read() {
    // A `ui://` link carries no content, so it cannot be opened without a resources/read.
    let result = result_from(json!({
        "content": [{
            "type": "resource_link",
            "uri": "ui://app/main",
            "name": "app",
            "mimeType": "text/html",
        }],
    }));

    assert!(extract_widgets(&result, &source()).is_empty());
}

#[test]
fn ignores_results_without_ui_resources() {
    let text_only = result_from(json!({
        "content": [{ "type": "text", "text": "{\"temp\": 72}" }],
    }));
    assert!(extract_widgets(&text_only, &source()).is_empty());

    let non_ui_resource = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "file:///tmp/notes.txt",
                "mimeType": "text/plain",
                "text": "hello",
            },
        }],
    }));
    assert!(extract_widgets(&non_ui_resource, &source()).is_empty());
}

#[test]
fn ignores_errored_results() {
    let result = result_from(json!({
        "isError": true,
        "content": [{
            "type": "resource",
            "resource": { "uri": "ui://app", "mimeType": "text/html", "text": "<div/>" },
        }],
    }));

    assert!(extract_widgets(&result, &source()).is_empty());
}

#[test]
fn skips_uri_list_without_a_usable_url() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://dashboard",
                "mimeType": "text/uri-list",
                "text": "# only a comment\n",
            },
        }],
    }));

    assert!(extract_widgets(&result, &source()).is_empty());
}

#[test]
fn uri_list_parsing_rejects_non_http_schemes() {
    assert_eq!(
        widget_url_from_uri_list("https://example.com/a\nhttps://example.com/b"),
        Some("https://example.com/a")
    );
    assert_eq!(widget_url_from_uri_list(""), None);
    assert_eq!(widget_url_from_uri_list("file:///etc/passwd"), None);
    assert_eq!(widget_url_from_uri_list("javascript:alert(1)"), None);
}

#[test]
fn parses_widgets_from_raw_json_in_either_shape() {
    let content = json!([{
        "type": "resource",
        "resource": { "uri": "ui://w", "mimeType": "text/html", "text": "<div/>" },
    }]);

    let from_array = extract_widgets_from_json(&content, &source());
    let from_object = extract_widgets_from_json(&json!({ "content": content }), &source());

    assert_eq!(from_array.len(), 1);
    assert_eq!(from_array, from_object);
    assert!(extract_widgets_from_json(&json!("not a result"), &source()).is_empty());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn open_target_stages_html_to_a_readable_file_url() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": { "uri": "ui://w", "mimeType": "text/html", "text": "<h1>hi</h1>" },
        }],
    }));
    let widget = extract_widgets(&result, &source()).remove(0);

    let target = open_target_for(&widget).expect("html stages to a file url");
    let path = url::Url::parse(&target)
        .expect("valid url")
        .to_file_path()
        .expect("file url");

    assert_eq!(path.extension().and_then(|e| e.to_str()), Some("html"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "<h1>hi</h1>");
    let _ = std::fs::remove_file(&path);
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn open_target_passes_through_external_urls() {
    let result = result_from(json!({
        "content": [{
            "type": "resource",
            "resource": {
                "uri": "ui://w",
                "mimeType": "text/uri-list",
                "text": "https://example.com/widget",
            },
        }],
    }));
    let widget = extract_widgets(&result, &source()).remove(0);

    assert_eq!(
        open_target_for(&widget).unwrap(),
        "https://example.com/widget"
    );
}
