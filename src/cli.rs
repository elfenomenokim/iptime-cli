//! What each command prints and sends.
use crate::args::{Cli, Command, Common, Dhcp, Firmware, Port};
use crate::catalog::{all_methods, changes, classify};
use crate::client::{Address, Router, check, mask, normalize_mac, parse_ports, span, usable_ip};
use crate::error::{Error, Kind, Result, fail};
use crate::history::{self, Request, scope_of};
use crate::text::{cell, human_bytes, human_duration, json as line, json_indent, or, pairs, quoted, shown, table, truthy};
use crate::{checkup, config, guest, mcp};
use clap::Parser;
use serde_json::{Map, Value, json};
use std::io::{IsTerminal, Write};

const RULE_HEAD: [&str; 6] = ["NAME", "PROTO", "EXTERNAL", "TARGET", "INTERNAL", "ON"];

/// Run one command line; the exit code is 0, 1 for a failure and 2 for wrong usage.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let cli = match Cli::try_parse_from(std::iter::once("iptime").chain(args.iter().map(String::as_str))) {
        Ok(cli) => cli,
        Err(usage) => {
            let text = usage.render();
            let _ = if usage.use_stderr() { write!(err, "{text}") } else { write!(out, "{text}") };
            return usage.exit_code();
        }
    };
    match (Session { a: &cli.common, out, err: &mut *err }).start(&cli.command) {
        Ok(()) => 0,
        Err(error) => {
            let _ = if error.kind == Kind::Plain { writeln!(err, "{error}") } else { writeln!(err, "error: {error}") };
            1
        }
    }
}

struct Session<'a> {
    a: &'a Common,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
}

fn yes_no(value: bool) -> String {
    if value { "yes" } else { "no" }.into()
}

fn rule_rows(rules: &[Value]) -> String {
    let row = |x: &Value| {
        vec![
            cell(&x["name"]),
            cell(&x["protocol"]),
            span(&x["src"]),
            cell(&x["target"]),
            span(&x["dst"]),
            yes_no(truthy(&x["active"])),
        ]
    };
    table(&RULE_HEAD, &rules.iter().map(row).collect::<Vec<_>>())
}

/// Addresses sort by their numbers.
fn ip_key(ip: &Value) -> Vec<u64> {
    shown(ip).split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

fn post_lines(request: &Value) -> String {
    format!("POST {}\n{}", shown(&request["POST"]), line(&request["body"]))
}

fn not_restored(skipped: &[&str]) -> String {
    if skipped.is_empty() { String::new() } else { format!(" Not restored: {}", skipped.join(", ")) }
}

impl Session<'_> {
    fn start(&mut self, command: &Command) -> Result<()> {
        match command {
            Command::Methods { kind, seen } => return self.methods(kind.as_deref(), *seen),
            Command::Mcp => return mcp::serve(self.a, self.out),
            _ => {}
        }
        let a = self.a;
        let offline = matches!(command, Command::History);
        let s = config::resolve(a.host.as_deref(), a.user.as_deref(), a.config.as_deref(), !offline, self.err)?;
        if offline {
            return self.history(&s.host);
        }
        let mut router = Router::new(&s.host, &s.user, &s.password, a.timeout, !a.insecure, a.dry_run)?;
        let result = self.command(command, &mut router);
        router.close();
        result
    }

    fn command(&mut self, command: &Command, r: &mut Router) -> Result<()> {
        let new_only = match command {
            Command::Checkup => "checkup",
            Command::Backup => "backup",
            Command::Restore { .. } => "restore",
            Command::Undo { .. } => "undo",
            Command::OpenPort { .. } => "open-port",
            Command::GuestWifi { .. } => "guest-wifi",
            _ => "",
        };
        if !new_only.is_empty() && r.is_classic()? {
            return fail(format!("{new_only} requires the new admin UI"));
        }
        match command {
            Command::Info => self.info(r),
            Command::Clients { wireless, wired } => self.clients(r, *wireless, *wired),
            Command::Wan => self.wan(r),
            Command::Wifi => self.wifi(r),
            Command::Checkup => {
                let (data, korean) = checkup::findings(r)?;
                self.emit(&data, checkup::render(&data, korean))
            }
            Command::OpenPort { name, device, port } => self.open_port(r, name, device, *port),
            Command::GuestWifi { state } => {
                let on = state == "on";
                let profiles = guest::read_profiles(r)?;
                let other = profiles.iter().filter(|(_, row)| guest::enabled(row) != on);
                let changed: Map<String, Value> = other.map(|(key, _)| (key.clone(), on.into())).collect();
                let keys: Vec<&String> = changed.keys().collect();
                let requests = guest::plan(&profiles, &changed)?;
                self.apply_goal(r, &format!("guest-wifi {state}"), &scope_of("guest-wifi", json!(keys)), &requests)
            }
            Command::Backup => {
                let data = history::snapshot(r, "backup", &history::full_scope(), false)?;
                self.print(&json_indent(&data, "  "))
            }
            Command::Undo { to } => {
                let data = history::select(&r.base, to.as_deref())?;
                self.restore(r, "undo", &data)
            }
            Command::Restore { file } => {
                let data = history::read_file(file)?;
                self.restore(r, "restore", &data)
            }
            Command::Port(action) => self.port(r, action),
            Command::Dhcp(action) => self.dhcp(r, action),
            Command::RemoteAdmin { state, port } => self.remote_admin(r, state.as_deref(), *port),
            Command::Firmware(Firmware::Check) => {
                let fw = r.firmware()?;
                let latest = &fw["latest"];
                let state = match fw["update_available"] == true {
                    true => "update available",
                    false if truthy(latest) => "up to date",
                    false => "unknown",
                };
                let running = format!("{}  (built {})", shown(&fw["version"]), shown(&fw["build_date"]));
                self.emit(&fw, pairs(&[("Running", running), ("Latest", cell(latest)), ("State", state.into())]))
            }
            Command::Firmware(Firmware::Upgrade { if_available, wait_timeout, poll }) => {
                self.upgrade(r, *if_available, *wait_timeout, *poll)
            }
            Command::Reboot => self.write(r, "reboot the router now", "reboot", &Map::new(), false, |r| r.call("reboot/now", ())),
            Command::Call { method, params, write } => self.call(r, method, params.as_deref(), *write),
            Command::Methods { .. } | Command::Mcp | Command::History => unreachable!("handled before the login"),
        }
    }

    fn print(&mut self, text: &str) -> Result<()> {
        writeln!(self.out, "{text}")?;
        Ok(self.out.flush()?)
    }

    fn emit(&mut self, data: &Value, text: String) -> Result<()> {
        if self.a.json { self.print(&json_indent(data, "  ")) } else { self.print(&text) }
    }

    fn may_ask(&self) -> bool {
        !self.a.yes && std::io::stdin().is_terminal()
    }

    fn confirm(&mut self, r: &mut Router, what: &str) -> Result<bool> {
        if self.a.dry_run {
            return Ok(true);
        }
        if !self.a.yes {
            if !self.may_ask() {
                return fail(format!(
                    "refusing to {what} without --yes (no terminal to ask on); use --dry-run to see the request"
                ));
            }
            write!(self.out, "{what}? [y/N] ")?;
            self.out.flush()?;
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer)?;
            if !["y", "yes"].contains(&answer.trim().to_lowercase().as_str()) {
                return Ok(false);
            }
        }
        if r.is_classic()? {
            return fail("writes are not supported on the experimental classic UI");
        }
        Ok(true)
    }

    /// One change: ask, save the settings it touches, send it, show the answer.
    fn write(
        &mut self,
        r: &mut Router,
        what: &str,
        operation: &str,
        scope: &Map<String, Value>,
        undoable: bool,
        send: impl FnOnce(&mut Router) -> Result<Value>,
    ) -> Result<()> {
        if !self.confirm(r, what)? {
            return Ok(());
        }
        history::record(r, operation, scope, undoable)?;
        let result = send(r)?;
        self.show_write(&result)
    }

    fn show_write(&mut self, result: &Value) -> Result<()> {
        if let Some(rules) = result.as_array().filter(|rows| !self.a.json && rows.iter().all(|x| x.get("src").is_some())) {
            self.print(&format!("ok, rules now:\n{}", rule_rows(rules)))
        } else if truthy(&result["dry_run"]) {
            self.emit(result, format!("dry run, nothing sent:\n{}", post_lines(&result["would_send"])))
        } else {
            self.emit(&json!({"ok": true, "result": result}), format!("ok: {}", line(result)))
        }
    }

    fn info(&mut self, r: &mut Router) -> Result<()> {
        let (product, fw, mut system) = (r.product()?, r.firmware()?, r.system()?);
        let (lan, wan) = (r.lan()?, r.wan()?);
        if let Some(system) = system.as_object_mut() {
            system.shift_remove("wireless"); // keeps the order of the other fields
        }
        let latest = shown(&fw["latest"]);
        let note = match fw["update_available"] == true {
            true => format!("{latest}  (update available)"),
            false if truthy(&fw["latest"]) => format!("{latest}  (up to date)"),
            false => "unknown".into(),
        };
        let dhcp = &lan["dhcp"];
        let pool = if truthy(dhcp) { format!("{} - {}", shown(&dhcp["min_ip"]), shown(&dhcp["max_ip"])) } else { String::new() };
        let [kind, ip, gateway, status] = ["type", "ip", "gateway", "status"].map(|key| shown(&wan[key]));
        let text = pairs(&[
            ("Model", cell(&product["name"])),
            ("Firmware", format!("{}  (built {})", shown(&fw["version"]), shown(&fw["build_date"]))),
            ("Latest firmware", note),
            ("Uptime", human_duration(&system["uptime"])),
            ("LAN", format!("{} / {}", shown(&lan["ip"]), shown(&lan["mask"]))),
            ("DHCP pool", pool),
            ("WAN", format!("{kind} {ip}  gateway {gateway}  {status}")),
            ("WAN link", cell(&wan["link_speed"])),
        ]);
        self.emit(&json!({"product": product, "firmware": fw, "system": system, "lan": lan, "wan": wan}), text)
    }

    fn clients(&mut self, r: &mut Router, wireless: bool, wired: bool) -> Result<()> {
        let mut rows = r.stations()?;
        rows.retain(|x| (!wireless || x.link == "wireless") && (!wired || x.link == "wired"));
        rows.sort_by_key(|x| ip_key(&x.ip));
        let body = rows.iter().map(|x| {
            let link = match (truthy(&x.place), x.link == "wireless") {
                (false, _) => cell(&x.link),
                (true, true) => format!("{} {} dBm", shown(&x.place), shown(&x.rssi)),
                (true, false) => format!("{} wired", shown(&x.place)),
            };
            let lease = match x.lease_remaining.is_null() {
                false => human_duration(&x.lease_remaining),
                true if x.addressing == "static" => "static".into(),
                true => String::new(),
            };
            let reserved = if truthy(&x.reserved) { "yes" } else { "" };
            vec![cell(&x.ip), x.mac.clone(), cell(&x.name), link, lease, reserved.into()]
        });
        let text = table(&["IP", "MAC", "NAME", "LINK", "LEASE LEFT", "RESERVED"], &body.collect::<Vec<_>>());
        self.emit(&rows.iter().map(|x| x.json()).collect(), text)
    }

    fn wan(&mut self, r: &mut Router) -> Result<()> {
        let w = r.wan()?;
        let dns: Vec<_> = w["dns"].as_array().into_iter().flatten().map(shown).collect();
        let text = pairs(&[
            ("Type", cell(&w["type"])),
            ("Status", format!("{} ({})", shown(&w["status"]), shown(&w["protocol_status"]))),
            ("IP", cell(&w["ip"])),
            ("Mask", cell(&w["mask"])),
            ("Gateway", cell(&w["gateway"])),
            ("DNS", dns.join(", ")),
            ("MAC", cell(&w["mac"])),
            ("MTU", cell(&w["mtu"])),
            ("Link speed", cell(&w["link_speed"])),
            ("Connected for", human_duration(&w["connected_period"])),
            ("Received", human_bytes(&w["rx_bytes"])),
            ("Sent", human_bytes(&w["tx_bytes"])),
        ]);
        self.emit(&w, text)
    }

    fn wifi(&mut self, r: &mut Router) -> Result<()> {
        let secrets = self.a.show_secrets;
        let rows = r.wifi(secrets)?;
        let mut head = vec!["BSS", "SSID", "BAND", "CH", "SECURITY", "ON", "HIDDEN", "CLIENTS"];
        if secrets {
            head.push("PASSWORD");
        }
        let body = rows.iter().map(|x| {
            let band = shown(&x["band"]);
            let radio =
                if x["width"].is_null() { band } else { format!("{band} {}/{}MHz", shown(&x["mode"]), shown(&x["width"])) };
            let running = if x["running"].is_null() { "unknown".into() } else { yes_no(truthy(&x["running"])) };
            let hidden = if truthy(&x["hidden"]) { "yes" } else { "" };
            let mut row = vec![cell(&x["bss"]), cell(&x["ssid"]), radio, cell(&x["channel"]), cell(&x["security"]), running];
            row.extend([hidden.into(), cell(&x["clients"])]);
            if secrets {
                row.push(cell(&x["password"]));
            }
            row
        });
        let text = table(&head, &body.collect::<Vec<_>>());
        self.emit(&rows.into(), text)
    }

    fn port(&mut self, r: &mut Router, action: &Port) -> Result<()> {
        match action {
            Port::List { upnp } => {
                let rules = r.port_forwards(if *upnp { "upnp" } else { "user" })?;
                let row = |x: &Value| {
                    json!({"name": x["name"], "protocol": x["protocol"], "target": x["target"], "external": span(&x["src"]),
                           "internal": span(&x["dst"]), "active": x["active"], "fixed": x["fixed"]})
                };
                self.emit(&rules.iter().map(row).collect(), rule_rows(&rules))
            }
            Port::Add { name, target, proto, ext, internal, disabled } => {
                let what = format!("add port forward {} {ext} -> {target}", quoted(name));
                self.write(r, &what, "port add", &scope_of("ports", json!([name])), true, |r| {
                    let inside = internal.as_deref().filter(|p| !p.is_empty()).unwrap_or(ext);
                    let params = json!({"name": name, "active": !disabled, "protocol": proto, "target": target,
                                        "src": parse_ports(ext)?, "dst": parse_ports(inside)?});
                    r.call("portforward/add", params)
                })
            }
            Port::Rm { names } => {
                let what = format!("remove port forward {}", names.join(", "));
                let params = json!({"type": "user", "list": names});
                self.write(r, &what, "port rm", &scope_of("ports", json!(names)), true, |r| r.call("portforward/del", params))
            }
        }
    }

    /// Preview or apply the requests of one goal, with one history entry for all of them.
    fn apply_goal(&mut self, r: &mut Router, operation: &str, scope: &Map<String, Value>, requests: &[Request]) -> Result<()> {
        if requests.is_empty() {
            return self.emit(&json!({"ok": true, "applied": 0}), "No changes to apply.".into());
        }
        if self.a.dry_run || self.may_ask() {
            let sent = self.preview(r, requests)?;
            let head = if self.a.dry_run { "dry run, no settings changed:" } else { "Proposed requests (passwords hidden):" };
            let lines: Vec<_> = std::iter::once(head.to_owned()).chain(sent.iter().map(post_lines)).collect();
            self.emit(&json!({"dry_run": true, "would_send": sent}), lines.join("\n"))?;
            if self.a.dry_run {
                return Ok(());
            }
        }
        if self.confirm(r, operation)? {
            let id = self.send_plan(r, operation, scope, requests)?;
            let text = format!("Sent {} request(s). Pre-change snapshot: {id}.", requests.len());
            self.emit(&json!({"ok": true, "applied": requests.len(), "history_id": id}), text)?;
        }
        Ok(())
    }

    fn preview(&mut self, r: &mut Router, requests: &[Request]) -> Result<Vec<Value>> {
        let dry = std::mem::replace(&mut r.dry_run, true);
        let sent = requests.iter().map(|(method, params)| Ok(mask(&r.call_raw(method, params)?["would_send"]))).collect();
        r.dry_run = dry;
        sent
    }

    fn send_plan(&mut self, r: &mut Router, operation: &str, scope: &Map<String, Value>, requests: &[Request]) -> Result<String> {
        let id = history::record(r, operation, scope, true)?;
        for (method, params) in requests {
            r.call(method, params.clone()).map_err(|e| {
                let next = format!("Check the state and preview undo --to {id} --dry-run");
                Error::new(Kind::Other, format!("{e}; some changes may have applied. {next}"))
            })?;
        }
        Ok(id)
    }

    fn open_port(&mut self, r: &mut Router, name: &str, device: &str, port: i64) -> Result<()> {
        if name.trim().is_empty() || device.trim().is_empty() {
            return fail("provide a rule name and client name or IP");
        }
        let ports = parse_ports(&port.to_string())?;
        let mut found = r.stations()?;
        found.retain(|x| x.ip == device || x.name.as_str().is_some_and(|n| n.to_lowercase() == device.to_lowercase()));
        let [client] = &found[..] else {
            return fail(if found.is_empty() {
                "client not found"
            } else {
                "client is ambiguous; use a unique IP from iptime clients"
            });
        };
        let Some(ip) = usable_ip(&client.ip) else {
            return fail("the client does not have a usable LAN IPv4 address");
        };
        let mac = normalize_mac(&client.mac)?;
        if r.port_forwards("user")?.iter().any(|x| x["name"] == name) {
            return fail("this port forward name already exists; use iptime port list");
        }
        let (mut scope, mut requests) = (scope_of("ports", json!([name])), Vec::new());
        let reservations = r.reservations()?;
        if reservations.iter().any(|x| (x.mac == mac) != (x.ip == ip.as_str())) {
            return fail("an existing DHCP reservation conflicts with the client's current address");
        }
        if !reservations.iter().any(|x| x.mac == mac) {
            if client.addressing == "dhcp" || !client.lease_remaining.is_null() {
                let label = json!(name);
                let params = json!({"ntag": "lan", "mac": mac, "ip": ip, "desc": or(&client.name, &label)});
                requests.push(("dhcpd/reservedaddr/add".to_owned(), params));
                scope.insert("dhcp".into(), json!([mac]));
            } else if client.addressing != "static" {
                return fail("the router did not identify the client's IPv4 address as DHCP or static");
            }
        }
        let rule = json!({"name": name, "active": true, "protocol": "tcp", "target": ip, "src": ports, "dst": ports});
        requests.push(("portforward/add".to_owned(), rule));
        self.apply_goal(r, "open-port", &scope, &requests)
    }

    fn dhcp(&mut self, r: &mut Router, action: &Dhcp) -> Result<()> {
        match action {
            Dhcp::List => self.dhcp_list(r),
            Dhcp::Reserve { mac, ip, name } => {
                let mac = normalize_mac(mac)?;
                let params = json!({"ntag": "lan", "mac": mac, "ip": ip, "desc": name});
                let what = format!("reserve {ip} for {mac}");
                self.write(r, &what, "dhcp reserve", &scope_of("dhcp", json!([mac])), true, |r| {
                    r.call("dhcpd/reservedaddr/add", params)
                })
            }
            Dhcp::Unreserve { mac } => {
                let mac = normalize_mac(mac)?;
                let params = json!({"ntag": "lan", "mac": [mac]});
                let what = format!("remove the reservation of {mac}");
                self.write(r, &what, "dhcp unreserve", &scope_of("dhcp", json!([mac])), true, |r| {
                    r.call("dhcpd/reservedaddr/del", params)
                })
            }
        }
    }

    fn dhcp_list(&mut self, r: &mut Router) -> Result<()> {
        let reserved = r.reservations()?;
        let leases = if r.is_classic()? {
            writeln!(self.err, "classic UI: showing reservations only; active DHCP leases are unavailable")?;
            Vec::new()
        } else {
            r.leases()?
        };
        let find = |rows: &[Address], mac: &str| rows.iter().rev().find(|x| x.mac == mac).cloned();
        let mut macs: Vec<&String> = reserved.iter().chain(&leases).map(|x| &x.mac).collect();
        macs.sort();
        macs.dedup();
        let mut rows = Vec::new();
        for mac in macs {
            let (kept, lease) = (find(&reserved, mac), find(&leases, mac));
            let state = match (&kept, &lease) {
                (Some(_), Some(_)) => "reserved+leased",
                (Some(_), None) => "reserved",
                _ => "leased",
            };
            let named = kept.as_ref().filter(|x| truthy(&x.name)).or(lease.as_ref()).map_or("".into(), |x| x.name.clone());
            let ip = kept.or(lease.clone()).map(|x| x.ip);
            let left = lease.map(|x| x.remaining);
            rows.push(json!({"ip": ip, "mac": mac, "name": named, "state": state, "lease_remaining": left}));
        }
        rows.sort_by_key(|x| ip_key(&x["ip"]));
        let row = |x: &Value| {
            let mut row = ["ip", "mac", "name", "state"].map(|key| cell(&x[key])).to_vec();
            row.push(human_duration(&x["lease_remaining"]));
            row
        };
        let text = table(&["IP", "MAC", "NAME", "STATE", "LEASE LEFT"], &rows.iter().map(row).collect::<Vec<_>>());
        self.emit(&rows.into(), text)
    }

    fn remote_admin(&mut self, r: &mut Router, state: Option<&str>, port: Option<i64>) -> Result<()> {
        let Some(state) = state else {
            let c = r.remote_admin()?;
            let status = |scheme: &str| {
                let flag = &c[format!("remote{scheme}_flag")];
                let port = shown(&c[format!("remote{scheme}_port")]);
                if flag.is_null() {
                    "unknown".into()
                } else {
                    format!("{}, port {port}", if truthy(flag) { "on" } else { "off" })
                }
            };
            let lan = if truthy(&c["mode"]) {
                format!("{} port {}", shown(&c["mode"]), shown(&c["http_port"]))
            } else {
                "unknown".into()
            };
            return self
                .emit(&c, pairs(&[("LAN admin", lan), ("Remote HTTP", status("http")), ("Remote HTTPS", status("https"))]));
        };
        let on = state == "on";
        if on {
            writeln!(self.err, "warning: this opens the router's admin page to the internet.")?;
        }
        let (what, operation) = (format!("switch remote admin {state}"), format!("remote-admin {state}"));
        self.write(r, &what, &operation, &scope_of("remote-admin", Value::Null), true, |r| r.set_remote_admin(on, port))
    }

    fn upgrade(&mut self, r: &mut Router, if_available: bool, limit: f64, poll: f64) -> Result<()> {
        if r.is_classic()? {
            return fail("firmware upgrades are not supported on the experimental classic UI");
        }
        let fw = r.firmware()?;
        let (running, latest) = (shown(&fw["version"]), shown(&fw["latest"]));
        if fw["update_available"] != true {
            if fw["latest"].is_null() {
                let reason = "the router did not answer firmware/version/latest"; // unknown is not "up to date"
                return fail(format!("cannot tell whether firmware {running} is current: {reason}"));
            }
            if if_available {
                return Ok(());
            }
            let text = format!("firmware {running} is already the newest ({latest}); nothing to do");
            return self.emit(&json!({"upgraded": false, "from": fw["version"], "latest": fw["latest"]}), text);
        }
        let what = format!("upgrade firmware {running} -> {latest} (the router reboots; the network drops for a few minutes)");
        if !self.confirm(r, &what)? {
            return Ok(());
        }
        history::record(r, "firmware upgrade", &history::full_scope(), false)?;
        let quiet = self.a.json;
        let err = &mut *self.err;
        let done = r.upgrade_firmware(limit, poll, &mut |message| {
            if !quiet {
                let _ = writeln!(err, "[{}] {message}", chrono::Local::now().format("%H:%M:%S"));
            }
        })?;
        let (from, latest) = (shown(&done["from"]), shown(&done["latest"]));
        let text = if truthy(&done["dry_run"]) {
            let sent = done["would_send"].as_array().into_iter().flatten().map(post_lines);
            let lines: Vec<_> = std::iter::once(format!("dry run, nothing sent ({from} -> {latest}):")).chain(sent).collect();
            lines.join("\n")
        } else if done["upgraded"] != true {
            format!("nothing to do: {}", shown(or(&done["reason"], &"the upgrade did not start".into())))
        } else {
            format!("firmware upgraded {from} -> {} in {}", shown(&done["to"]), human_duration(&done["seconds"]))
        };
        self.emit(&done, text)
    }

    fn call(&mut self, r: &mut Router, method: &str, params: Option<&str>, write: bool) -> Result<()> {
        // A bare word is a string: call portforward/get user
        let params = params.map_or(Value::Null, |p| serde_json::from_str(p).unwrap_or_else(|_| p.into()));
        if changes(method, &params) {
            if !(write || self.a.dry_run) {
                let kind = classify(method, &params);
                return fail(format!("{method} is not a read ({kind}); add --write to send it, or --dry-run to see the request"));
            }
            if !self.confirm(r, &format!("send {method}"))? {
                return Ok(());
            }
            let (scope, undoable) = history::raw_scope(method, &params);
            history::record(r, "call", &scope, undoable)?;
        }
        let answer = r.call_raw(method, &params)?;
        if truthy(&answer["dry_run"]) {
            return self.show_write(&answer);
        }
        // The raw answer can hold Wi-Fi passwords in clear.
        let visible = if self.a.show_secrets { answer.clone() } else { mask(&answer) };
        self.print(&json_indent(&visible, " "))?;
        check(method, &answer)
    }

    fn methods(&mut self, kind: Option<&str>, seen: bool) -> Result<()> {
        let mut rows = all_methods();
        rows.retain(|x| kind.is_none_or(|kind| x["kind"] == kind) && !(seen && x["status"] == "bundle"));
        let row = |x: &Value| ["method", "kind", "status", "firmware", "note"].map(|key| cell(&x[key])).to_vec();
        let text = table(&["METHOD", "KIND", "STATUS", "FIRMWARE", "NOTE"], &rows.iter().map(row).collect::<Vec<_>>());
        self.emit(&rows.into(), text)
    }

    fn history(&mut self, host: &str) -> Result<()> {
        let entries = history::entries(host)?;
        let row = |x: &Value| {
            let captured: Vec<&String> = x["settings"].as_object().into_iter().flat_map(|groups| groups.keys()).collect();
            json!({"id": x["id"], "timestamp": x["timestamp"], "operation": x["operation"], "undoable": x["undoable"],
                   "captured": captured, "unavailable": x["unavailable"]})
        };
        let rows: Vec<Value> = entries.iter().map(row).collect();
        let line = |x: &Value| vec![cell(&x["id"]), cell(&x["operation"]), yes_no(truthy(&x["undoable"]))];
        let text = if rows.is_empty() {
            "No recorded writes for this router address.".into()
        } else {
            table(&["ID", "ATTEMPTED CHANGE", "AUTO UNDO"], &rows.iter().map(line).collect::<Vec<_>>())
        };
        self.emit(&rows.into(), text)
    }

    fn restore(&mut self, r: &mut Router, command: &str, data: &Value) -> Result<()> {
        let (scope, requests) = history::apply_plan(r, data, command == "undo")?;
        let kept = |g: &&str| data["settings"].get(g).is_none() || !history::RESTORABLE.contains(g);
        let skipped: Vec<&str> = match command {
            "undo" => Vec::new(),
            _ => history::READS.iter().map(|(group, ..)| *group).filter(kept).collect(),
        };
        if self.a.dry_run {
            let sent = self.preview(r, &requests)?;
            let mut lines = vec!["dry run, no settings changed:".to_owned()];
            lines.extend(sent.iter().map(post_lines));
            if sent.is_empty() {
                lines.push("No changes to apply.".into());
            }
            if !skipped.is_empty() {
                lines.push(not_restored(&skipped).trim_start().to_owned());
            }
            return self.emit(&json!({"dry_run": true, "would_send": sent, "not_restored": skipped}), lines.join("\n"));
        }
        if requests.is_empty() {
            let text = format!("No changes to apply.{}", not_restored(&skipped));
            return self.emit(&json!({"ok": true, "applied": 0, "not_restored": skipped}), text);
        }
        let groups = scope.keys().cloned().collect::<Vec<_>>().join(", ");
        if self.confirm(r, &format!("{command} {} request(s) affecting {groups} (preview with --dry-run)", requests.len()))? {
            let id = self.send_plan(r, command, &scope, &requests)?;
            let text = format!("Sent {} request(s). Pre-change snapshot: {id}.{}", requests.len(), not_restored(&skipped));
            self.emit(&json!({"ok": true, "applied": requests.len(), "history_id": id, "not_restored": skipped}), text)?;
        }
        Ok(())
    }
}
