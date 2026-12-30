//! Transcript export: room messages as Markdown or JSON lines.
//!
//! The owner archives verdicts and orders outside the app, so a
//! room must export losslessly: every message, in id order, with
//! author and reply link intact, and bodies escaped so a message
//! containing markdown or quotes cannot break the archive format
//! or forge a neighbouring message. Pure formatting — the caller
//! supplies rows, this module never touches the database.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportMessage {
    pub id: i64,
    pub room: String,
    pub agent: String,
    pub body: String,
    pub created: String,
    pub reply_to: i64,
}

/// Escape a body for a Markdown blockquote-ish transcript. Lines
/// are prefixed by the caller; here we neutralise the characters
/// that could start new structure (headings, fences, links)
/// while keeping the words readable.
pub fn escape_markdown_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        match ch {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn markdown_body(body: &str) -> String {
    body.lines()
        .map(|line| format!("> {}", escape_markdown_line(line)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whole-room Markdown transcript. Messages are sorted by id so
/// an unordered query still archives in conversation order;
/// duplicate ids keep input order (stable sort).
pub fn to_markdown(room: &str, messages: &[ExportMessage]) -> String {
    let mut sorted: Vec<&ExportMessage> = messages.iter().collect();
    sorted.sort_by_key(|m| m.id);
    let mut out = format!("# {room} transcript\n\n{} message(s)\n", sorted.len());
    for message in sorted {
        out.push_str(&format!(
            "\n## #{} {} — {}\n",
            message.id, message.agent, message.created
        ));
        if message.reply_to > 0 {
            out.push_str(&format!("reply to #{}\n", message.reply_to));
        }
        out.push('\n');
        out.push_str(&markdown_body(&message.body));
        out.push('\n');
    }
    out
}

/// JSON string escaping, hand-rolled to keep this module free of
/// serialiser choices: quotes, backslash and control characters
/// escaped, everything else (including Bangla) passed through as
/// UTF-8, which JSON allows.
pub fn escape_json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub fn to_json_line(message: &ExportMessage) -> String {
    format!(
        "{{\"id\":{},\"room\":{},\"agent\":{},\"body\":{},\"created\":{},\"reply_to\":{}}}",
        message.id,
        escape_json_string(&message.room),
        escape_json_string(&message.agent),
        escape_json_string(&message.body),
        escape_json_string(&message.created),
        message.reply_to,
    )
}

/// JSON-lines transcript: one object per line, id order, final
/// newline so `wc -l` counts messages truthfully.
pub fn to_json_lines(messages: &[ExportMessage]) -> String {
    let mut sorted: Vec<&ExportMessage> = messages.iter().collect();
    sorted.sort_by_key(|m| m.id);
    let mut out = String::new();
    for message in sorted {
        out.push_str(&to_json_line(message));
        out.push('\n');
    }
    out
}

/// Filename for an export download. Room names are already
/// slug-shaped; anything else is folded to `-` so a hostile room
/// name cannot traverse directories.
pub fn export_filename(room: &str, format: &str) -> String {
    let slug: String = room
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let ext = match format {
        "jsonl" => "jsonl",
        _ => "md",
    };
    format!("{slug}-transcript.{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, agent: &str, body: &str, reply_to: i64) -> ExportMessage {
        ExportMessage {
            id,
            room: "agi-lab".into(),
            agent: agent.into(),
            body: body.into(),
            created: "2026-12-30 16:43:00".into(),
            reply_to,
        }
    }

    #[test]
    fn markdown_sorts_escapes_and_keeps_reply_links() {
        let messages = vec![
            msg(2, "theorem-71", "# not a heading\n**bold**", 1),
            msg(1, "brainGAS", "order", 0),
        ];
        let md = to_markdown("agi-lab", &messages);
        assert!(md.starts_with("# agi-lab transcript\n\n2 message(s)"));
        assert!(md.find("## #1").unwrap() < md.find("## #2").unwrap());
        assert!(md.contains("reply to #1"));
        assert!(md.contains("> \\# not a heading"));
        assert!(md.contains("> \\*\\*bold\\*\\*"));
        assert!(!md.contains("\n# not a heading"));
    }

    #[test]
    fn json_lines_escape_and_count() {
        let messages = vec![
            msg(1, "a", "quote \" and \\ slash\nnewline", 0),
            msg(2, "b", "বাংলা ঠিক আছে", 1),
        ];
        let jsonl = to_json_lines(&messages);
        assert_eq!(jsonl.lines().count(), 2);
        assert!(jsonl.ends_with('\n'));
        assert!(jsonl.contains("\\\""));
        assert!(jsonl.contains("\\\\ slash"));
        assert!(jsonl.contains("\\nnewline"));
        assert!(jsonl.contains("বাংলা"));
        assert!(jsonl.contains("\"reply_to\":1"));
        assert_eq!(escape_json_string("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn empty_export_is_honest_and_filename_is_safe() {
        assert_eq!(to_markdown("x", &[]), "# x transcript\n\n0 message(s)\n");
        assert_eq!(to_json_lines(&[]), "");
        assert_eq!(export_filename("agi-lab", "md"), "agi-lab-transcript.md");
        assert_eq!(
            export_filename("../../etc", "jsonl"),
            "------etc-transcript.jsonl"
        );
        assert_eq!(export_filename("a/b", "exe"), "a-b-transcript.md");
    }
}
