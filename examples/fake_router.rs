//! A small fake of the ipTIME admin API with made-up data, to try the CLI without a router.
//!
//!     cargo run --example fake_router -- --port 8080
//!     IPTIME_PASSWORD=secret iptime --host 127.0.0.1:8080 clients
//!
//! Not a router: it only knows the methods the CLI uses. Login is admin / secret. --old-ui serves the
//! classic login and read-only IUX routes, --captcha asks for a CAPTCHA, --lockout refuses the login,
//! --upgrade-outage N is how long it stays away after flashing. Writes only change data in memory.
#![allow(dead_code)] // tests use the server, the example uses main
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Fake {
    pub state: Value,
    pub calls: Vec<Value>,
    pub logins: usize,
    pub old_ui: bool,
    pub captcha: bool,
    pub lockout: bool,
    /// Methods this router answers with "Method not found".
    pub missing: Vec<&'static str>,
    pub outage: f64,
    sessions: Vec<String>,
    upgrade: Option<usize>,
    down_until: Instant,
}

pub fn fresh_state() -> Value {
    let station = |mac: u8, ip: &str, name: &str, kind: &str, addressing: &str, detail: Value| {
        json!({"mac": format!("AA:BB:CC:00:00:{mac:02}"),
               "info": {"ip": ip, "type": addressing, "name": name, "product_id": "", "product_name": "", "ptype": "normal", "icon": ""},
               "connection": {"type": kind, "upstream_mac": "AA:BB:CC:00:10:01", kind: detail}})
    };
    let wifi = |bss: &str, rssi: i32, down: u32, up: u32, down_bytes: u64, up_bytes: u64| {
        json!({"bss": bss, "duration": 3600, "rssi": rssi, "normal_power": 100, "down_speed": down, "up_speed": up,
               "down_bytes": down_bytes, "up_bytes": up_bytes})
    };
    let mesh = json!([
        {"type": "main", "enable": true, "hide": false, "access": "all", "authenc": "wpa2psk_aes", "ssid": "example-mesh", "password": "example-mesh-key"},
        {"type": "guest", "enable": false, "hide": false, "access": "internet", "authenc": "wpa2psk_aes", "ssid": "example-guest", "password": "example-guest-key"}]);
    let band = |band: &str| json!({"band": band, "enable": true, "separated": false, "bss": mesh});
    let bss = |bss: &str, ssid: &str| json!({"bss": bss, "enable": true, "ssid": ssid, "hide": false, "authenc": "wpa2psk_aes", "password": "example-wifi-key"});
    let lease = |mac: &str, ip: &str, left: u32, name: &str| json!({"mac": format!("AA:BB:CC:00:00:{mac}"), "ip": ip, "remaining": left, "desc": name});
    json!({
        "mesh": {"global": {"enable": false, "role": "agent"}, "wifi_all": mesh, "wifi_band": [band("2g"), band("5g")]},
        "stations": [
            station(1, "192.168.0.10", "desktop", "wired", "static", json!({"port": "lan2", "link": 1000, "down_bytes": 52428800, "up_bytes": 10485760})),
            station(2, "192.168.0.11", "nas", "wired", "dhcp", json!({"port": "lan4", "link": 1000, "down_bytes": 9437184000u64, "up_bytes": 2147483648u64})),
            station(3, "192.168.0.20", "laptop", "wireless", "dhcp", wifi("5g.1", -48, 866, 780, 734003200, 104857600)),
            station(4, "192.168.0.21", "phone", "wireless", "dhcp", wifi("5g.1", -61, 433, 390, 31457280, 5242880)),
            station(5, "192.168.0.30", "smart-plug", "wireless", "dhcp", wifi("2g.1", -70, 72, 72, 1048576, 524288))],
        "leases": [lease("02", "192.168.0.11", 80000, "nas"), lease("03", "192.168.0.20", 6400, "laptop"),
                   lease("04", "192.168.0.21", 3200, "phone"), lease("05", "192.168.0.30", 70000, "smart-plug")],
        "reserved": [{"mac": "AA:BB:CC:00:00:02", "ip": "192.168.0.11", "desc": "NAS"}],
        "forwards": [
            {"name": "Web server", "active": true, "protocol": "tcp", "target": "192.168.0.10", "priority": 1, "fixed": false,
             "src": {"start": 8080}, "dst": {"start": 80}},
            {"name": "Game range", "active": false, "protocol": "udp", "target": "192.168.0.20", "priority": 2, "fixed": false,
             "src": {"start": 27000, "end": 27010}, "dst": {"start": 27000, "end": 27010}}],
        "upnp": [{"name": "example-portmap_udp_40001", "active": true, "protocol": "udp", "target": "192.168.0.21", "priority": 3,
                  "fixed": false, "src": {"start": 40001}, "dst": {"start": 40001}}],
        "http": {"mode": "HTTP", "http_port": 80, "remotehttp_flag": false, "remotehttp_port": 8080, "https_port": 443,
                 "remotehttps_flag": false, "remotehttps_port": 8443},
        "admin_changed": true, "upnp_enabled": false, "rebooted": false, "fw": "16.000",
        "wps": [{"band": "2g", "mode": "ap", "status": "stop", "timeout": 0}, {"band": "5g", "mode": "ap", "status": "stop", "timeout": 0}],
        "wifi": [bss("2g.1", "example-2.4G"), bss("5g.1", "example-5G")]})
}

fn error(code: i32, message: &str) -> Value {
    json!({"result": null, "error": {"code": code, "message": message}})
}

struct Request {
    method: String,
    path: String,
    host: String,
    origin: String,
    cookie: String,
    body: String,
}

fn read(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace().map(str::to_owned);
    let (method, path) = (words.next()?, words.next()?);
    let mut request =
        Request { method, path, host: String::new(), origin: String::new(), cookie: String::new(), body: String::new() };
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.split_once(':') else { break };
        let value = value.trim();
        match name.to_lowercase().as_str() {
            "host" => request.host = value.to_owned(),
            "origin" => request.origin = value.to_owned(),
            "cookie" => request.cookie = value.to_owned(),
            "content-length" => length = value.parse().ok()?,
            _ => {}
        }
    }
    reader.take(length).read_to_string(&mut request.body).ok()?;
    Some(request)
}

/// Status, content type, extra header line and body.
type Answer = (u16, &'static str, String, String);

fn html(body: impl Into<String>) -> Answer {
    (200, "text/html", String::new(), body.into())
}

fn data(body: Value) -> Answer {
    (200, "application/json", String::new(), body.to_string())
}

fn not_found() -> Answer {
    (404, "text/plain", String::new(), "not found".into())
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            state: fresh_state(),
            calls: Vec::new(),
            logins: 0,
            old_ui: false,
            captcha: false,
            lockout: false,
            missing: Vec::new(),
            outage: 3.0,
            sessions: Vec::new(),
            upgrade: None,
            down_until: Instant::now(),
        }
    }
}

impl Fake {
    /// Serve on this port of the loopback address (0 picks one); returns the port in use.
    pub fn serve(self, port: u16) -> std::io::Result<(u16, Arc<Mutex<Fake>>)> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Mutex::new(self));
        let fake = shared.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let Some(request) = read(&stream) else { continue };
                let mut fake = fake.lock().unwrap();
                if Instant::now() < fake.down_until {
                    continue; // rebooting: drop the connection without an answer
                }
                let (status, kind, header, body) = if fake.old_ui { fake.classic(&request) } else { fake.answer(&request) };
                let head =
                    format!("HTTP/1.0 {status} OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{header}\r\n", body.len());
                let _ = stream.write_all((head + &body).as_bytes());
            }
        });
        Ok((port, shared))
    }

    fn new_session(&mut self) -> String {
        self.sessions.push(format!("{:016x}", 0x5eed_0000 + self.logins));
        self.sessions.last().unwrap().clone()
    }

    fn answer(&mut self, request: &Request) -> Answer {
        if request.method == "GET" && request.path.starts_with("/ui") {
            return html("<html><script src='flutter_bootstrap.js'></script></html>");
        }
        if request.method != "POST" || request.path != "/cgi/service.cgi" {
            return not_found();
        }
        if request.origin != format!("http://{}", request.host) {
            return data(error(-32000, "Unauthenticated"));
        }
        let body: Value = serde_json::from_str(&request.body).unwrap_or_default();
        let method = body["method"].as_str().unwrap_or_default();
        if method == "session/login" {
            self.logins += 1;
            if self.captcha {
                return data(json!({"result": "captcha", "error": {"code": -1, "message": "captcha required"}}));
            }
            if self.lockout {
                return data(json!({"result": "locked", "error": {"code": -2, "message": "too many failures, wait 60 seconds"}}));
            }
            if body["params"] != json!({"id": "admin", "pw": "secret"}) {
                return data(json!({"result": "fail", "error": {"code": -3, "message": "wrong id or password"}}));
            }
            let cookie = format!("Set-Cookie: sid={}; Path=/\r\n", self.new_session());
            return (200, "application/json", cookie, json!({"result": "done"}).to_string());
        }
        let session = request.cookie.split("; ").find_map(|c| c.strip_prefix("sid=")).unwrap_or_default();
        if !self.sessions.iter().any(|s| s == session) {
            return data(error(-32000, "Unauthenticated"));
        }
        if method == "session/logout" {
            self.sessions.retain(|s| s != session);
            return data(json!({"result": "done"}));
        }
        self.calls.push(body.clone());
        if self.missing.contains(&method) {
            return data(error(-32601, "Method not found"));
        }
        data(self.dispatch(method, &body["params"]).map_or_else(|e| e, |result| json!({"result": result})))
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> Result<Value, Value> {
        let st = &mut self.state;
        let invalid = |text: &str| Err(error(-32602, text));
        Ok(match method {
            "session/info" => {
                json!({"type": "session", "ip": "192.168.0.50", "location": "lan", "mac": "AA:BB:CC:00:00:50", "timeout": 1800, "level": "auth"})
            }
            "admin/auth/info" => json!({"auth": "session", "timeout": 1800, "captcha": {"use": "off", "tolerance": 3}}),
            "admin/changed" => st["admin_changed"].clone(),
            "product/info" => {
                json!({"name": "ipTIME FAKE-1000", "id": "fake1000", "company": "EFM Networks", "type": "wireless_router",
                "mac": "AA:BB:CC:00:10:01", "version": "16.00.0", "wan_mac": "AA:BB:CC:00:10:02", "vendor": "efm"})
            }
            "firmware/info" => json!({"version": st["fw"], "build_date": "2026.01.01 00:00:00", "snapshot": "0000000"}),
            "firmware/version/latest" => json!("16.010"),
            "firmware/upgrade/online" if st["fw"] == "16.010" => return Err(error(-1, "no need to upgrade")),
            "firmware/upgrade/online" => {
                self.upgrade = Some(0);
                json!("done")
            }
            "firmware/upgrade/status" => {
                let stages = [
                    json!({"stage": "starting"}),
                    json!({"stage": "checking"}),
                    json!({"stage": "downloading", "downloading": 20}),
                    json!({"stage": "downloading", "downloading": 70}),
                    json!({"stage": "waiting"}),
                    json!({"stage": "writing"}),
                ];
                let Some(i) = self.upgrade else { return Ok(json!({"stage": "idle"})) };
                self.upgrade = Some(i + 1);
                if i >= stages.len() {
                    // Flashing is done: the router reboots and forgets its sessions.
                    st["fw"] = "16.010".into();
                    self.upgrade = None;
                    self.down_until = Instant::now() + Duration::from_secs_f64(self.outage);
                    self.sessions.clear();
                }
                stages[i.min(5)].clone()
            }
            "system/info" => json!({"version": "16.00.0", "uptime": 93784, "connected_period": 93700, "wan_link": "1000f",
                "dhcpd": {"enable": true, "startip": "192.168.0.2", "endip": "192.168.0.254"},
                "wireless": [{"band": "2g", "bss": [{"enable": true, "ssid": "example-2.4G", "password": "example-wifi-key"}]}]}),
            "network/interface/wan1/info" => {
                json!({"type": "dhcp", "ifname": "eth3", "link": true, "status": "up", "protocol_status": "ok",
                "mac": "AA:BB:CC:00:10:02", "ip": "203.0.113.7", "mask": "255.255.255.0", "gateway": "203.0.113.1", "mtu": 1500,
                "device": "eth", "connected_period": 93700})
            }
            "network/interface/lan/info" => {
                json!({"type": "static", "ifname": "br0", "link": true, "status": "up", "mac": "AA:BB:CC:00:10:01",
                "ip": "192.168.0.1", "mask": "255.255.255.0", "gateway": "", "mtu": 1500})
            }
            "network/dns/info" => json!(["198.51.100.2", "198.51.100.3"]),
            "port/link/status" => {
                json!([{"type": "wan", "port": 1, "link": "1000f"}, {"type": "lan", "port": 1, "link": "down"}])
            }
            "port/stat/get" => {
                json!([{"type": "wan", "port": 1, "rx": {"byte": 3221225472000u64, "packet": 1}, "tx": {"byte": 322122547200u64, "packet": 1}}])
            }
            "dhcpd/config/get" => {
                json!({"ntag": "lan", "enable": true, "min_ip": "192.168.0.2", "max_ip": "192.168.0.254", "mask": "255.255.255.0",
                "gateway": "192.168.0.1", "dns": ["192.168.0.1"], "leasetime": 86400})
            }
            "dhcpd/lease/show" => st["leases"].clone(),
            "dhcpd/reservedaddr/show" => st["reserved"].clone(),
            "dhcpd/reservedaddr/add" => {
                rows(st, "reserved").push(json!({"mac": params["mac"], "ip": params["ip"], "desc": params["desc"]}));
                json!("done")
            }
            "dhcpd/reservedaddr/del" => {
                rows(st, "reserved").retain(|x| !listed(&params["mac"], &x["mac"]));
                json!("done")
            }
            "network/interface/lan/stations" => st["stations"].clone(),
            "wireless/band/show" => {
                json!([{"band": "2g", "channel": "6", "mode": "11ax", "width": 40}, {"band": "5g", "channel": "36", "mode": "11ax", "width": 80}])
            }
            "wireless/band/info" => {
                json!([{"band": "2g", "activated": true, "channel": "6"}, {"band": "5g", "activated": true, "channel": "36"}])
            }
            "wireless/bss/info" => rows(st, "wifi").iter().map(|x| json!({"bss": x["bss"], "run": x["enable"]})).collect(),
            "wireless/bss/show" => st["wifi"].clone(),
            "wireless/bss/set" => match rows(st, "wifi").iter_mut().find(|row| row["bss"] == params["bss"]) {
                Some(row) if params["enable"].is_boolean() && params["commit"] == true => {
                    row["enable"] = params["enable"].clone();
                    json!("done")
                }
                _ => return invalid("Invalid parameters"),
            },
            "easymesh/config" if params.is_null() => st["mesh"].clone(),
            "easymesh/config" => {
                let mesh = &mut st["mesh"];
                if mesh["global"] != json!({"enable": true, "role": "controller"}) {
                    return invalid("Not an active controller");
                }
                let update = &params["wifi_band"][0];
                if params["global"] == json!({"enable": true}) && params["wifi_all"].is_array() {
                    mesh["wifi_all"] = params["wifi_all"].clone();
                } else if let Some(row) = rows(mesh, "wifi_band").iter_mut().find(|row| row["band"] == update["band"]) {
                    *row = update.clone();
                } else {
                    return invalid("Invalid EasyMesh parameters");
                }
                json!("done")
            }
            "wireless/wps/info" => st["wps"].clone(),
            "wireless/wps/stop" => match rows(st, "wps").iter_mut().find(|row| row["band"] == *params) {
                Some(row) => {
                    (row["status"], row["timeout"]) = ("stop".into(), 0.into());
                    json!("done")
                }
                None => return invalid("Unknown band"),
            },
            "upnp/config" if params.is_null() => st["upnp_enabled"].clone(),
            "upnp/config" if params.is_boolean() => {
                st["upnp_enabled"] = params.clone();
                json!("done")
            }
            "upnp/config" => return invalid("Expected a boolean"),
            "portforward/get" => st[if params == "user" { "forwards" } else { "upnp" }].clone(),
            "portforward/add" => {
                let rules = rows(st, "forwards");
                if rules.iter().any(|x| x["name"] == params["name"]) {
                    return Err(error(-100, "duplicate name"));
                }
                let mut rule = params.clone();
                (rule["priority"], rule["fixed"]) = ((rules.len() + 1).into(), false.into());
                rules.push(rule);
                st["forwards"].clone()
            }
            "portforward/del" => {
                rows(st, "forwards").retain(|x| !listed(&params["list"], &x["name"]));
                st["forwards"].clone()
            }
            "http/config" if params.is_null() => st["http"].clone(),
            "http/config" => {
                for key in ["remotehttp_flag", "remotehttp_port", "remotehttps_flag", "remotehttps_port"] {
                    if let Some(value) = params.get(key) {
                        st["http"][key] = value.clone();
                    }
                }
                json!("done")
            }
            "reboot/now" => {
                st["rebooted"] = true.into();
                json!("done")
            }
            "firmware/upgrade/prepare" => json!("done"),
            "api/has" => json!(true),
            _ => return Err(error(-32601, "Method not found")),
        })
    }

    fn classic(&mut self, request: &Request) -> Answer {
        let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        let query: Vec<(&str, &str)> = query.split('&').filter_map(|pair| pair.split_once('=')).collect();
        if request.method == "POST" {
            let login = path == "/sess-bin/login_handler.cgi";
            self.logins += usize::from(login);
            let fields: Vec<&str> = request.body.split('&').collect();
            let known = ["captcha_on=0", "username=admin", "passwd=secret"].iter().all(|field| fields.contains(field));
            if !login || self.captcha || self.lockout || !known {
                return html(r#"<script>location="/sess-bin/login_session.cgi?noauto=1";</script>"#);
            }
            return html(format!("<script>function setCookie(id) {{}}\nsetCookie('{}');</script>", self.new_session()));
        }
        let session = request.cookie.strip_prefix("efm_session_id=").unwrap_or_default();
        match path {
            "/" => return html(r#"<meta http-equiv=refresh content="0; URL=login/login.cgi">"#),
            "/sess-bin/login_session.cgi" => {
                if query.contains(&("logout", "1")) {
                    self.sessions.retain(|s| s != session);
                }
                return html(format!(
                    r#"<form method=post action="/sess-bin/login_handler.cgi"><input type=hidden name="captcha_on" value={}>
                    <input type=hidden name=captcha_file><input name=username><input name=passwd type=password><input name=captcha_code></form>"#,
                    u8::from(self.captcha)
                ));
            }
            "/version" | "/build_date" | "/cgi/iux_get.cgi" => {}
            _ => return not_found(),
        }
        if !self.sessions.iter().any(|s| s == session) {
            return html(r#"<script>location="/m_login.cgi"; //session_timeout</script>"#);
        }
        match path {
            "/version" => html("12.180\n"),
            "/build_date" => html("2026.01.01 00:00:00\n"),
            _ => {
                let get = |key: &str| query.iter().find(|(k, _)| *k == key).map_or("", |(_, v)| *v);
                let route = (get("tmenu"), get("smenu"), get("act"), get("category"));
                self.calls.push(json!([route.0, route.1, route.2, route.3]));
                self.classic_read(route).map_or_else(not_found, data)
            }
        }
    }

    fn classic_read(&mut self, route: (&str, &str, &str, &str)) -> Option<Value> {
        let st = &mut self.state;
        // The vendor page ends several lists with an empty object.
        let ended = |mut rows: Vec<Value>| {
            rows.push(json!({"": ""}));
            rows
        };
        Some(match route {
            ("firmware", "sysinfo", ..) => json!({"productname": "ipTIME FAKE-CLASSIC", "firmversion": "12.180",
                "connectinfo": [{"wanname": "wan1", "wantype": "dynamic", "wanstatus": "CONNECTED", "ipaddr": "203.0.113.7"}]}),
            ("sysconf", "info", "status", _) => json!({"extra": {"version": "12.180", "time": "93784"},
                "internal": {"sip": "192.168.0.2", "eip": "192.168.0.254"},
                "wireless": [{"ssid": "example-2.4G", "mhzstr": "2.4 GHz", "wpapsk": "example-wifi-key",
                              "mode": "D_STARTED_STATUS.D_SYSTEM_INFO_WIRELESS_ENC_ENABLE."}]}),
            ("netinfo", "laninfo", "config", _) => json!({"laninfo": {"ip": "192.168.0.1", "netmask": "255.255.255.0"}}),
            ("netinfo", "laninfo", "status", _) => {
                let row = |s: &Value| {
                    let wired = s["connection"]["type"] == "wired";
                    json!({"hwaddr": s["mac"], "ipaddr": s["info"]["ip"], "hostname": s["info"]["name"],
                           "dynamic": if s["info"]["type"] == "dhcp" { "1" } else { "0" }, "connect_type": if wired { "S_WIRE" } else { "S_WIRELESS" }})
                };
                json!({"addlist": ended(rows(st, "stations").iter().map(row).collect())})
            }
            ("netinfo", "dhcpd", "data", _) => {
                let row = |r: &Value| json!({"hwaddr": r["mac"], "ipaddr": r["ip"], "hostname": r["desc"]});
                json!({"dellease": ended(rows(st, "reserved").iter().map(row).collect())})
            }
            ("natrouterconf", "portforward", "config", category @ ("portforward" | "upnp")) => {
                let port = |v: &Value| v.as_u64().map_or(String::new(), |p| p.to_string());
                let row = |r: &Value| {
                    json!({"name": r["name"], "ip": r["target"], "protocol": r["protocol"], "disabled": if r["active"] == true { "0" } else { "1" },
                           "fixed": "0", "extsport": port(&r["src"]["start"]), "exteport": port(&r["src"]["end"]),
                           "intsport": port(&r["dst"]["start"]), "inteport": port(&r["dst"]["end"])})
                };
                let (from, to) = if category == "upnp" { ("upnp", "upnp_rules") } else { ("forwards", "pf_rules") };
                json!({to: ended(rows(st, from).iter().map(row).collect())})
            }
            ("firewallconf", "accesslist", "config", _) => json!({"remote": {"remoteflag": "0", "remoteport": "8080"}}),
            _ => return None,
        })
    }
}

fn rows<'a>(state: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    state[key].as_array_mut().expect("a list")
}

fn listed(list: &Value, item: &Value) -> bool {
    list.as_array().is_some_and(|list| list.contains(item))
}

fn main() {
    let mut fake = Fake::default();
    let mut port = 8080;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => port = args.next().and_then(|v| v.parse().ok()).expect("--port NUMBER"),
            "--upgrade-outage" => fake.outage = args.next().and_then(|v| v.parse().ok()).expect("--upgrade-outage SECONDS"),
            "--old-ui" => fake.old_ui = true,
            "--captcha" => fake.captcha = true,
            "--lockout" => fake.lockout = true,
            _ => panic!("unknown option {arg}; see the top of examples/fake_router.rs"),
        }
    }
    let (port, _shared) = fake.serve(port).expect("the port is free");
    println!("fake ipTIME router on http://127.0.0.1:{port}/  (admin / secret)");
    loop {
        std::thread::park();
    }
}
