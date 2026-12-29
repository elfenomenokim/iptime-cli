//! Text as the 0.3 releases printed it: JSON spacing, None, quoting, tables and units.
use serde::Serialize;
use serde_json::Value;
use serde_json::ser::{Formatter, PrettyFormatter, Serializer};
use std::io::{self, Write};
use unicode_width::UnicodeWidthChar;

struct Spaced {
    ascii: bool,
}

impl Formatter for Spaced {
    fn begin_array_value<W: ?Sized + Write>(&mut self, w: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { w.write_all(b", ") }
    }
    fn begin_object_key<W: ?Sized + Write>(&mut self, w: &mut W, first: bool) -> io::Result<()> {
        self.begin_array_value(w, first)
    }
    fn begin_object_value<W: ?Sized + Write>(&mut self, w: &mut W) -> io::Result<()> {
        w.write_all(b": ")
    }
    fn write_string_fragment<W: ?Sized + Write>(&mut self, w: &mut W, text: &str) -> io::Result<()> {
        if !self.ascii {
            return w.write_all(text.as_bytes());
        }
        for c in text.chars() {
            if (' '..='~').contains(&c) {
                w.write_all(&[c as u8])?;
            } else {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(w, "\\u{unit:04x}")?;
                }
            }
        }
        Ok(())
    }
}

fn serialize(value: &Value, formatter: impl Formatter) -> String {
    let mut out = Vec::new();
    value.serialize(&mut Serializer::with_formatter(&mut out, formatter)).expect("JSON values serialize");
    String::from_utf8(out).expect("JSON is UTF-8")
}

/// One line, with a space after each comma and colon.
pub fn json(value: &Value) -> String {
    serialize(value, Spaced { ascii: false })
}

/// The same with every non-ASCII character escaped: the form sent to the router and to MCP clients.
pub fn json_ascii(value: &Value) -> String {
    serialize(value, Spaced { ascii: true })
}

pub fn json_indent(value: &Value, indent: &str) -> String {
    serialize(value, PrettyFormatter::with_indent(indent.as_bytes()))
}

pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The first value when it is not empty, else the second.
pub fn or<'a>(first: &'a Value, second: &'a Value) -> &'a Value {
    if truthy(first) { first } else { second }
}

pub fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => out.extend(['\\', c]),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// A value inside a sentence: a missing one reads None.
pub fn shown(value: &Value) -> String {
    let nested = |v: &Value| v.as_str().map_or_else(|| shown(v), quoted);
    match value {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) => format!("[{}]", a.iter().map(nested).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => {
            let rows: Vec<_> = o.iter().map(|(k, v)| format!("{}: {}", quoted(k), nested(v))).collect();
            format!("{{{}}}", rows.join(", "))
        }
    }
}

/// A value alone in a cell: a missing one is empty.
pub fn cell(value: &Value) -> String {
    if value.is_null() { String::new() } else { shown(value) }
}

fn pad(text: &str, size: usize) -> String {
    text.to_owned() + &" ".repeat(size - width(text))
}

/// Korean letters take two columns.
fn width(text: &str) -> usize {
    text.chars().map(|c| if c.width() == Some(2) { 2 } else { 1 }).sum()
}

pub fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let sizes: Vec<usize> =
        headers.iter().enumerate().map(|(i, h)| rows.iter().map(|r| width(&r[i])).fold(width(h), usize::max)).collect();
    let line = |cells: Vec<&str>| {
        let padded: Vec<_> = cells.iter().zip(&sizes).map(|(c, size)| pad(c, *size)).collect();
        padded.join("  ").trim_end().to_owned()
    };
    let mut lines = vec![line(headers.to_vec())];
    lines.extend(rows.iter().map(|r| line(r.iter().map(String::as_str).collect())));
    lines.join("\n")
}

/// Two columns: name and value.
pub fn pairs(items: &[(&str, String)]) -> String {
    let size = items.iter().map(|(k, _)| width(k)).max().unwrap_or(0);
    items.iter().map(|(k, v)| format!("{}  {v}", pad(k, size))).collect::<Vec<_>>().join("\n")
}

pub fn human_bytes(value: &Value) -> String {
    let Some(mut n) = value.as_f64() else { return String::new() };
    if n < 1024.0 {
        return format!("{n:.0} B");
    }
    let mut unit = "";
    for next in ["KB", "MB", "GB", "TB"] {
        n /= 1024.0;
        unit = next;
        if n < 1024.0 {
            break;
        }
    }
    format!("{n:.1} {unit}")
}

pub fn human_duration(value: &Value) -> String {
    let Some(seconds) = value.as_i64().or_else(|| value.as_f64().map(|n| n as i64)) else {
        return cell(value);
    };
    let (d, h, m, s) =
        (seconds.div_euclid(86400), seconds.rem_euclid(86400) / 3600, seconds.rem_euclid(3600) / 60, seconds.rem_euclid(60));
    let mut parts = Vec::new();
    if d != 0 {
        parts.push(format!("{d}d"));
    }
    if h != 0 || d != 0 {
        parts.push(format!("{h}h"));
    }
    if m != 0 || h != 0 || d != 0 {
        parts.push(format!("{m}m"));
    }
    if d == 0 && h == 0 {
        parts.push(format!("{s}s"));
    }
    parts.join(" ")
}
