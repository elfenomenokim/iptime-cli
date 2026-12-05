"""Experimental, read-only adapter for the classic ipTIME admin UI."""
from __future__ import annotations

import http.client
import json
import re
import urllib.parse
import urllib.request
from html import unescape
from html.parser import HTMLParser
from typing import Optional

from .client import CaptchaError, ConnectError, LoginError, OldUiError, PortForward, Reservation, Station, normalize_mac

_LOGIN = "/sess-bin/login_session.cgi"
_LOGIN_POST = "/sess-bin/login_handler.cgi"
_COOKIE = re.compile(r"\bsetCookie\(\s*['\"]([A-Za-z0-9._~=-]{1,256})['\"]\s*\)\s*;")
_CLASSIC_ENTRY = re.compile(r"(?:url\s*=\s*['\"]?/?login/login\.cgi\b|/sess-bin/login(?:_session)?\.cgi\b)", re.I)


class _LoginForm(HTMLParser):
    def __init__(self, page: str):
        super().__init__()
        self.in_login = False
        self.fields: dict = {}
        self.feed(page)

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "form":
            self.in_login = (attrs.get("action") == _LOGIN_POST
                             and (attrs.get("method") or "").lower() == "post")
        elif tag == "input" and self.in_login and attrs.get("name"):
            self.fields[attrs["name"]] = attrs.get("value")

    def handle_endtag(self, tag):
        if tag == "form":
            self.in_login = False


def _flag(value) -> Optional[bool]:
    return {"0": False, "1": True}.get(str(value))


def _number(value) -> Optional[int]:
    text = str(value)
    return int(text) if re.fullmatch(r"[0-9]{1,10}", text) else None


def _text(value) -> str:
    return unescape(value) if isinstance(value, str) else ""


def _obj(data: dict, key: str) -> dict:
    value = data.get(key)
    if not isinstance(value, dict):
        raise OldUiError(f"classic UI: missing or invalid {key} object")
    return value


def _rows(data: dict, key: str) -> list:
    value = data.get(key)
    if not isinstance(value, list) or not all(isinstance(row, dict) for row in value):
        raise OldUiError(f"classic UI: missing or invalid {key} list")
    # The vendor JavaScript drops the terminal empty object for several lists.
    return [row for row in value if any(row)]


def _span(start, end) -> dict:
    first, last = _number(start), _number(end)
    if not first or first > 65535:
        return {}
    return {"start": first, "end": last} if last and first < last <= 65535 else {"start": first}


class OldRouter:
    def __init__(self, router):
        self.router = router
        self.login_fields: dict = {}
        self.session = ""

    @classmethod
    def detect(cls, router) -> Optional[OldRouter]:
        old = cls(router)
        status, url, page = old._request("/")
        if status != 200:
            return None
        path = urllib.parse.urlsplit(url).path
        if not (_CLASSIC_ENTRY.search(page) or _CLASSIC_ENTRY.search(path)
                or path == "/login/login.cgi" or _LoginForm(page).fields):
            return None
        status, _, page = old._request(_LOGIN)
        fields = _LoginForm(page).fields
        if status == 200 and {"username", "passwd", "captcha_on"} <= fields.keys():
            old.login_fields = fields
            return old
        return None

    def _request(self, path: str, form: Optional[dict] = None) -> tuple[int, str, str]:
        url = self.router.base + path
        data = urllib.parse.urlencode(form).encode() if form is not None else None
        req = urllib.request.Request(url, data)
        if self.session:
            req.add_unredirected_header("Cookie", f"efm_session_id={self.session}")
        if form is not None:
            req.add_unredirected_header("Content-Type", "application/x-www-form-urlencoded")
            req.add_unredirected_header("Referer", self.router.base + _LOGIN)
        with self.router._open(req) as resp:
            final_url = resp.geturl()
            src, dst = map(urllib.parse.urlsplit, (url, final_url))
            origin = lambda u: (u.scheme, u.hostname, u.port or (443 if u.scheme == "https" else 80))
            if origin(src) != origin(dst):
                raise OldUiError("classic UI redirected to another origin; use the router's final address")
            try:
                page = resp.read(2 * 1024 * 1024 + 1)
            except (OSError, http.client.HTTPException) as exc:
                raise ConnectError(f"the router dropped the connection mid-answer: {exc}") from exc
            if len(page) > 2 * 1024 * 1024:
                raise OldUiError("classic UI response exceeds 2 MiB")
            charset = resp.headers.get_content_charset() or "utf-8"
            try:
                text = page.decode(charset)
            except LookupError:
                text = page.decode("utf-8", "replace")
            except UnicodeDecodeError:
                text = page.decode("cp949", "replace")
            return resp.status, final_url, text

    def login(self) -> None:
        # A second explicit login on the same Router must read a fresh challenge.
        if not self.login_fields:
            status, _, page = self._request(_LOGIN)
            if status != 200:
                raise LoginError(f"classic login form returned HTTP {status}")
            self.login_fields = _LoginForm(page).fields
        fields, self.login_fields = self.login_fields, {}
        if fields.get("captcha_on") == "1":
            raise CaptchaError("classic admin requests a CAPTCHA; use the router's browser login")
        if fields.get("captcha_on") != "0" or not {"username", "passwd"} <= fields.keys():
            raise LoginError("unrecognized classic login form; no credentials sent")
        form = {"username": self.router.user, "passwd": self.router.password, "captcha_on": "0"}
        for name in ("captcha_file", "captcha_code", "target"):
            if name in fields:
                form[name] = fields[name] or ""
        status, _, page = self._request(_LOGIN_POST, form)
        session = _COOKIE.search(page) if status == 200 else None
        if session is None:
            raise LoginError("classic login refused or did not issue a session; not retrying")
        self.session = session[1]

    def logout(self) -> None:
        try:
            self._request(_LOGIN + "?logout=1")
        finally:
            self.session = ""

    def _iux(self, tmenu: str, smenu: str, **params) -> dict:
        self.router.login()
        query = urllib.parse.urlencode(dict(tmenu=tmenu, smenu=smenu, **params))
        status, _, page = self._request("/cgi/iux_get.cgi?" + query)
        if status in (401, 403) or (status == 200 and "session_timeout" in page and not page.lstrip().startswith("{")):
            self.session = ""
            self.router.logged_in = False
            raise LoginError("classic UI session was refused or expired; not retrying")
        if status == 200:
            try:
                data = json.loads(page)
            except ValueError:
                data = None
            if isinstance(data, dict) and data:
                return data
        raise OldUiError(f"classic IUX read {tmenu}/{smenu} did not return a JSON object (HTTP {status})")

    def product(self) -> dict:
        data = self._iux("firmware", "sysinfo")
        name = _text(data.get("productname"))
        if not name:
            raise OldUiError("classic UI returned no product name")
        return {"name": name, "version": data.get("firmversion")}

    def firmware(self) -> dict:
        self.router.login()
        status, _, version = self._request("/version")
        if status != 200 or not re.fullmatch(r"[0-9]+(?:\.[0-9]+){1,3}", version.strip()):
            raise OldUiError("classic UI did not return its running firmware version")
        status, _, built = self._request("/build_date")
        date = built.strip() if status == 200 and re.fullmatch(r"\d{4}[.-]\d\d[.-]\d\d \d\d:\d\d:\d\d", built.strip()) else None
        return {"version": version.strip(), "build_date": date, "latest": None,
                "update_available": False}

    def system(self) -> dict:
        extra = _obj(self._iux("sysconf", "info", act="status"), "extra")
        return {"version": extra.get("version"), "uptime": _number(extra.get("time"))}

    def lan(self) -> dict:
        row = _obj(self._iux("netinfo", "laninfo", act="config"), "laninfo")
        internal = _obj(self._iux("sysconf", "info", act="status"), "internal")
        return {"ip": row.get("ip"), "mask": row.get("netmask"),
                "dhcp": {"min_ip": internal.get("sip"), "max_ip": internal.get("eip")}}

    def wan(self) -> dict:
        rows = _rows(self._iux("firmware", "sysinfo"), "connectinfo")
        if not rows:
            raise OldUiError("classic UI returned no WAN interface")
        row = next((row for row in rows if row.get("wanname") == "wan1"), rows[0])
        kind = row.get("wantype")
        return {"type": "dhcp" if kind == "dynamic" else kind, "status": row.get("wanstatus"),
                "ip": None if row.get("ipaddr") == "NO IP" else row.get("ipaddr")}

    def stations(self) -> list:
        rows = _rows(self._iux("netinfo", "laninfo", act="status"), "addlist")
        links = {"S_WIRELESS": "wireless", "S_WIRE": "wired"}
        return [Station(normalize_mac(row["hwaddr"]), _text(row.get("ipaddr")),
                        _text(row.get("hostname")), links.get(row.get("connect_type"), ""),
                        addressing={"1": "dhcp", "0": "static"}.get(str(row.get("dynamic")), ""),
                        reserved=None) for row in rows if isinstance(row.get("hwaddr"), str)]

    def reservations(self) -> list:
        rows = _rows(self._iux("netinfo", "dhcpd", act="data"), "dellease")
        return [Reservation(normalize_mac(row["hwaddr"]), _text(row.get("ipaddr")),
                            _text(row.get("hostname"))) for row in rows if isinstance(row.get("hwaddr"), str)]

    def wifi(self, secrets: bool = False) -> list:
        rows = _rows(self._iux("sysconf", "info", act="status"), "wireless")
        out = []
        for i, item in enumerate(rows, 1):
            mode = _text(item.get("mode"))
            band = {"2.4 GHz": "2g", "5 GHz": "5g"}.get(_text(item.get("mhzstr")), "")
            running = (True if "D_STARTED_STATUS" in mode else
                       False if "D_STOPPED_STATUS" in mode or "D_WIFI_STOPPED_BY_SCHEDULER" in mode else None)
            security = ("open" if "D_SYSTEM_INFO_WIRELESS_ENC_DISABLE" in mode else
                        "encrypted" if "D_SYSTEM_INFO_WIRELESS_ENC_ENABLE" in mode else "")
            row = {"bss": f"{band or 'radio'}.{i}", "ssid": _text(item.get("ssid")), "band": band,
                   "security": security, "running": running, "enabled": None, "hidden": None,
                   "channel": None, "width": None, "mode": None, "clients": None}
            if secrets:
                row["password"] = _text(item.get("wpapsk"))
            out.append(row)
        return out

    def port_forwards(self, kind: str) -> list:
        if kind not in ("user", "upnp"):
            raise OldUiError(f"classic UI: unsupported port-forward category {kind!r}")
        category, key = ("portforward", "pf_rules") if kind == "user" else ("upnp", "upnp_rules")
        data = self._iux("natrouterconf", "portforward", act="config", category=category)
        out = []
        for row in _rows(data, key):
            if not row.get("name"):
                continue
            ext = _span(row.get("extsport"), row.get("exteport"))
            dst = _span(row.get("intsport"), row.get("inteport"))
            out.append(PortForward(_text(row["name"]), _text(row.get("protocol")),
                                   _text(row.get("ip")), ext, dst or ext,
                                   _flag(row.get("disabled")) is not True, _flag(row.get("fixed")) is True))
        return out

    def remote_admin(self) -> dict:
        row = _obj(self._iux("firewallconf", "accesslist", act="config"), "remote")
        return {"remotehttp_flag": _flag(row.get("remoteflag")),
                "remotehttp_port": _number(row.get("remoteport"))}
