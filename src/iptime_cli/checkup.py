"""Read-only safety checks based on fields reported by the router."""
from __future__ import annotations

import os
import re
import shlex

from .client import ApiError, _version_key

# Look at both sides of a forward: a random WAN port can still expose SMB or RDP.
RISKY_PORTS = {21, 22, 23, 135, 137, 138, 139, 445, 1433, 3306, 3389, 5432, 5900, 6379, 27017}
WEAK_WIFI = {"open", "none", "wep", "wpa", "wpapsk", "wpa_psk", "wpapsk_tkip",
             "wpa2psk_tkip", "wpapsk_tkip_aes", "wpa2psk_tkip_aes"}
VERSION = re.compile(r"\d+(?:[.\-]\d+)+", re.ASCII)
UPNP_FIX = "iptime call upnp/config false --write --dry-run"
WPS_STATES = {"run", "stop", "success", "fail"}


def findings(router):
    korean = os.environ.get("LANG", "").lower().startswith("ko")
    results, unavailable = [], []

    def issue(check, severity, en, ko, fix=None, manual=None):
        results.append({"check": check, "severity": severity, "message": ko if korean else en,
                        "fix_command": fix, "manual_fix": manual[bool(korean)] if manual else None})

    def read(method, params=None):
        try:
            return router.call(method, params)
        except ApiError:
            return None

    def rows(data):
        return [x for x in data if isinstance(x, dict)] if isinstance(data, list) else []

    changed = read("admin/changed")
    if type(changed) is not bool:
        unavailable.append("admin-password")
    elif not changed:
        issue("admin-password", "high", "The router reports that its administrator account has not been changed.",
              "관리자 계정이 초기 설정 그대로입니다.",
              manual=("Change the admin credentials in the router's admin page.",
                      "공유기 관리 화면에서 관리자 계정 정보를 바꾸세요."))

    remote = read("http/config")
    flags = ("remotehttp_flag", "remotehttps_flag")
    if isinstance(remote, dict) and any(remote.get(k) is True for k in flags):
        issue("remote-admin", "high", "Internet access to the admin page is enabled.",
              "인터넷에서 공유기 관리 화면에 접속할 수 있도록 설정되어 있습니다.",
              "iptime remote-admin off --dry-run")
    if not isinstance(remote, dict) or any(type(remote.get(k)) is not bool for k in flags):
        unavailable.append("remote-admin")

    fw, latest = read("firmware/info"), read("firmware/version/latest")
    installed = fw.get("version") if isinstance(fw, dict) else None
    if not all(isinstance(x, str) and VERSION.fullmatch(x) for x in (installed, latest)):
        unavailable.append("firmware")
    elif _version_key(latest) > _version_key(installed):
        issue("firmware", "medium", f"A firmware update is available ({installed} → {latest}).",
              f"새 펌웨어가 있습니다 ({installed} → {latest}).", "iptime firmware upgrade --dry-run")

    for source in ("user", "upnp"):
        data = read("portforward/get", source)
        mapped = rows(data)
        if not isinstance(data, list) or len(data) != len(mapped):
            unavailable.append(f"port-forwards-{source}")
        for row in mapped:
            if row.get("active") is not True:
                continue
            ports = set()
            for key in ("src", "dst"):
                bounds = row.get(key)
                if not isinstance(bounds, dict):
                    continue
                start = bounds.get("start")
                end = bounds.get("end", start)
                if type(start) is int and type(end) is int:
                    ports.update(p for p in RISKY_PORTS if 1 <= start <= p <= end <= 65535)
            if not ports:
                continue
            names = ", ".join(map(str, sorted(ports)))
            name = row.get("name")
            if source == "upnp":
                fix = UPNP_FIX
            elif isinstance(name, str) and row.get("fixed") is not True:
                fix = f"iptime port rm --dry-run -- {shlex.quote(name)}"
            else:
                fix = None
            issue("port-forward", "high", f"An active {source} forward exposes a sensitive service port ({names}).",
                  f"활성 포트포워딩({source})이 민감한 서비스 포트({names})를 노출합니다.", fix,
                  None if fix else ("Review the rule in the router's admin page.",
                                    "공유기 관리 화면에서 해당 규칙을 확인하세요."))

    wps = read("wireless/wps/info")
    if not wps or not isinstance(wps, list) or any(
            not isinstance(row, dict) or not isinstance(row.get("status"), str)
            or row["status"] not in WPS_STATES for row in wps):
        unavailable.append("wps")
    for row in rows(wps):
        if row.get("status") == "run":
            band = row.get("band")
            fix = (f"iptime call wireless/wps/stop {shlex.quote(band)} --write --dry-run"
                   if isinstance(band, str) and re.fullmatch(r"[a-z0-9][a-z0-9_-]*", band) else None)
            issue("wps", "medium", "A Wi-Fi Protected Setup (WPS) pairing session is running.",
                  "WPS(버튼으로 와이파이에 연결하는 기능) 연결 대기 중입니다.",
                  fix, None if fix else ("Stop WPS pairing in the router's Wi-Fi settings.",
                                         "공유기의 와이파이 설정에서 WPS 연결을 중지하세요."))

    wifi = rows(read("wireless/bss/show"))
    if not wifi or any(type(row.get("enable")) is not bool or
                       (row["enable"] and not isinstance(row.get("authenc"), str)) for row in wifi):
        unavailable.append("wifi-encryption")
    for row in wifi:
        authenc = row.get("authenc")
        if row.get("enable") is True and isinstance(authenc, str) and authenc.lower() in WEAK_WIFI:
            issue("wifi-encryption", "high", "An enabled Wi-Fi network uses weak or no encryption.",
                  "켜져 있는 와이파이 중 암호화가 약하거나 없는 네트워크가 있습니다.",
                  manual=("Set that Wi-Fi network to WPA2-AES or WPA3 in the admin page.",
                          "공유기 관리 화면에서 해당 와이파이의 보안 방식을 WPA2-AES 또는 WPA3로 바꾸세요."))

    upnp = read("upnp/config")
    if type(upnp) is not bool:
        unavailable.append("upnp")
    elif upnp:
        issue("upnp", "medium", "UPnP lets devices on your network open ports automatically.",
              "UPnP가 켜져 있어 네트워크의 기기가 자동으로 포트를 열 수 있습니다.",
              UPNP_FIX)
    return {"findings": results, "unavailable": unavailable}, korean


LABELS = {"admin-password": "관리자 계정 초기 설정", "remote-admin": "원격 관리", "firmware": "펌웨어",
          "port-forwards-user": "수동 포트포워딩", "port-forwards-upnp": "자동 포트포워딩",
          "wps": "WPS", "wifi-encryption": "와이파이 암호화", "upnp": "UPnP"}


def render(data, korean):
    lines = []
    for finding in data["findings"]:
        severity = {"high": "높음", "medium": "보통"}[finding["severity"]] if korean else finding["severity"]
        lines.append(f"[{severity}] {finding['message']}")
        if finding["fix_command"]:
            lines.append(("  변경 미리 보기: " if korean else "  Preview the fix: ") + finding["fix_command"])
        elif finding["manual_fix"]:
            lines.append("  " + finding["manual_fix"])
    if not lines:
        lines.append("확인한 항목에서 문제가 발견되지 않았습니다." if korean else "No issues found in the checks that had data.")
    if data["unavailable"]:
        if korean:
            lines.append("공유기가 필요한 정보를 주지 않은 항목: " + ", ".join(LABELS[x] for x in data["unavailable"]))
        else:
            lines.append("Router did not provide usable data: " + ", ".join(data["unavailable"]))
    return "\n".join(lines)
