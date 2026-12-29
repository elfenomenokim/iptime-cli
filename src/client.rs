//! HTTP client and typed reads and writes for the ipTIME admin interfaces.
use crate::catalog::changes;
use crate::error::{Error, Kind, Result, fail, os_text};
use crate::old_ui::Classic;
use crate::text::{json, json_ascii, or, quoted, shown, truthy};
use regex_lite::Regex;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

const UPGRADE: [(&str, &str); 2] = [("firmware/upgrade/prepare", r#"{"method":"auto"}"#), ("firmware/upgrade/online", "null")];

pub fn is_mac(text: &str) -> bool {
    Regex::new(r"^[0-9A-Fa-f]{2}([:-][0-9A-Fa-f]{2}){5}$").unwrap().is_match(text)
}

pub fn normalize_mac(mac: &str) -> Result<String> {
    if !is_mac(mac) {
        return fail(format!("not a MAC address: {} (expected AA:BB:CC:00:00:01)", quoted(mac)));
    }
    Ok(mac.replace('-', ":").to_uppercase())
}

/// 192.168.0.1, 192.168.0.1:8080 or a full URL, to http://host[:port].
pub fn normalize_host(host: &str) -> Result<String> {
    let host = host.trim().trim_end_matches('/');
    if host.is_empty() {
        return fail("no router address: pass --host or set IPTIME_HOST");
    }
    let host = if host.contains("://") { host.to_owned() } else { format!("http://{host}") };
    Ok(host.strip_suffix("/ui").map(str::to_owned).unwrap_or(host))
}

/// The reason names the part that is wrong.
pub fn ipv4(text: &str) -> Result<String> {
    if text.contains('/') {
        return fail(format!("Unexpected '/' in {}", quoted(text)));
    }
    let octets: Vec<&str> = text.split('.').collect();
    if octets.len() != 4 {
        return fail(format!("Expected 4 octets in {}", quoted(text)));
    }
    for octet in octets {
        let reason = if octet.is_empty() {
            "Empty octet not permitted".to_owned()
        } else if !octet.bytes().all(|b| b.is_ascii_digit()) {
            format!("Only decimal digits permitted in {}", quoted(octet))
        } else if octet.len() > 3 {
            format!("At most 3 characters permitted in {}", quoted(octet))
        } else if octet.len() > 1 && octet.starts_with('0') {
            format!("Leading zeros are not permitted in {}", quoted(octet))
        } else if octet.parse::<u8>().is_err() {
            format!("Octet {octet} (> 255) not permitted")
        } else {
            continue;
        };
        return fail(format!("{reason} in {}", quoted(text)));
    }
    Ok(text.to_owned())
}

/// 8080 gives {"start": 8080}; 8000-8010 gives {"start": 8000, "end": 8010}.
pub fn parse_ports(text: &str) -> Result<Value> {
    let form = Regex::new(r"^\s*([0-9]{1,5})(?:\s*-\s*([0-9]{1,5}))?\s*$").unwrap();
    let Some(found) = form.captures(text) else {
        return fail(format!("not a port or port range: {}", quoted(text)));
    };
    let number = |i| found.get(i).map(|m: regex_lite::Match| m.as_str().parse::<u32>().unwrap());
    let (start, end) = (number(1).unwrap(), number(2));
    if end.is_some_and(|end| end < start) {
        return fail(format!("port range ends before it starts: {}", quoted(text)));
    }
    if [Some(start), end].into_iter().flatten().any(|p| !(1..=65535).contains(&p)) {
        return fail(format!("port out of range 1-65535: {}", quoted(text)));
    }
    Ok(match end {
        Some(end) => json!({"start": start, "end": end}),
        None => json!({"start": start}),
    })
}

/// A port object as text: 8080 or 8000-8010.
pub fn span(ports: &Value) -> String {
    if !truthy(ports) {
        return String::new();
    }
    let (start, end) = (&ports["start"], &ports["end"]);
    if end.is_null() || end == start { shown(start) } else { format!("{}-{}", shown(start), shown(end)) }
}

pub fn version_key(text: &str) -> Vec<u64> {
    text.split(['.', '-']).map(|part| part.parse().unwrap_or(0)).collect()
}

/// Replace every password (the router returns Wi-Fi keys in clear).
pub fn mask(value: &Value) -> Value {
    match value {
        Value::Object(o) => {
            let hide = |k: &String, v: &Value| if k == "password" && truthy(v) { json!("********") } else { mask(v) };
            Value::Object(o.iter().map(|(k, v)| (k.clone(), hide(k, v))).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(mask).collect()),
        other => other.clone(),
    }
}

/// The items of a list answer; nothing when it is empty or null.
fn items(value: Value) -> Vec<Value> {
    if let Value::Array(items) = value { items } else { Vec::new() }
}

/// A text field of a row that must be there.
pub fn text_of(row: &Value, key: &str) -> Result<String> {
    match row[key].as_str() {
        Some(text) => Ok(text.to_owned()),
        None => fail(format!("the router's answer has a row without {}", quoted(key))),
    }
}

/// A field, or this value when the router left it out.
fn get(row: &Value, key: &str, default: Value) -> Value {
    row.get(key).cloned().unwrap_or(default)
}

/// One device the router sees (wired or Wi-Fi). Unknown values are null.
#[derive(Default)]
pub struct Station {
    pub mac: String,
    pub ip: Value,
    pub name: Value,
    pub link: Value,
    pub place: Value,
    pub rssi: Value,
    pub speeds: [Value; 4],
    pub addressing: Value,
    pub lease_remaining: Value,
    pub reserved: Value,
}

impl Station {
    pub fn json(&self) -> Value {
        let [down_mbps, up_mbps, down_bytes, up_bytes] = &self.speeds;
        json!({"mac": self.mac, "ip": self.ip, "name": self.name, "link": self.link, "where": self.place, "rssi": self.rssi,
               "down_mbps": down_mbps, "up_mbps": up_mbps, "down_bytes": down_bytes, "up_bytes": up_bytes,
               "addressing": self.addressing, "lease_remaining": self.lease_remaining, "reserved": self.reserved})
    }
}

/// A DHCP lease or reservation.
#[derive(Clone)]
pub struct Address {
    pub mac: String,
    pub ip: Value,
    pub name: Value,
    pub remaining: Value,
}

/// The last page of a request, after redirects.
pub struct Page {
    pub response: Response<Body>,
    pub url: String,
}

/// One router. Logs in on the first call; that may end an admin session open in a browser.
/// With dry_run every call that is not a read returns the request instead of sending it.
pub struct Router {
    pub base: String,
    pub user: String,
    pub password: String,
    pub dry_run: bool,
    pub logged_in: bool,
    pub classic: Option<Classic>,
    detected: bool,
    cookies: BTreeMap<String, String>,
    agent: Agent,
}

fn origin(url: &str) -> (String, String, String) {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let scheme = scheme.to_lowercase();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default().rsplit('@').next().unwrap_or_default().to_lowercase();
    let port = if scheme == "https" { "443" } else { "80" };
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (scheme, host.to_owned(), port.to_owned()),
        _ => (scheme, authority, port.to_owned()),
    }
}

fn join(url: &str, location: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    if location.contains("://") {
        location.to_owned()
    } else if location.starts_with("//") {
        format!("{scheme}:{location}")
    } else if location.starts_with('/') {
        format!("{scheme}://{}{location}", path.split('/').next().unwrap_or_default())
    } else {
        format!("{scheme}://{}/{location}", path.rsplit_once('/').map_or(path, |(folder, _)| folder))
    }
}

fn dropped(reason: impl std::fmt::Display) -> Error {
    Error::new(Kind::Connect, format!("the router dropped the connection mid-answer: {reason}"))
}

/// Read the body up to the limit; a cut-off body is a connection error, not an answer.
pub fn read_body(response: &mut Response<Body>, limit: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    response.body_mut().as_reader().take(limit).read_to_end(&mut out).map_err(|e| dropped(os_text(&e)))?;
    Ok(out)
}

impl Router {
    pub fn new(host: &str, user: &str, password: &str, timeout: f64, verify_tls: bool, dry_run: bool) -> Result<Self> {
        let timeout = Some(Duration::try_from_secs_f64(timeout).unwrap_or(Duration::MAX));
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).disable_verification(!verify_tls).build();
        let config = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .max_idle_connections(0)
            .timeout_connect(timeout)
            .timeout_per_read(timeout)
            .timeout_per_write(timeout)
            .tls_config(tls)
            .user_agent(concat!("iptime-cli/", env!("CARGO_PKG_VERSION")))
            .build();
        Ok(Self {
            base: normalize_host(host)?,
            user: user.to_owned(),
            password: password.to_owned(),
            dry_run,
            logged_in: false,
            classic: None,
            detected: false,
            cookies: BTreeMap::new(),
            agent: config.into(),
        })
    }

    /// Log out (best effort).
    pub fn close(&mut self) {
        if self.logged_in {
            let _ = if self.classic.is_some() {
                self.classic_logout()
            } else {
                self.post(&json!({"method": "session/logout"})).map(drop)
            };
            self.logged_in = false;
        }
    }

    /// Send one request and follow its redirects. Extra headers and the body stay with the first address;
    /// "pinned" refuses a redirect to another origin.
    pub fn open(
        &mut self,
        url: &str,
        mut body: Option<(&str, String)>,
        mut headers: Vec<(&str, String)>,
        pinned: bool,
    ) -> Result<Page> {
        let mut url = url.to_owned();
        for hop in 0.. {
            let ours = origin(&url).1 == origin(&self.base).1;
            if ours && !self.cookies.is_empty() {
                let cookies: Vec<_> = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
                headers.push(("Cookie", cookies.join("; ")));
            }
            headers.push(("Connection", "close".into()));
            let sent = match &body {
                Some((kind, text)) => {
                    let request =
                        headers.iter().fold(self.agent.post(&url).header("Content-Type", *kind), |r, (k, v)| r.header(*k, v));
                    request.send(text)
                }
                None => headers.iter().fold(self.agent.get(&url), |r, (k, v)| r.header(*k, v)).call(),
            };
            let response = sent.map_err(|error| {
                let reason = match error {
                    ureq::Error::Io(e) if e.kind() == ErrorKind::UnexpectedEof => {
                        "Remote end closed connection without response".into()
                    }
                    ureq::Error::Io(e) => os_text(&e),
                    ureq::Error::Timeout(_) => "timed out".into(),
                    other => other.to_string(),
                };
                Error::new(Kind::Connect, format!("cannot reach {}: {reason}", self.base))
            })?;
            for line in response.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok()).filter(|_| ours) {
                if let Some((name, value)) = line.split(';').next().and_then(|pair| pair.split_once('=')) {
                    self.cookies.insert(name.trim().to_owned(), value.trim().to_owned());
                }
            }
            let follow = match response.status().as_u16() {
                301..=303 => true,
                307 | 308 => body.is_none(),
                _ => false,
            };
            let location = response.headers().get("location").and_then(|v| v.to_str().ok()).filter(|_| follow && hop < 10);
            let Some(location) = location else { return Ok(Page { response, url }) };
            let next = join(&url, location);
            if pinned && origin(&next) != origin(&url) {
                return Err(Error::new(Kind::OldUi, "classic UI redirected to another origin; use the router's final address"));
            }
            (url, body, headers) = (next, None, Vec::new());
        }
        unreachable!("the redirect limit returns")
    }

    fn post(&mut self, body: &Value) -> Result<Value> {
        let headers = vec![
            ("Cache-Control", "no-store".to_owned()),
            ("Origin", self.base.clone()),
            ("Referer", format!("{}/ui/", self.base)),
        ];
        let body = Some(("application/json; charset=utf-8", json_ascii(body)));
        let mut page = self.open(&format!("{}/cgi/service.cgi", self.base), body, headers, false)?;
        let raw = read_body(&mut page.response, u64::MAX)?;
        match serde_json::from_slice(&raw) {
            Ok(data @ Value::Object(_)) => Ok(data),
            Ok(_) => fail(format!(
                "unexpected answer from the router: b{}",
                quoted(&String::from_utf8_lossy(&raw[..raw.len().min(80)]))
            )),
            Err(_) => fail(format!("/cgi/service.cgi did not answer JSON (HTTP {})", page.response.status().as_u16())),
        }
    }

    /// Prefer the Flutter UI. Select classic only after a positive login-page match.
    fn connect(&mut self) -> Result<()> {
        if self.detected {
            return Ok(());
        }
        let mut page = self.open(&format!("{}/ui/", self.base), None, Vec::new(), false)?;
        let text = String::from_utf8_lossy(&read_body(&mut page.response, 65536)?).into_owned();
        let status = page.response.status().as_u16();
        if status != 200 || !Regex::new(r"(?i)\bflutter(?:_bootstrap)?\.js\b").unwrap().is_match(&text) {
            self.classic = self.detect_classic()?;
            if self.classic.is_none() {
                return Err(Error::new(
                    Kind::OldUi,
                    format!("unrecognized ipTIME admin UI at {} (/ui/ HTTP {status})", self.base),
                ));
            }
        }
        self.detected = true;
        Ok(())
    }

    pub fn is_classic(&mut self) -> Result<bool> {
        self.connect()?;
        Ok(self.classic.is_some())
    }

    pub fn login(&mut self) -> Result<()> {
        if self.logged_in {
            return Ok(());
        }
        let refuse = |text: String| Err(Error::new(Kind::Login, text));
        if self.password.is_empty() {
            return refuse("no password given".into());
        }
        if self.is_classic()? {
            self.classic_login()?;
            self.logged_in = true;
            return Ok(());
        }
        let data = self.post(&json!({"method": "session/login", "params": {"id": self.user, "pw": self.password}}))?;
        if data["result"] == "done" {
            self.logged_in = true;
            return Ok(());
        }
        let text = json(&data);
        let low = text.to_lowercase();
        if low.contains("captcha") {
            return refuse(format!("the router asks for a captcha before the next login: {text}"));
        }
        if ["lock", "block", "too many", "wait"].iter().any(|word| low.contains(word)) {
            return refuse(format!("the router blocks logins for now: {text}"));
        }
        let hint = if data["error"]["code"] == -31996 { " (wrong user or password?)" } else { "" };
        // The default ID is "admin"; many routers have their own, and the answer does not say which was wrong.
        let user = quoted(&self.user);
        refuse(format!("login failed{hint}: {text} (logged in as {user}; set another ID with --user or IPTIME_USER)"))
    }

    /// Send one call and return the whole answer ({"result": ..., "error": ...}).
    pub fn call_raw(&mut self, method: &str, params: &Value) -> Result<Value> {
        let mut body = json!({"method": method});
        if !params.is_null() {
            body["params"] = params.clone();
        }
        let old = |text: String| Err(Error::new(Kind::OldUi, text));
        if self.dry_run && changes(method, params) {
            if self.classic.is_some() {
                return old(format!("{method}: writes are not supported on the experimental classic UI"));
            }
            return Ok(json!({"dry_run": true, "would_send": {"POST": format!("{}/cgi/service.cgi", self.base), "body": body}}));
        }
        if self.classic.is_some() || (!self.logged_in && self.is_classic()?) {
            return old(format!("{method}: raw service calls and writes require the new admin UI"));
        }
        self.login()?;
        let data = self.post(&body)?;
        if data["error"]["message"] != "Unauthenticated" || method == "session/login" {
            return Ok(data);
        }
        (self.logged_in, self.detected) = (false, false);
        if self.is_classic()? {
            return old("admin interface changed; not replaying the service call".into());
        }
        self.login()?; // session expired: log in once more and retry
        self.post(&body)
    }

    /// Send one call and return its result; an error object becomes an Api error.
    pub fn call(&mut self, method: &str, params: impl Into<Value>) -> Result<Value> {
        let mut data = self.call_raw(method, &params.into())?;
        if truthy(&data["dry_run"]) {
            return Ok(data);
        }
        check(method, &data)?;
        Ok(data["result"].take())
    }

    /// A read whose error answer counts as no data.
    pub fn try_call(&mut self, method: &str, params: impl Into<Value>) -> Result<Value> {
        match self.call(method, params) {
            Err(error) if error.kind == Kind::Api => Ok(Value::Null),
            other => other,
        }
    }

    fn object(&mut self, method: &str) -> Result<Map<String, Value>> {
        match self.call(method, ())? {
            Value::Object(object) => Ok(object),
            _ => fail(format!("{method}: unexpected answer from the router")),
        }
    }

    // -- reads --
    pub fn product(&mut self) -> Result<Value> {
        if self.is_classic()? { self.classic_product() } else { self.call("product/info", ()) }
    }

    pub fn firmware(&mut self) -> Result<Value> {
        if self.is_classic()? {
            return self.classic_firmware();
        }
        let mut info = self.object("firmware/info")?;
        let latest = self.try_call("firmware/version/latest", ())?;
        let running = info.get("version").map_or("0".into(), shown);
        let newer = truthy(&latest) && version_key(&shown(&latest)) > version_key(&running);
        info.insert("latest".into(), latest);
        info.insert("update_available".into(), newer.into());
        Ok(info.into())
    }

    pub fn system(&mut self) -> Result<Value> {
        if self.is_classic()? { self.classic_system() } else { Ok(mask(&self.call("system/info", ())?)) }
    }

    pub fn wan(&mut self) -> Result<Value> {
        if self.is_classic()? {
            return self.classic_wan();
        }
        let mut info = self.object("network/interface/wan1/info")?;
        info.insert("dns".into(), self.try_call("network/dns/info", ())?);
        for port in items(self.try_call("port/link/status", ())?).iter().filter(|p| p["type"] == "wan") {
            info.insert("link_speed".into(), port["link"].clone());
        }
        for port in items(self.try_call("port/stat/get", ())?).iter().filter(|p| p["type"] == "wan") {
            info.insert("rx_bytes".into(), port["rx"]["byte"].clone());
            info.insert("tx_bytes".into(), port["tx"]["byte"].clone());
        }
        Ok(info.into())
    }

    pub fn lan(&mut self) -> Result<Value> {
        if self.is_classic()? {
            return self.classic_lan();
        }
        let mut info = self.object("network/interface/lan/info")?;
        info.insert("dhcp".into(), self.try_call("dhcpd/config/get", "lan")?);
        Ok(info.into())
    }

    fn addresses(&mut self, method: &str) -> Result<Vec<Address>> {
        let row = |x: &Value| {
            let mac = text_of(x, "mac")?.to_uppercase();
            Ok(Address {
                mac,
                ip: get(x, "ip", "".into()),
                name: get(x, "desc", "".into()),
                remaining: get(x, "remaining", 0.into()),
            })
        };
        items(self.call(method, "lan")?).iter().map(row).collect()
    }

    pub fn leases(&mut self) -> Result<Vec<Address>> {
        self.addresses("dhcpd/lease/show")
    }

    pub fn reservations(&mut self) -> Result<Vec<Address>> {
        if self.is_classic()? { self.classic_reservations() } else { self.addresses("dhcpd/reservedaddr/show") }
    }

    /// All devices the router sees, with lease details where available.
    pub fn stations(&mut self) -> Result<Vec<Station>> {
        if self.is_classic()? {
            return self.classic_stations();
        }
        let (leases, reserved) = (self.leases()?, self.reservations()?);
        let row = |item: &Value| {
            let (info, connection) = (&item["info"], &item["connection"]);
            let mac = text_of(item, "mac")?.to_uppercase();
            let link = get(connection, "type", "".into());
            let detail = &connection[link.as_str().unwrap_or_default()];
            let lease = leases.iter().rev().find(|x| x.mac == mac);
            let name = get(info, "name", "".into());
            Ok(Station {
                ip: get(info, "ip", "".into()),
                name: lease.map_or(&name, |lease| or(&name, &lease.name)).clone(),
                place: or(or(&detail["bss"], &detail["port"]), &"".into()).clone(),
                rssi: detail["rssi"].clone(),
                speeds: ["down_speed", "up_speed", "down_bytes", "up_bytes"].map(|key| detail[key].clone()),
                addressing: get(info, "type", "".into()),
                lease_remaining: lease.map_or(Value::Null, |x| x.remaining.clone()),
                reserved: reserved.iter().any(|x| x.mac == mac).into(),
                link,
                mac,
            })
        };
        items(self.call("network/interface/lan/stations", ())?).iter().map(row).collect()
    }

    /// One row per SSID, with band and running state.
    pub fn wifi(&mut self, secrets: bool) -> Result<Vec<Value>> {
        if self.is_classic()? {
            return self.classic_wifi(secrets);
        }
        let bands = items(self.call("wireless/band/show", ())?);
        let band_info = items(self.call("wireless/band/info", ())?);
        let running = items(self.call("wireless/bss/info", ())?);
        let stations = self.stations()?;
        let find = |rows: &[Value], key: &str, id: &str| rows.iter().rev().find(|x| x[key] == id).cloned().unwrap_or_default();
        let row = |bss: &Value| {
            let id = text_of(bss, "bss")?;
            let band = id.split('.').next().unwrap_or_default();
            let set = find(&bands, "band", band);
            let clients = stations.iter().filter(|s| s.link == "wireless" && s.place == id.as_str()).count();
            let mut out = json!({
                "bss": id, "band": band, "ssid": get(bss, "ssid", "".into()), "enabled": bss["enable"],
                "running": find(&running, "bss", &id)["run"], "hidden": bss["hide"], "security": get(bss, "authenc", "".into()),
                "channel": or(&find(&band_info, "band", band)["channel"], &set["channel"]),
                "width": set["width"], "mode": set["mode"], "clients": clients});
            if secrets {
                out["password"] = get(bss, "password", "".into());
            }
            Ok(out)
        };
        items(self.call("wireless/bss/show", ())?).iter().map(row).collect()
    }

    /// Rules as the router stores them: name, protocol, target, src (external), dst (internal), active, fixed.
    pub fn port_forwards(&mut self, kind: &str) -> Result<Vec<Value>> {
        if self.is_classic()? {
            return self.classic_port_forwards(kind);
        }
        let row = |x: &Value| {
            Ok(
                json!({"name": text_of(x, "name")?, "protocol": get(x, "protocol", "".into()), "target": get(x, "target", "".into()),
                      "src": get(x, "src", json!({})), "dst": get(x, "dst", json!({})),
                      "active": truthy(&get(x, "active", true.into())), "fixed": truthy(&x["fixed"])}),
            )
        };
        items(self.call("portforward/get", kind)?).iter().map(row).collect()
    }

    pub fn remote_admin(&mut self) -> Result<Value> {
        if self.is_classic()? { self.classic_remote_admin() } else { self.call("http/config", ()) }
    }

    // -- writes --
    /// Turning it off closes both the HTTP and the HTTPS admin page on the internet side.
    pub fn set_remote_admin(&mut self, on: bool, port: Option<i64>) -> Result<Value> {
        if self.is_classic()? {
            return Err(Error::new(Kind::OldUi, "remote-admin changes are not supported on the experimental classic UI"));
        }
        let current = self.remote_admin()?;
        let port = port.filter(|p| *p != 0).or(current["remotehttp_port"].as_i64().filter(|p| *p != 0)).unwrap_or(8080);
        let mut params = json!({"remotehttp_flag": on, "remotehttp_port": port, "commit": true});
        if !on {
            params["remotehttps_flag"] = false.into();
        }
        self.call("http/config", params)
    }

    /// The two calls the admin page's "upgrade now" makes; then wait through the reboot until the version changes.
    pub fn upgrade_firmware(&mut self, limit: f64, poll: f64, say: &mut dyn FnMut(&str)) -> Result<Value> {
        let before = self.firmware()?;
        let (old, latest) = (shown(&before["version"]), &before["latest"]);
        if before["update_available"] != true {
            return Ok(json!({"upgraded": false, "reason": "already up to date", "from": old, "latest": latest}));
        }
        let calls = UPGRADE.map(|(method, params)| (method, serde_json::from_str::<Value>(params).unwrap()));
        if self.dry_run {
            let sent: Result<Vec<_>> = calls.iter().map(|(m, p)| Ok(self.call_raw(m, p)?["would_send"].take())).collect();
            return Ok(json!({"dry_run": true, "upgraded": false, "from": old, "latest": latest, "would_send": sent?}));
        }
        let started = Instant::now();
        for (method, params) in calls {
            self.call(method, params)?;
        }
        say(&format!("upgrade requested: {old} -> {}", shown(latest)));
        let (mut active, mut last) = (false, Value::Null);
        loop {
            if started.elapsed().as_secs_f64() > limit {
                let limit = limit as i64;
                return fail(format!(
                    "gave up after {limit}s waiting for the router (still on {old}?); it may still be rebooting"
                ));
            }
            match self.call("firmware/upgrade/status", ()) {
                // A refused login stops at once instead of repeating logins until the timeout.
                Err(error) if error.kind == Kind::Login => return Err(error),
                Err(_) => {
                    (self.logged_in, self.detected) = (false, false);
                    if last != "unreachable" {
                        say("router is rebooting (unreachable)");
                    }
                    (last, active) = ("unreachable".into(), true);
                }
                Ok(status) if truthy(&status) => {
                    let stage = &status["stage"];
                    if stage == "failed" {
                        let reason = shown(or(&status["failed"], &"unknown reason".into()));
                        return fail(format!("the router reports the upgrade failed: {reason}"));
                    }
                    if *stage != last {
                        say(&format!("stage: {}", shown(stage)));
                        last = stage.clone();
                    }
                    active |= stage != "idle" && !stage.is_null();
                    if active && (stage == "idle" || stage == "succeeded") {
                        let now = self.call("firmware/info", ()).map_or(old.clone(), |info| shown(&info["version"]));
                        if now != old {
                            let seconds = started.elapsed().as_secs();
                            return Ok(json!({"upgraded": true, "from": old, "to": now, "latest": latest, "seconds": seconds}));
                        }
                    } else if stage == "idle" && started.elapsed().as_secs() > 180 {
                        return fail("the router never started the upgrade (stage stayed idle)");
                    }
                }
                Ok(_) => {}
            }
            std::thread::sleep(Duration::try_from_secs_f64(poll).unwrap_or(Duration::MAX));
        }
    }
}

/// An error object in an answer, as an error.
pub fn check(method: &str, data: &Value) -> Result<()> {
    let error = &data["error"];
    if !truthy(error) {
        return Ok(());
    }
    let message = error.get("message").map_or("error".into(), shown);
    Err(Error::new(Kind::Api, format!("{method}: {message} (code {})", shown(&error["code"]))))
}

/// An IPv4 address the router reported, in its usual form.
pub fn usable_ip(value: &Value) -> Option<String> {
    value.as_str()?.parse::<Ipv4Addr>().ok().map(|ip| ip.to_string())
}
