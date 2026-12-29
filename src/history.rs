//! Password-free configuration snapshots and reversible changes. The files are those of 0.3.
use crate::client::{Router, is_mac, normalize_host, normalize_mac, usable_ip};
use crate::config::{home, variable};
use crate::error::{Error, Kind, Result, fail};
use crate::guest;
use crate::text::json_indent;
use regex_lite::Regex;
use serde_json::{Map, Value, json};
use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::Write;
use std::path::{Path, PathBuf};

pub type Request = (String, Value);

pub const READS: [(&str, &str, &str); 7] = [
    ("ports", "portforward/get", "user"),
    ("dhcp", "dhcpd/reservedaddr/show", "lan"),
    ("remote-admin", "http/config", ""),
    ("upnp", "upnp/config", ""),
    ("wifi", "wireless/bss/show", ""),
    ("wps", "wireless/wps/info", ""),
    ("dhcp-server", "dhcpd/config/get", "lan"),
];
pub const RESTORABLE: [&str; 4] = ["ports", "dhcp", "remote-admin", "upnp"];
const REMOTE: [&str; 4] = ["remotehttp_flag", "remotehttp_port", "remotehttps_flag", "remotehttps_port"];

/// The field that names a row of a group that is restored row by row.
fn key_of(group: &str) -> Option<&'static str> {
    match group {
        "ports" => Some("name"),
        "dhcp" => Some("mac"),
        _ => None,
    }
}

fn origin(host: &str) -> Result<String> {
    let url = normalize_host(host)?;
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", &url));
    let place = rest.split(['/', '?', '#']).next().unwrap_or_default().rsplit('@').next().unwrap_or_default();
    Ok(format!("{}://{}", scheme.to_lowercase(), place.to_lowercase()))
}

fn directory() -> PathBuf {
    let base = variable("XDG_STATE_HOME").map_or_else(|| home().join(".local").join("state"), PathBuf::from);
    base.join("iptime-cli").join("history")
}

/// Before the change, atomically put a private, readable JSON file on disk.
fn save(folder: &Path, id: &str, data: &Value) -> Result<()> {
    let at = |error: std::io::Error| Error::file(&error, folder);
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent).map_err(at)?;
    }
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    if !folder.is_dir() {
        builder.create(folder).map_err(at)?;
    }
    let mut file = tempfile::Builder::new().prefix(".iptime-").tempfile_in(folder).map_err(at)?;
    writeln!(file, "{}", json_indent(data, "  "))?;
    file.as_file().sync_all()?;
    file.persist(folder.join(format!("{id}.json"))).map_err(|e| at(e.error))?;
    Ok(())
}

fn router_mac(router: &mut Router) -> Result<String> {
    match router.product()?["mac"].as_str() {
        Some(mac) if is_mac(mac) => normalize_mac(mac),
        _ => fail("router did not report a usable hardware identity"),
    }
}

fn port(value: &Value) -> Option<u64> {
    value.as_u64().filter(|p| (1..=65535).contains(p))
}

fn span(value: &Value) -> Option<Value> {
    let start = port(&value["start"])?;
    let end = value.get("end").map_or(Some(start), port)?;
    match end {
        _ if end < start => None,
        _ if end == start => Some(json!({"start": start})),
        _ => Some(json!({"start": start, "end": end})),
    }
}

/// The named fields that hold plain values; nested ones may carry a password.
fn fields(row: &Value, names: &[&str]) -> Option<Map<String, Value>> {
    row.as_object()?;
    let plain = |v: &&Value| v.is_string() || v.is_boolean() || v.is_i64() || v.is_u64();
    Some(names.iter().filter_map(|k| Some(((*k).to_owned(), row.get(k).filter(plain)?.clone()))).collect())
}

/// Only the recognized fields of a group; None when anything is off.
fn recognized(group: &str, data: &Value, file: bool) -> Option<Value> {
    let label = |v: &Value| v.is_string().then(|| v.clone());
    let flag = |v: &Value| v.is_boolean().then(|| v.clone());
    let rows = |read: &dyn Fn(&Value) -> Option<Value>| data.as_array()?.iter().map(read).collect::<Option<Vec<_>>>();
    let out: Value = match group {
        "ports" => {
            // The router's own rules are never deleted or added.
            let own = |x: &&Value| file || x["fixed"] != true;
            let read = |x: &Value| {
                let protocol = x["protocol"].as_str().filter(|p| ["tcp", "udp", "tcpudp"].contains(p))?;
                Some(json!({"name": label(&x["name"])?, "active": flag(&x["active"])?, "protocol": protocol,
                            "target": usable_ip(&x["target"])?, "src": span(&x["src"])?, "dst": span(&x["dst"])?}))
            };
            data.as_array()?.iter().filter(own).map(read).collect::<Option<Vec<_>>>()?.into()
        }
        "dhcp" => rows(&|x| {
            let name = x.get("desc").map_or(Some("".into()), label)?;
            Some(json!({"mac": normalize_mac(x["mac"].as_str()?).ok()?, "ip": usable_ip(&x["ip"])?, "desc": name}))
        })?
        .into(),
        "remote-admin" => {
            let mut out = Map::new();
            for key in REMOTE {
                if let Some(value) = data.as_object()?.get(key) {
                    let value = if key.ends_with("flag") { flag(value)? } else { port(value)?.into() };
                    out.insert(key.to_owned(), value);
                }
            }
            let has = |key: &str| out.contains_key(key);
            if !has(REMOTE[0]) || !has(REMOTE[1]) || has(REMOTE[2]) != has(REMOTE[3]) {
                return None;
            }
            out.into()
        }
        "upnp" => json!({"enable": flag(if file { &data["enable"] } else { data })?}),
        "guest-wifi" if file => {
            let flags = data.as_object().filter(|o| !o.is_empty())?;
            flags.iter().all(|(k, v)| !k.is_empty() && v.is_boolean()).then(|| data.clone())?
        }
        "wifi" | "wps" => {
            let names: &[&str] = if group == "wifi" {
                &["bss", "ssid", "enable", "hide", "authenc"]
            } else {
                &["band", "mode", "status", "timeout"]
            };
            rows(&|row| fields(row, names).filter(|f| !f.is_empty()).map(Value::Object))?.into()
        }
        "dhcp-server" => {
            let mut out = fields(data, &["ntag", "enable", "min_ip", "max_ip", "mask", "gateway", "leasetime"])?;
            if let Some(dns) = data["dns"].as_array() {
                out.insert("dns".into(), dns.iter().map(usable_ip).collect::<Option<Vec<_>>>()?.into());
            }
            Some(out).filter(|out| !out.is_empty())?.into()
        }
        _ => return None,
    };
    if let (Some(key), Some(rows)) = (key_of(group), out.as_array()) {
        let twice = |(i, row): (usize, &Value)| rows[..i].iter().any(|other| other[key] == row[key]);
        if rows.iter().enumerate().any(twice) {
            return None;
        }
    }
    (!file || out == *data).then_some(out)
}

fn projection(group: &str, data: &Value, file: bool) -> Result<Value> {
    recognized(group, data, file)
        .ok_or_else(|| Error::new(Kind::Snapshot, format!("cannot read {group} settings in a supported format")))
}

fn contains(ids: &Value, id: &Value) -> bool {
    ids.as_array().is_some_and(|ids| ids.contains(id))
}

/// Every id exactly once among the rows.
fn same_ids(ids: &Value, rows: &[Value], key: &str) -> bool {
    let once = |id: &Value| rows.iter().filter(|row| row[key] == *id).count() == 1;
    ids.as_array().is_some_and(|ids| ids.iter().all(once)) && rows.iter().all(|row| contains(ids, &row[key]))
}

fn read_group(router: &mut Router, group: &str, ids: &Value) -> Result<Value> {
    let missing = |what: &str| Err(Error::new(Kind::Snapshot, format!("cannot read every requested {what} flag")));
    if group == "guest-wifi" {
        let profiles = guest::read_profiles(router)?;
        let ids: Vec<&str> = ids.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if ids.is_empty() || !ids.iter().all(|id| profiles.contains_key(*id)) {
            return missing("guest Wi-Fi");
        }
        let flags = ids.iter().map(|id| ((*id).to_owned(), guest::enabled(&profiles[*id]).into()));
        return Ok(Value::Object(flags.collect()));
    }
    let Some((_, method, params)) = READS.iter().find(|(name, ..)| *name == group) else {
        return fail(format!("unknown settings group {group}"));
    };
    let params = if params.is_empty() { Value::Null } else { (*params).into() };
    let mut data = projection(group, &router.call(method, params)?, false)?;
    if let (false, Some(rows)) = (ids.is_null(), data.as_array_mut()) {
        let key = key_of(group).unwrap_or("bss");
        rows.retain(|row| contains(ids, &row[key]));
        if group == "wifi" && !(same_ids(ids, rows, key) && rows.iter().all(|row| row["enable"].is_boolean())) {
            return missing("Wi-Fi enable");
        }
    }
    Ok(data)
}

fn capture(router: &mut Router, scope: &Map<String, Value>, required: bool) -> Result<(Map<String, Value>, Vec<Value>)> {
    let (mut values, mut unavailable) = (Map::new(), Vec::new());
    for (group, ids) in scope {
        match read_group(router, group, ids) {
            Ok(data) => drop(values.insert(group.clone(), data)),
            Err(error) if !required && matches!(error.kind, Kind::Api | Kind::Snapshot) => {
                unavailable.push(group.as_str().into())
            }
            Err(error) => return Err(error),
        }
    }
    Ok((values, unavailable))
}

pub fn snapshot(router: &mut Router, operation: &str, scope: &Map<String, Value>, undoable: bool) -> Result<Value> {
    let now = chrono::Utc::now();
    let (settings, unavailable) = capture(router, scope, undoable)?;
    let unique = RandomState::new().build_hasher().finish() as u32;
    Ok(json!({
        "version": 1, "id": format!("{}Z-{unique:08x}", now.format("%Y%m%dT%H%M%S%6f")),
        "timestamp": now.format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string(), "router": origin(&router.base)?,
        "mac": router_mac(router)?, "operation": operation, "undoable": undoable, "scope": scope,
        "settings": settings, "unavailable": unavailable}))
}

pub fn full_scope() -> Map<String, Value> {
    READS.iter().map(|(group, ..)| ((*group).to_owned(), Value::Null)).collect()
}

/// Save the settings a change will touch; without the file there is no change.
pub fn record(router: &mut Router, operation: &str, scope: &Map<String, Value>, undoable: bool) -> Result<String> {
    if router.dry_run {
        return Ok(String::new());
    }
    let entry = snapshot(router, operation, scope, undoable)?;
    let id = entry["id"].as_str().unwrap_or_default();
    save(&directory(), id, &entry)?;
    Ok(id.to_owned())
}

pub fn read_file(path: &Path) -> Result<Value> {
    let data = fs::read(path).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    match data {
        Some(data) if data["version"] == 1 => Ok(data),
        _ => fail(format!("cannot read an iptime-cli snapshot from {}", path.strip_prefix(".").unwrap_or(path).display())),
    }
}

fn is_id(text: &str) -> bool {
    Regex::new(r"^[0-9]{8}T[0-9]{12}Z-[0-9a-f]{8}$").unwrap().is_match(text)
}

/// Saved entries for this router address, newest first.
pub fn entries(host: &str) -> Result<Vec<Value>> {
    let (folder, host) = (directory(), origin(host)?);
    let names = fs::read_dir(&folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    let mut ids: Vec<String> = names.filter_map(|n| n.strip_suffix(".json").filter(|id| is_id(id)).map(str::to_owned)).collect();
    ids.sort_by(|a, b| b.cmp(a));
    let mut out = Vec::new();
    for id in ids {
        let data = read_file(&folder.join(format!("{id}.json")))?;
        if data["id"] == id && data["router"] == host {
            out.push(data);
        }
    }
    Ok(out)
}

pub fn select(host: &str, id: Option<&str>) -> Result<Value> {
    if id.is_some_and(|id| !is_id(id)) {
        return fail("invalid history ID; use iptime history to find the ID");
    }
    match entries(host)?.into_iter().find(|entry| id.is_none_or(|id| entry["id"] == id)) {
        Some(entry) if entry["undoable"] == true => Ok(entry),
        Some(_) => fail("this write has no automatic undo; choose another ID from iptime history"),
        None => fail("no matching history entry for this router"),
    }
}

/// A saved group must hold exactly what its scope names.
fn check_scope(group: &str, ids: &Value, rows: &Value) -> Result<()> {
    let names = ids.as_array().filter(|ids| ids.iter().all(Value::is_string));
    let list = rows.as_array().map(Vec::as_slice).unwrap_or_default();
    match group {
        "wifi" => {
            let named = names.is_some_and(|ids| !ids.is_empty() && !ids.contains(&"".into()));
            if !named || !list.iter().all(|row| row["enable"].is_boolean()) || !same_ids(ids, list, "bss") {
                return fail("invalid snapshot scope for Wi-Fi enable flags");
            }
        }
        "guest-wifi" => {
            let flags = rows.as_object().expect("guest flags are an object");
            if !names.is_some_and(|ids| ids.iter().all(|id| flags.contains_key(id.as_str().unwrap())))
                || !flags.keys().all(|k| contains(ids, &k.as_str().into()))
            {
                return fail("invalid snapshot scope for guest Wi-Fi flags");
            }
        }
        _ if ids.is_null() => {}
        _ => {
            let inside = |key| names.is_some() && list.iter().all(|row| contains(ids, &row[key]));
            if !key_of(group).is_some_and(inside) {
                return fail(format!("invalid snapshot scope for {group}"));
            }
        }
    }
    Ok(())
}

/// What changes, by group, and the requests that bring the saved settings back.
pub fn apply_plan(router: &mut Router, data: &Value, undo: bool) -> Result<(Map<String, Value>, Vec<Request>)> {
    if data["router"] != origin(&router.base)? || data["mac"] != router_mac(router)? {
        return fail("snapshot belongs to a different router");
    }
    let (Some(wanted), Some(saved)) = (data["settings"].as_object(), data["scope"].as_object()) else {
        return fail("invalid snapshot settings or scope");
    };
    if !undo && (data["operation"] != "backup" || *saved != full_scope()) {
        return fail("restore expects a file from iptime backup; use undo for history");
    }
    let mut scope = Map::new();
    for group in RESTORABLE.into_iter().chain(["wifi", "guest-wifi"].into_iter().filter(|_| undo)) {
        if let (Some(rows), Some(ids)) = (wanted.get(group), saved.get(group)) {
            check_scope(group, ids, &projection(group, rows, true)?)?;
            scope.insert(group.to_owned(), ids.clone());
        }
    }
    if undo && (scope.is_empty() || scope.len() != saved.len() || scope.len() != wanted.len()) {
        return fail("incomplete undo snapshot; no settings changed");
    }
    let (current, _) = capture(router, &scope, true)?;
    let (mut changed, mut requests) = (Map::new(), Vec::new());
    let mut send = |method: &str, params: Value| requests.push((method.to_owned(), params));
    for group in scope.keys() {
        let (old, new) = (&current[group], &wanted[group]);
        if old == new {
            continue;
        }
        let touched = match group.as_str() {
            "ports" | "dhcp" => {
                let key = key_of(group).expect("a row group");
                let (before, after) = (old.as_array().unwrap(), new.as_array().unwrap());
                let ids = |rows: &[Value], other: &[Value]| -> Vec<Value> {
                    rows.iter().filter(|row| !other.contains(row)).map(|row| row[key].clone()).collect()
                };
                let (remove, add) = (ids(before, after), ids(after, before));
                if remove.is_empty() && add.is_empty() {
                    continue;
                }
                if !remove.is_empty() {
                    match key {
                        "name" => send("portforward/del", json!({"type": "user", "list": remove})),
                        _ => send("dhcpd/reservedaddr/del", json!({"ntag": "lan", "mac": remove})),
                    }
                }
                for row in after.iter().filter(|row| add.contains(&row[key])) {
                    if key == "name" {
                        send("portforward/add", row.clone());
                    } else {
                        send(
                            "dhcpd/reservedaddr/add",
                            json!({"ntag": "lan", "mac": row["mac"], "ip": row["ip"], "desc": row["desc"]}),
                        );
                    }
                }
                let mut touched = remove;
                touched.extend(add.into_iter().filter(|id| !before.iter().any(|row| row[key] == *id)));
                touched.into()
            }
            "remote-admin" => {
                let (old, mut params) = (old.as_object().unwrap(), new.as_object().unwrap().clone());
                if old.len() != params.len() || !old.keys().all(|k| params.contains_key(k)) {
                    return fail("router no longer reports the same remote-admin fields");
                }
                params.insert("commit".into(), true.into());
                send("http/config", params.into());
                Value::Null
            }
            "upnp" => {
                send("upnp/config", new["enable"].clone());
                Value::Null
            }
            "wifi" => {
                let mut touched = Vec::new();
                for row in new.as_array().unwrap() {
                    let (bss, enable) = (&row["bss"], &row["enable"]);
                    if old.as_array().unwrap().iter().any(|now| now["bss"] == *bss && now["enable"] != *enable) {
                        touched.push(bss.clone());
                        send("wireless/bss/set", json!({"bss": bss, "enable": enable, "commit": true}));
                    }
                }
                if touched.is_empty() {
                    continue;
                }
                touched.into()
            }
            _ => {
                let flags = new.as_object().unwrap().iter().filter(|(k, v)| old[k.as_str()] != **v);
                let flags: Map<String, Value> = flags.map(|(k, v)| (k.clone(), v.clone())).collect();
                for (method, params) in guest::plan(&guest::read_profiles(router)?, &flags)? {
                    send(&method, params);
                }
                flags.keys().cloned().collect::<Vec<_>>().into()
            }
        };
        changed.insert(group.clone(), touched);
    }
    // Make remote administration the last change; it might end the connection.
    requests.sort_by_key(|(method, _)| method == "http/config");
    Ok((changed, requests))
}

pub fn scope_of(group: &str, ids: Value) -> Map<String, Value> {
    Map::from_iter([(group.to_owned(), ids)])
}

/// The settings a raw write touches, and whether undo can bring them back.
pub fn raw_scope(method: &str, params: &Value) -> (Map<String, Value>, bool) {
    if method == "upnp/config" && params.is_boolean() {
        return (scope_of("upnp", Value::Null), true);
    }
    if let Some(keys) = params.as_object() {
        let bss = params["bss"].as_str().is_some_and(|b| !b.is_empty());
        if method == "wireless/bss/set" && keys.len() == 3 && bss && params["enable"].is_boolean() && params["commit"] == true {
            return (scope_of("wifi", json!([params["bss"]])), true);
        }
        if ["portforward/add", "portforward/set"].contains(&method) && params["name"].is_string() {
            return (scope_of("ports", json!([params["name"]])), method == "portforward/add");
        }
        let names = params["list"].as_array().is_some_and(|list| list.iter().all(Value::is_string));
        if method == "portforward/del" && params["type"] == "user" && names {
            return (scope_of("ports", params["list"].clone()), true);
        }
        if ["dhcpd/reservedaddr/add", "dhcpd/reservedaddr/del"].contains(&method) && params["ntag"] == "lan" {
            let one = [params["mac"].clone()];
            let macs = params["mac"].as_array().map_or(&one[..], Vec::as_slice);
            let macs: Option<Vec<String>> = macs.iter().map(|m| normalize_mac(m.as_str()?).ok()).collect();
            if let Some(macs) = macs {
                return (scope_of("dhcp", macs.into()), true);
            }
        }
        if method == "http/config" && keys.keys().all(|k| k == "commit" || REMOTE.contains(&k.as_str())) {
            return (scope_of("remote-admin", Value::Null), true);
        }
    }
    for (prefix, group) in [("wireless/wps/", "wps"), ("wireless/", "wifi"), ("dhcpd/config/", "dhcp-server")] {
        if method.starts_with(prefix) {
            return (scope_of(group, Value::Null), false);
        }
    }
    (full_scope(), false)
}
