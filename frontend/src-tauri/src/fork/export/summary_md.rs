//! FORK: turn whatever is stored in `summary_processes.result` into Markdown.
//!
//! Upstream stores one of three shapes:
//! 1. generated: `{ "markdown": "...", "english_cache": {...}, ... }`
//! 2. edited:    `{ "summary_json": [BlockNote blocks], "markdown"?: "..." }`
//! 3. legacy:    `{ "MeetingName": "...", "_section_order": [...], "<key>": { "title", "blocks": [{ "content" }] } }`

use serde_json::Value;

/// Markdown body of the summary (no leading `# Title`), or `None` if the
/// stored result has no usable content.
pub fn extract(result: &Value) -> Option<String> {
    let markdown = result
        .get("markdown")
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|m| !m.trim().is_empty())
        .or_else(|| {
            result
                .get("summary_json")
                .and_then(Value::as_array)
                .map(|blocks| blocknote_to_markdown(blocks))
        })
        .or_else(|| legacy_to_markdown(result))?;
    let body = strip_leading_title(&markdown);
    if body.trim().is_empty() {
        None
    } else {
        Some(body.trim().to_string())
    }
}

/// Template id recorded when the summary was generated, if still present
/// (it is lost once the user edits the summary).
pub fn template_id(result: &Value) -> Option<String> {
    result
        .pointer("/english_cache/source/template_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Drops a first-line `# Heading`: the export adds its own title heading.
fn strip_leading_title(markdown: &str) -> String {
    let trimmed = markdown.trim_start();
    match trimmed.split_once('\n') {
        Some((first, rest)) if first.starts_with("# ") => rest.trim_start().to_string(),
        None if trimmed.starts_with("# ") => String::new(),
        _ => trimmed.to_string(),
    }
}

fn legacy_to_markdown(result: &Value) -> Option<String> {
    let object = result.as_object()?;
    let keys: Vec<String> = match object.get("_section_order").and_then(Value::as_array) {
        Some(order) => order
            .iter()
            .filter_map(|k| k.as_str().map(str::to_string))
            .collect(),
        None => object.keys().cloned().collect(),
    };
    let mut out = String::new();
    for key in keys {
        let Some(section) = object.get(&key).and_then(Value::as_object) else {
            continue;
        };
        let Some(blocks) = section.get("blocks").and_then(Value::as_array) else {
            continue;
        };
        let title = section.get("title").and_then(Value::as_str).unwrap_or(&key);
        let items: Vec<&str> = blocks
            .iter()
            .filter_map(|b| b.get("content").and_then(Value::as_str))
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .collect();
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("## {}\n\n", title.trim()));
        for item in items {
            out.push_str(&format!("- {}\n", item.replace('\n', " ")));
        }
        out.push('\n');
    }
    if out.trim().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Minimal BlockNote-to-Markdown conversion covering the blocks the summary
/// editor produces: headings, paragraphs, bullet/numbered/check lists (nested),
/// quotes, code blocks and simple tables. Unknown blocks fall back to their text.
pub fn blocknote_to_markdown(blocks: &[Value]) -> String {
    let mut out = String::new();
    render_blocks(blocks, 0, &mut out);
    out.trim_end().to_string() + "\n"
}

fn render_blocks(blocks: &[Value], depth: usize, out: &mut String) {
    let indent = "    ".repeat(depth);
    let mut number = 0usize;
    let mut previous_list: Option<&str> = None;
    for block in blocks {
        let kind = block
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("paragraph");
        let text = inline_text(block.get("content"));
        let is_list = matches!(
            kind,
            "bulletListItem" | "numberedListItem" | "checkListItem"
        );
        if kind == "numberedListItem" {
            number += 1;
        } else {
            number = 0;
        }
        // Blank line between blocks, except between items of the same list.
        let same_list = is_list && previous_list == Some(kind);
        if !out.is_empty() && !same_list && !out.ends_with("\n\n") {
            out.push('\n');
        }
        match kind {
            "heading" => {
                let level = block
                    .pointer("/props/level")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 6) as usize;
                out.push_str(&format!("{}{} {}\n", indent, "#".repeat(level), text));
            }
            "bulletListItem" => out.push_str(&format!("{}- {}\n", indent, text)),
            "numberedListItem" => out.push_str(&format!("{}{}. {}\n", indent, number, text)),
            "checkListItem" => {
                let checked = block
                    .pointer("/props/checked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mark = if checked { "x" } else { " " };
                out.push_str(&format!("{}- [{}] {}\n", indent, mark, text));
            }
            "quote" => out.push_str(&format!("{}> {}\n", indent, text)),
            "codeBlock" => out.push_str(&format!("{0}```\n{0}{1}\n{0}```\n", indent, text)),
            "table" => render_table(block, &indent, out),
            _ => {
                if !text.is_empty() {
                    out.push_str(&format!("{}{}\n", indent, text));
                }
            }
        }
        if let Some(children) = block.get("children").and_then(Value::as_array) {
            if !children.is_empty() {
                let child_depth = if is_list { depth + 1 } else { depth };
                let mut nested = String::new();
                render_blocks(children, child_depth, &mut nested);
                out.push_str(&nested);
            }
        }
        previous_list = is_list.then_some(kind);
    }
}

fn render_table(block: &Value, indent: &str, out: &mut String) {
    let Some(rows) = block.pointer("/content/rows").and_then(Value::as_array) else {
        return;
    };
    for (i, row) in rows.iter().enumerate() {
        let cells: Vec<String> = row
            .get("cells")
            .and_then(Value::as_array)
            .map(|cells| {
                cells
                    .iter()
                    .map(|cell| {
                        // A cell is either an inline array or { content: [...] }.
                        let content = cell.get("content").unwrap_or(cell);
                        inline_text(Some(content)).replace('|', "\\|")
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push_str(&format!("{}| {} |\n", indent, cells.join(" | ")));
        if i == 0 {
            let rule = vec!["---"; cells.len().max(1)].join(" | ");
            out.push_str(&format!("{}| {} |\n", indent, rule));
        }
    }
}

fn inline_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items.iter().map(inline_item).collect(),
        _ => String::new(),
    }
}

fn inline_item(item: &Value) -> String {
    match item.get("type").and_then(Value::as_str) {
        Some("link") => {
            let label = inline_text(item.get("content"));
            let href = item.get("href").and_then(Value::as_str).unwrap_or("");
            format!("[{}]({})", label, href)
        }
        _ => {
            let text = item.get("text").and_then(Value::as_str).unwrap_or("");
            if text.trim().is_empty() {
                return text.to_string();
            }
            let style = |name: &str| {
                item.pointer(&format!("/styles/{}", name))
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            };
            // Keep surrounding whitespace outside the markers so "**bold** x" stays valid.
            let lead = &text[..text.len() - text.trim_start().len()];
            let trail = &text[text.trim_end().len()..];
            let mut core = text.trim().replace('\n', " ");
            if style("code") {
                core = format!("`{}`", core);
            }
            if style("bold") {
                core = format!("**{}**", core);
            }
            if style("italic") {
                core = format!("*{}*", core);
            }
            if style("strike") {
                core = format!("~~{}~~", core);
            }
            format!("{}{}{}", lead, core, trail)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn generated_summary_uses_its_markdown_and_template() {
        let result = json!({
            "markdown": "**Summary**\nAll good.\n\n## Actions\n- Ship it",
            "english_cache": {"source": {"template_id": "standard_meeting"}}
        });
        assert_eq!(
            extract(&result).unwrap(),
            "**Summary**\nAll good.\n\n## Actions\n- Ship it"
        );
        assert_eq!(template_id(&result).as_deref(), Some("standard_meeting"));
    }

    #[test]
    fn leading_title_heading_is_dropped_but_other_headings_stay() {
        let result = json!({"markdown": "# Weekly sync\n\n## Decisions\n- Yes"});
        assert_eq!(extract(&result).unwrap(), "## Decisions\n- Yes");
        assert_eq!(extract(&json!({"markdown": "# Only a title"})), None);
    }

    #[test]
    fn edited_summary_prefers_markdown_then_falls_back_to_blocknote() {
        let blocks = json!([
            {"type": "heading", "props": {"level": 2}, "content": [{"type": "text", "text": "Decisions", "styles": {}}]},
            {"type": "paragraph", "content": [
                {"type": "text", "text": "We chose ", "styles": {}},
                {"type": "text", "text": "option B", "styles": {"bold": true}},
                {"type": "text", "text": " (see ", "styles": {}},
                {"type": "link", "href": "https://example.com", "content": [{"type": "text", "text": "notes", "styles": {}}]},
                {"type": "text", "text": ").", "styles": {}}
            ]},
            {"type": "bulletListItem", "content": [{"type": "text", "text": "First", "styles": {}}], "children": [
                {"type": "bulletListItem", "content": [{"type": "text", "text": "Nested", "styles": {"italic": true}}]}
            ]},
            {"type": "bulletListItem", "content": [{"type": "text", "text": "Second", "styles": {}}]},
            {"type": "numberedListItem", "content": [{"type": "text", "text": "One", "styles": {}}]},
            {"type": "numberedListItem", "content": [{"type": "text", "text": "Two", "styles": {}}]},
            {"type": "checkListItem", "props": {"checked": true}, "content": [{"type": "text", "text": "Done", "styles": {}}]},
            {"type": "paragraph", "content": []}
        ]);
        let with_markdown = json!({"summary_json": blocks, "markdown": "Edited text"});
        assert_eq!(extract(&with_markdown).unwrap(), "Edited text");

        let only_blocks = json!({"summary_json": blocks});
        assert_eq!(
            extract(&only_blocks).unwrap(),
            "## Decisions\n\nWe chose **option B** (see [notes](https://example.com)).\n\n- First\n    - *Nested*\n- Second\n\n1. One\n2. Two\n\n- [x] Done"
        );
        assert_eq!(template_id(&only_blocks), None);
    }

    #[test]
    fn blocknote_table_and_code_block() {
        let blocks = json!([
            {"type": "table", "content": {"type": "tableContent", "rows": [
                {"cells": [[{"type": "text", "text": "Owner", "styles": {}}], [{"type": "text", "text": "Task", "styles": {}}]]},
                {"cells": [{"type": "tableCell", "content": [{"type": "text", "text": "Ed", "styles": {}}]}, [{"type": "text", "text": "A|B", "styles": {}}]]}
            ]}},
            {"type": "codeBlock", "content": [{"type": "text", "text": "x = 1", "styles": {}}]}
        ]);
        assert_eq!(
            blocknote_to_markdown(blocks.as_array().unwrap()),
            "| Owner | Task |\n| --- | --- |\n| Ed | A\\|B |\n\n```\nx = 1\n```\n"
        );
    }

    #[test]
    fn legacy_sections_follow_the_section_order() {
        let result = json!({
            "MeetingName": "Old meeting",
            "_section_order": ["next_steps", "summary"],
            "summary": {"title": "Summary", "blocks": [{"content": "It went well"}]},
            "next_steps": {"title": "Next steps", "blocks": [{"content": "Call Ed"}, {"content": "  "}]},
            "empty": {"title": "Empty", "blocks": []}
        });
        assert_eq!(
            extract(&result).unwrap(),
            "## Next steps\n\n- Call Ed\n\n## Summary\n\n- It went well"
        );
    }

    #[test]
    fn empty_or_unusable_results_give_none() {
        assert_eq!(extract(&json!({})), None);
        assert_eq!(extract(&json!({"markdown": "   "})), None);
        assert_eq!(extract(&json!({"summary_json": []})), None);
        assert_eq!(extract(&json!("just a string")), None);
    }
}
