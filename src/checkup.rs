//! Read-only safety checks based on fields reported by the router.
use crate::client::{Router, version_key};
use crate::error::Result;
use crate::text::truthy;
use regex_lite::Regex;
use serde_json::{Value, json};

/// Both sides of a forward count: a random WAN port can still expose SMB or RDP.
const RISKY_PORTS: [i64; 15] = [21, 22, 23, 135, 137, 138, 139, 445, 1433, 3306, 3389, 5432, 5900, 6379, 27017];
const WEAK_WIFI: [&str; 10] =
    ["open", "none", "wep", "wpa", "wpapsk", "wpa_psk", "wpapsk_tkip", "wpa2psk_tkip", "wpapsk_tkip_aes", "wpa2psk_tkip_aes"];
const UPNP_FIX: &str = "iptime call upnp/config false --write --dry-run";
const LABELS: [(&str, &str); 8] = [
    ("admin-password", "관리자 계정 초기 설정"),
    ("remote-admin", "원격 관리"),
    ("firmware", "펌웨어"),
    ("port-forwards-user", "수동 포트포워딩"),
    ("port-forwards-upnp", "자동 포트포워딩"),
    ("wps", "WPS"),
    ("wifi-encryption", "와이파이 암호화"),
    ("upnp", "UPnP"),
];

/// How a finding is fixed: a command to preview, or words for the admin page in English and Korean.
enum Fix {
    Command(String),
    Manual(&'static str, &'static str),
}

struct Report {
    korean: bool,
    findings: Vec<Value>,
    unavailable: Vec<Value>,
}

impl Report {
    fn issue(&mut self, check: &str, severity: &str, en: &str, ko: &str, fix: Fix) {
        let (command, manual) = match fix {
            Fix::Command(command) => (Some(command), None),
            Fix::Manual(en, ko) => (None, Some(if self.korean { ko } else { en })),
        };
        self.findings.push(json!({"check": check, "severity": severity, "message": if self.korean { ko } else { en },
                                  "fix_command": command, "manual_fix": manual}));
    }

    fn unknown(&mut self, check: &str) {
        self.unavailable.push(check.into());
    }
}

fn shell_word(text: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if !text.is_empty() && text.chars().all(safe) { text.to_owned() } else { format!("'{}'", text.replace('\'', r#"'"'"'"#)) }
}

/// Sensitive ports inside the active rule's external or internal range.
fn exposed(rule: &Value) -> String {
    let covers = |port: i64, side: &Value| {
        let start = side["start"].as_i64();
        let end = if side.get("end").is_some() { side["end"].as_i64() } else { start };
        start.zip(end).is_some_and(|(start, end)| 1 <= start && start <= port && port <= end && end <= 65535)
    };
    let found = RISKY_PORTS.iter().filter(|p| covers(**p, &rule["src"]) || covers(**p, &rule["dst"]));
    found.map(i64::to_string).collect::<Vec<_>>().join(", ")
}

pub fn findings(router: &mut Router) -> Result<(Value, bool)> {
    let korean = std::env::var("LANG").unwrap_or_default().to_lowercase().starts_with("ko");
    let mut report = Report { korean, findings: Vec::new(), unavailable: Vec::new() };

    match router.try_call("admin/changed", ())? {
        Value::Bool(true) => {}
        Value::Bool(false) => report.issue(
            "admin-password",
            "high",
            "The router reports that its administrator account has not been changed.",
            "관리자 계정이 초기 설정 그대로입니다.",
            Fix::Manual(
                "Change the admin credentials in the router's admin page.",
                "공유기 관리 화면에서 관리자 계정 정보를 바꾸세요.",
            ),
        ),
        _ => report.unknown("admin-password"),
    }

    let remote = router.try_call("http/config", ())?;
    let flags = [&remote["remotehttp_flag"], &remote["remotehttps_flag"]];
    if flags.iter().any(|flag| **flag == true) {
        report.issue(
            "remote-admin",
            "high",
            "Internet access to the admin page is enabled.",
            "인터넷에서 공유기 관리 화면에 접속할 수 있도록 설정되어 있습니다.",
            Fix::Command("iptime remote-admin off --dry-run".into()),
        );
    }
    if !flags.iter().all(|flag| flag.is_boolean()) {
        report.unknown("remote-admin");
    }

    let (running, latest) = (router.try_call("firmware/info", ())?, router.try_call("firmware/version/latest", ())?);
    let version = Regex::new(r"^[0-9]+(?:[.\-][0-9]+)+$").unwrap();
    match (running["version"].as_str().filter(|v| version.is_match(v)), latest.as_str().filter(|v| version.is_match(v))) {
        (Some(running), Some(latest)) if version_key(latest) > version_key(running) => report.issue(
            "firmware",
            "medium",
            &format!("A firmware update is available ({running} → {latest})."),
            &format!("새 펌웨어가 있습니다 ({running} → {latest})."),
            Fix::Command("iptime firmware upgrade --dry-run".into()),
        ),
        (Some(_), Some(_)) => {}
        _ => report.unknown("firmware"),
    }

    for source in ["user", "upnp"] {
        let data = router.try_call("portforward/get", source)?;
        if !data.as_array().is_some_and(|rows| rows.iter().all(Value::is_object)) {
            report.unknown(&format!("port-forwards-{source}"));
        }
        for row in data.as_array().into_iter().flatten().filter(|row| row["active"] == true) {
            let ports = exposed(row);
            if ports.is_empty() {
                continue;
            }
            let fix = match row["name"].as_str() {
                _ if source == "upnp" => Fix::Command(UPNP_FIX.into()),
                Some(name) if row["fixed"] != true => Fix::Command(format!("iptime port rm --dry-run -- {}", shell_word(name))),
                _ => Fix::Manual("Review the rule in the router's admin page.", "공유기 관리 화면에서 해당 규칙을 확인하세요."),
            };
            report.issue(
                "port-forward",
                "high",
                &format!("An active {source} forward exposes a sensitive service port ({ports})."),
                &format!("활성 포트포워딩({source})이 민감한 서비스 포트({ports})를 노출합니다."),
                fix,
            );
        }
    }

    let wps = router.try_call("wireless/wps/info", ())?;
    let known = |row: &Value| row["status"].as_str().is_some_and(|s| ["run", "stop", "success", "fail"].contains(&s));
    if !wps.as_array().is_some_and(|rows| !rows.is_empty() && rows.iter().all(known)) {
        report.unknown("wps");
    }
    for row in wps.as_array().into_iter().flatten().filter(|row| row["status"] == "run") {
        let band = row["band"].as_str().filter(|b| Regex::new("^[a-z0-9][a-z0-9_-]*$").unwrap().is_match(b));
        let fix = match band {
            Some(band) => Fix::Command(format!("iptime call wireless/wps/stop {band} --write --dry-run")),
            None => Fix::Manual(
                "Stop WPS pairing in the router's Wi-Fi settings.",
                "공유기의 와이파이 설정에서 WPS 연결을 중지하세요.",
            ),
        };
        report.issue(
            "wps",
            "medium",
            "A Wi-Fi Protected Setup (WPS) pairing session is running.",
            "WPS(버튼으로 와이파이에 연결하는 기능) 연결 대기 중입니다.",
            fix,
        );
    }

    let wifi = router.try_call("wireless/bss/show", ())?;
    let wifi: Vec<&Value> = wifi.as_array().into_iter().flatten().filter(|row| row.is_object()).collect();
    let unclear = |row: &&Value| !row["enable"].is_boolean() || (row["enable"] == true && !row["authenc"].is_string());
    if wifi.is_empty() || wifi.iter().any(unclear) {
        report.unknown("wifi-encryption");
    }
    for row in wifi {
        let weak = row["authenc"].as_str().is_some_and(|a| WEAK_WIFI.contains(&a.to_lowercase().as_str()));
        if row["enable"] == true && weak {
            report.issue(
                "wifi-encryption",
                "high",
                "An enabled Wi-Fi network uses weak or no encryption.",
                "켜져 있는 와이파이 중 암호화가 약하거나 없는 네트워크가 있습니다.",
                Fix::Manual(
                    "Set that Wi-Fi network to WPA2-AES or WPA3 in the admin page.",
                    "공유기 관리 화면에서 해당 와이파이의 보안 방식을 WPA2-AES 또는 WPA3로 바꾸세요.",
                ),
            );
        }
    }

    match router.try_call("upnp/config", ())? {
        Value::Bool(false) => {}
        Value::Bool(true) => report.issue(
            "upnp",
            "medium",
            "UPnP lets devices on your network open ports automatically.",
            "UPnP가 켜져 있어 네트워크의 기기가 자동으로 포트를 열 수 있습니다.",
            Fix::Command(UPNP_FIX.into()),
        ),
        _ => report.unknown("upnp"),
    }
    Ok((json!({"findings": report.findings, "unavailable": report.unavailable}), korean))
}

pub fn render(data: &Value, korean: bool) -> String {
    let say = |en: &'static str, ko: &'static str| if korean { ko } else { en };
    let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut lines = Vec::new();
    for finding in data["findings"].as_array().into_iter().flatten() {
        let severity = if finding["severity"] == "high" { say("high", "높음") } else { say("medium", "보통") };
        lines.push(format!("[{severity}] {}", word(&finding["message"])));
        if truthy(&finding["fix_command"]) {
            lines.push(format!("  {}: {}", say("Preview the fix", "변경 미리 보기"), word(&finding["fix_command"])));
        } else {
            lines.push(format!("  {}", word(&finding["manual_fix"])));
        }
    }
    if lines.is_empty() {
        lines.push(say("No issues found in the checks that had data.", "확인한 항목에서 문제가 발견되지 않았습니다.").into());
    }
    let label = |check: &Value| match LABELS.iter().find(|(name, _)| korean && check == name) {
        Some((_, label)) => (*label).to_owned(),
        None => word(check),
    };
    let unavailable: Vec<_> = data["unavailable"].as_array().into_iter().flatten().map(label).collect();
    if !unavailable.is_empty() {
        let lead = say("Router did not provide usable data", "공유기가 필요한 정보를 주지 않은 항목");
        lines.push(format!("{lead}: {}", unavailable.join(", ")));
    }
    lines.join("\n")
}
