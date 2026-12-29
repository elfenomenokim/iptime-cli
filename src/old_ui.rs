//! Experimental, read-only adapter for the classic ipTIME admin UI.
use crate::client::{Address, Router, Station, normalize_mac, read_body};
use crate::error::{Error, Kind, Result};
use crate::text::{quoted, shown, truthy};
use regex_lite::{Captures, Regex};
use serde_json::{Value, json};

const LOGIN: &str = "/sess-bin/login_session.cgi";
const LOGIN_POST: &str = "/sess-bin/login_handler.cgi";
const ENTRY: &str = r#"(?i)(?:url\s*=\s*['"]?/?login/login\.cgi\b|/sess-bin/login(?:_session)?\.cgi\b)"#;
const SESSION: &str = r#"\bsetCookie\(\s*['"]([A-Za-z0-9._~=-]{1,256})['"]\s*\)\s*;"#;
const LIMIT: u64 = 2 * 1024 * 1024;

type Fields = Vec<(String, String)>;

#[derive(Default)]
pub struct Classic {
    fields: Fields,
    session: String,
}

fn old<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::new(Kind::OldUi, text))
}

fn refused<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::new(Kind::Login, text))
}

fn matches(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).unwrap().is_match(text)
}

/// The named inputs of the form that posts to the login handler.
fn login_fields(page: &str) -> Fields {
    let page = Regex::new(r"(?is)<!--.*?-->|<script\b.*?</script>").unwrap().replace_all(page, "");
    let tags = Regex::new(r#"(?is)<(/?)(form|input)\b((?:[^>"']|"[^"]*"|'[^']*')*)>"#).unwrap();
    let attributes = Regex::new(r#"([^\s=/>"']+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]*)))?"#).unwrap();
    let (mut inside, mut fields) = (false, Fields::new());
    for tag in tags.captures_iter(&page) {
        let value = |a: &Captures| (2..5).find_map(|i| a.get(i)).map_or("", |m| m.as_str()).to_owned();
        let found: Fields = attributes.captures_iter(&tag[3]).map(|a| (a[1].to_lowercase(), unescape(&value(&a)))).collect();
        let attribute = |name: &str| field(&found, name).unwrap_or_default();
        if tag[2].eq_ignore_ascii_case("form") {
            inside = tag[1].is_empty() && attribute("action") == LOGIN_POST && attribute("method").eq_ignore_ascii_case("post");
        } else if inside && !attribute("name").is_empty() {
            fields.push((attribute("name").to_owned(), attribute("value").to_owned()));
        }
    }
    fields
}

fn field<'a>(fields: &'a Fields, name: &str) -> Option<&'a str> {
    fields.iter().rev().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

fn unescape(text: &str) -> String {
    html_escape::decode_html_entities(text).into_owned()
}

fn text(value: &Value) -> String {
    value.as_str().map(unescape).unwrap_or_default()
}

fn flag(value: &Value) -> Option<bool> {
    match shown(value).as_str() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn number(value: &Value) -> Option<u64> {
    let text = shown(value);
    if matches("^[0-9]{1,10}$", &text) { text.parse().ok() } else { None }
}

fn object<'a>(data: &'a Value, key: &str) -> Result<&'a Value> {
    if data[key].is_object() { Ok(&data[key]) } else { old(format!("classic UI: missing or invalid {key} object")) }
}

/// The vendor page drops the last, empty object of several lists.
fn rows<'a>(data: &'a Value, key: &str) -> Result<Vec<&'a Value>> {
    match data[key].as_array() {
        Some(rows) if rows.iter().all(Value::is_object) => {
            Ok(rows.iter().filter(|row| row.as_object().unwrap().keys().any(|k| !k.is_empty())).collect())
        }
        _ => old(format!("classic UI: missing or invalid {key} list")),
    }
}

fn ports(start: &Value, end: &Value) -> Value {
    match (number(start), number(end)) {
        (Some(first @ 1..=65535), Some(last)) if first < last && last <= 65535 => json!({"start": first, "end": last}),
        (Some(first @ 1..=65535), _) => json!({"start": first}),
        _ => json!({}),
    }
}

fn form_text(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn urlencode(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", form_text(k), form_text(v))).collect::<Vec<_>>().join("&")
}

impl Router {
    pub fn detect_classic(&mut self) -> Result<Option<Classic>> {
        let (status, url, page) = self.classic_page("/", None)?;
        let path = url.split_once("://").map_or("", |(_, rest)| rest.find('/').map_or("", |i| &rest[i..]));
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let known =
            matches(ENTRY, &page) || matches(ENTRY, path) || path == "/login/login.cgi" || !login_fields(&page).is_empty();
        if status != 200 || !known {
            return Ok(None);
        }
        let (status, _, page) = self.classic_page(LOGIN, None)?;
        let fields = login_fields(&page);
        let complete = ["username", "passwd", "captcha_on"].iter().all(|name| field(&fields, name).is_some());
        Ok((status == 200 && complete).then_some(Classic { fields, session: String::new() }))
    }

    fn classic_page(&mut self, path: &str, form: Option<String>) -> Result<(u16, String, String)> {
        let mut headers = Vec::new();
        if let Some(session) = self.classic.as_ref().map(|c| &c.session).filter(|s| !s.is_empty()) {
            headers.push(("Cookie", format!("efm_session_id={session}")));
        }
        if form.is_some() {
            headers.push(("Referer", format!("{}{LOGIN}", self.base)));
        }
        let body = form.map(|text| ("application/x-www-form-urlencoded", text));
        let mut page = self.open(&format!("{}{path}", self.base), body, headers, true)?;
        let raw = read_body(&mut page.response, LIMIT + 1)?;
        if raw.len() as u64 > LIMIT {
            return old("classic UI response exceeds 2 MiB");
        }
        let kind = page.response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_lowercase();
        let charset = kind.split("charset=").nth(1).map(|c| c.trim_matches(['"', ' ']).split(';').next().unwrap_or_default());
        let encoding = charset.and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes())).unwrap_or(encoding_rs::UTF_8);
        let text = match encoding.decode_without_bom_handling_and_without_replacement(&raw) {
            Some(text) => text.into_owned(),
            // Older firmware serves Korean text in CP949 without saying so.
            None => encoding_rs::EUC_KR.decode_without_bom_handling(&raw).0.into_owned(),
        };
        Ok((page.response.status().as_u16(), page.url, text))
    }

    pub fn classic_login(&mut self) -> Result<()> {
        // A second login on the same Router must read a fresh challenge.
        let mut fields = std::mem::take(&mut self.classic.as_mut().expect("classic UI").fields);
        if fields.is_empty() {
            let (status, _, page) = self.classic_page(LOGIN, None)?;
            if status != 200 {
                return refused(format!("classic login form returned HTTP {status}"));
            }
            fields = login_fields(&page);
        }
        if field(&fields, "captcha_on") == Some("1") {
            return refused("classic admin requests a CAPTCHA; use the router's browser login");
        }
        if field(&fields, "captcha_on") != Some("0") || field(&fields, "username").is_none() || field(&fields, "passwd").is_none()
        {
            return refused("unrecognized classic login form; no credentials sent");
        }
        let mut form = vec![("username", self.user.as_str()), ("passwd", &self.password), ("captcha_on", "0")];
        form.extend(["captcha_file", "captcha_code", "target"].iter().filter_map(|name| Some((*name, field(&fields, name)?))));
        let form = urlencode(&form);
        let (status, _, page) = self.classic_page(LOGIN_POST, Some(form))?;
        match Regex::new(SESSION).unwrap().captures(&page).filter(|_| status == 200) {
            Some(found) => self.classic.as_mut().expect("classic UI").session = found[1].to_owned(),
            None => return refused("classic login refused or did not issue a session; not retrying"),
        }
        Ok(())
    }

    pub fn classic_logout(&mut self) -> Result<()> {
        self.classic_page(&format!("{LOGIN}?logout=1"), None).map(drop)
    }

    fn iux(&mut self, tmenu: &str, smenu: &str, more: &[(&str, &str)]) -> Result<Value> {
        self.login()?;
        let query = urlencode(&[&[("tmenu", tmenu), ("smenu", smenu)], more].concat());
        let (status, _, page) = self.classic_page(&format!("/cgi/iux_get.cgi?{query}"), None)?;
        let expired = status == 200 && page.contains("session_timeout") && !page.trim_start().starts_with('{');
        if matches!(status, 401 | 403) || expired {
            self.classic.as_mut().expect("classic UI").session.clear();
            self.logged_in = false;
            return refused("classic UI session was refused or expired; not retrying");
        }
        match serde_json::from_str(&page) {
            Ok(data @ Value::Object(_)) if status == 200 && truthy(&data) => Ok(data),
            _ => old(format!("classic IUX read {tmenu}/{smenu} did not return a JSON object (HTTP {status})")),
        }
    }

    pub fn classic_product(&mut self) -> Result<Value> {
        let data = self.iux("firmware", "sysinfo", &[])?;
        let name = text(&data["productname"]);
        if name.is_empty() {
            return old("classic UI returned no product name");
        }
        Ok(json!({"name": name, "version": data["firmversion"]}))
    }

    pub fn classic_firmware(&mut self) -> Result<Value> {
        self.login()?;
        let (status, _, version) = self.classic_page("/version", None)?;
        if status != 200 || !matches(r"^[0-9]+(?:\.[0-9]+){1,3}$", version.trim()) {
            return old("classic UI did not return its running firmware version");
        }
        let (status, _, built) = self.classic_page("/build_date", None)?;
        let dated = status == 200 && matches(r"^[0-9]{4}[.-][0-9]{2}[.-][0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}$", built.trim());
        let date = if dated { built.trim().into() } else { Value::Null };
        Ok(json!({"version": version.trim(), "build_date": date, "latest": null, "update_available": false}))
    }

    pub fn classic_system(&mut self) -> Result<Value> {
        let data = self.iux("sysconf", "info", &[("act", "status")])?;
        let extra = object(&data, "extra")?;
        Ok(json!({"version": extra["version"], "uptime": number(&extra["time"])}))
    }

    pub fn classic_lan(&mut self) -> Result<Value> {
        let lan = self.iux("netinfo", "laninfo", &[("act", "config")])?;
        let row = object(&lan, "laninfo")?;
        let status = self.iux("sysconf", "info", &[("act", "status")])?;
        let pool = object(&status, "internal")?;
        Ok(json!({"ip": row["ip"], "mask": row["netmask"], "dhcp": {"min_ip": pool["sip"], "max_ip": pool["eip"]}}))
    }

    pub fn classic_wan(&mut self) -> Result<Value> {
        let data = self.iux("firmware", "sysinfo", &[])?;
        let rows = rows(&data, "connectinfo")?;
        let Some(row) = rows.iter().find(|row| row["wanname"] == "wan1").or(rows.first()) else {
            return old("classic UI returned no WAN interface");
        };
        let kind = if row["wantype"] == "dynamic" { json!("dhcp") } else { row["wantype"].clone() };
        let ip = if row["ipaddr"] == "NO IP" { Value::Null } else { row["ipaddr"].clone() };
        Ok(json!({"type": kind, "status": row["wanstatus"], "ip": ip}))
    }

    pub fn classic_stations(&mut self) -> Result<Vec<Station>> {
        let data = self.iux("netinfo", "laninfo", &[("act", "status")])?;
        let known = |row: &&Value| row["hwaddr"].is_string();
        let station = |row: &Value| {
            let link = match row["connect_type"].as_str() {
                Some("S_WIRELESS") => "wireless",
                Some("S_WIRE") => "wired",
                _ => "",
            };
            let addressing = flag(&row["dynamic"]).map_or("", |dynamic| if dynamic { "dhcp" } else { "static" });
            Ok(Station {
                mac: normalize_mac(row["hwaddr"].as_str().unwrap_or_default())?,
                ip: text(&row["ipaddr"]).into(),
                name: text(&row["hostname"]).into(),
                link: link.into(),
                place: "".into(),
                addressing: addressing.into(),
                ..Station::default()
            })
        };
        rows(&data, "addlist")?.into_iter().filter(known).map(station).collect()
    }

    pub fn classic_reservations(&mut self) -> Result<Vec<Address>> {
        let data = self.iux("netinfo", "dhcpd", &[("act", "data")])?;
        let known = |row: &&Value| row["hwaddr"].is_string();
        let address = |row: &Value| {
            let mac = normalize_mac(row["hwaddr"].as_str().unwrap_or_default())?;
            Ok(Address { mac, ip: text(&row["ipaddr"]).into(), name: text(&row["hostname"]).into(), remaining: Value::Null })
        };
        rows(&data, "dellease")?.into_iter().filter(known).map(address).collect()
    }

    pub fn classic_wifi(&mut self, secrets: bool) -> Result<Vec<Value>> {
        let data = self.iux("sysconf", "info", &[("act", "status")])?;
        let row = |(i, item): (usize, &Value)| {
            let mode = text(&item["mode"]);
            let band = match text(&item["mhzstr"]).as_str() {
                "2.4 GHz" => "2g",
                "5 GHz" => "5g",
                _ => "",
            };
            let running = if mode.contains("D_STARTED_STATUS") {
                Some(true)
            } else {
                (mode.contains("D_STOPPED_STATUS") || mode.contains("D_WIFI_STOPPED_BY_SCHEDULER")).then_some(false)
            };
            let security = if mode.contains("D_SYSTEM_INFO_WIRELESS_ENC_DISABLE") {
                "open"
            } else if mode.contains("D_SYSTEM_INFO_WIRELESS_ENC_ENABLE") {
                "encrypted"
            } else {
                ""
            };
            let id = format!("{}.{}", if band.is_empty() { "radio" } else { band }, i + 1);
            let mut row = json!({"bss": id, "ssid": text(&item["ssid"]), "band": band, "security": security, "running": running,
                                 "enabled": null, "hidden": null, "channel": null, "width": null, "mode": null, "clients": null});
            if secrets {
                row["password"] = text(&item["wpapsk"]).into();
            }
            row
        };
        Ok(rows(&data, "wireless")?.into_iter().enumerate().map(row).collect())
    }

    pub fn classic_port_forwards(&mut self, kind: &str) -> Result<Vec<Value>> {
        let (category, key) = match kind {
            "user" => ("portforward", "pf_rules"),
            "upnp" => ("upnp", "upnp_rules"),
            _ => return old(format!("classic UI: unsupported port-forward category {}", quoted(kind))),
        };
        let data = self.iux("natrouterconf", "portforward", &[("act", "config"), ("category", category)])?;
        let rule = |row: &Value| {
            let src = ports(&row["extsport"], &row["exteport"]);
            let dst = ports(&row["intsport"], &row["inteport"]);
            json!({"name": text(&row["name"]), "protocol": text(&row["protocol"]), "target": text(&row["ip"]),
                   "dst": if truthy(&dst) { &dst } else { &src }, "src": src,
                   "active": flag(&row["disabled"]) != Some(true), "fixed": flag(&row["fixed"]) == Some(true)})
        };
        Ok(rows(&data, key)?.into_iter().filter(|row| truthy(&row["name"])).map(rule).collect())
    }

    pub fn classic_remote_admin(&mut self) -> Result<Value> {
        let data = self.iux("firewallconf", "accesslist", &[("act", "config")])?;
        let row = object(&data, "remote")?;
        Ok(json!({"remotehttp_flag": flag(&row["remoteflag"]), "remotehttp_port": number(&row["remoteport"])}))
    }
}
