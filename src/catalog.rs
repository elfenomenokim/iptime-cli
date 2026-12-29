//! Methods the admin UI (Flutter, firmware 16.x) calls, one per line in catalog.txt:
//! method|kind|status|params|note, sorted by method.  Extracted from the admin bundle, build 16.00.0.
//!
//! kind: read, write, danger (loses config, drops the connection or flashes firmware) or session.
//! status: ok = answered on real hardware; absent = the model did not know it; used = a write an earlier
//! script sent to real hardware; bundle = seen in the admin bundle, never called by us.
use serde_json::{Value, json};

const CATALOG: &str = include_str!("catalog.txt");

fn rows() -> impl Iterator<Item = [&'static str; 5]> {
    CATALOG.lines().map(|line| {
        let mut parts = line.split('|');
        std::array::from_fn(|_| parts.next().expect("five catalog fields"))
    })
}

/// A method that is not in the catalog is a write, whatever its name looks like.
pub fn classify(method: &str, params: &Value) -> &'static str {
    match rows().find(|row| row[0] == method).map_or("write", |row| row[1]) {
        "read" if !params.is_null() && (method.ends_with("/config") || method.ends_with("/config/original")) => "write",
        kind => kind,
    }
}

pub fn changes(method: &str, params: &Value) -> bool {
    matches!(classify(method, params), "write" | "danger")
}

pub fn all_methods() -> Vec<Value> {
    rows()
        .map(|[method, kind, status, params, note]| {
            json!({"method": method, "kind": kind, "status": status, "firmware": "16.00.0", "params": params, "note": note})
        })
        .collect()
}
