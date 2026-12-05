"""Password-free configuration snapshots and reversible CLI changes."""
from __future__ import annotations

import ipaddress
import json
import os
import re
import tempfile
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import urlsplit
from uuid import uuid4

from . import guest
from .client import ApiError, IptimeError, MAC_RE, normalize_host, normalize_mac

READS = {
    "ports": ("portforward/get", "user"),
    "dhcp": ("dhcpd/reservedaddr/show", "lan"),
    "remote-admin": ("http/config", None),
    "upnp": ("upnp/config", None),
    "wifi": ("wireless/bss/show", None),
    "wps": ("wireless/wps/info", None),
    "dhcp-server": ("dhcpd/config/get", "lan"),
}
KEY = {"ports": "name", "dhcp": "mac"}
REMOTE = ("remotehttp_flag", "remotehttp_port", "remotehttps_flag", "remotehttps_port")
RESTORABLE = (*KEY, "remote-admin", "upnp")
ID = re.compile(r"\d{8}T\d{12}Z-[0-9a-f]{8}")


def origin(host):
    url = urlsplit(normalize_host(host))
    return f"{url.scheme}://{url.netloc.rsplit('@', 1)[-1].lower()}"


def directory():
    base = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state")
    return base / "iptime-cli/history"


def write_json(path, data):
    """Before the change, atomically put a private, readable JSON file on disk."""
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent,
                                     prefix=".iptime-", delete=False) as fh:
        stage = Path(fh.name)
        try:
            json.dump(data, fh, ensure_ascii=False, indent=2)
            fh.write("\n")
            fh.flush()
            os.fsync(fh.fileno())
            fh.close()
            os.replace(stage, path)
        finally:
            stage.unlink(missing_ok=True)


def router_mac(router):
    product = router.product()
    mac = product.get("mac") if isinstance(product, dict) else None
    if not isinstance(mac, str) or not MAC_RE.fullmatch(mac):
        raise IptimeError("router did not report a usable hardware identity")
    return normalize_mac(mac)


def fields(obj, names):
    return {k: obj[k] for k in names.split() if type(obj.get(k)) in (str, bool, int)}


def address(value):
    if not isinstance(value, str):
        raise ValueError
    return str(ipaddress.IPv4Address(value))


def port(value):
    if type(value) is not int or not 1 <= value <= 65535:
        raise ValueError
    return value


def span(value):
    start = port(value["start"])
    end = port(value.get("end", start))
    if end < start:
        raise ValueError
    return {"start": start, **({"end": end} if end != start else {})}


def flag(value):
    if type(value) is not bool:
        raise ValueError
    return value


def label(value):
    if not isinstance(value, str):
        raise ValueError
    return value


class SnapshotFormatError(IptimeError):
    """A settings read did not match a supported schema."""


def projection(group, data, *, file=False):
    # Do not store unrecognized fields or nested payloads; some reads contain passwords.
    try:
        if group == "ports":
            if not isinstance(data, list):
                raise ValueError
            out = []
            for x in data:
                if x.get("fixed") is True and not file:
                    continue  # system-managed; never delete or add these
                if x["protocol"] not in ("tcp", "udp", "tcpudp"):
                    raise ValueError
                out.append({"name": label(x["name"]), "active": flag(x["active"]),
                            "protocol": x["protocol"], "target": address(x["target"]),
                            "src": span(x["src"]), "dst": span(x["dst"])})
        elif group == "dhcp":
            if not isinstance(data, list):
                raise ValueError
            out = [{"mac": normalize_mac(label(x["mac"])), "ip": address(x["ip"]),
                    "desc": label(x.get("desc", ""))} for x in data]
        elif group == "remote-admin":
            out = {k: flag(data[k]) if k.endswith("flag") else port(data[k])
                   for k in REMOTE if k in data}
            if not {"remotehttp_flag", "remotehttp_port"} <= out.keys():
                raise ValueError
            if ("remotehttps_flag" in out) != ("remotehttps_port" in out):
                raise ValueError
        elif group == "upnp":
            out = {"enable": flag(data["enable"] if file else data)}
        elif group == "guest-wifi" and file and isinstance(data, dict) and data:
            out = {k: flag(v) for k, v in data.items() if isinstance(k, str) and k}
        elif group in ("wifi", "wps") and isinstance(data, list):
            names = "bss ssid enable hide authenc" if group == "wifi" else "band mode status timeout"
            out = [fields(row, names) for row in data]
            if any(not row for row in out):
                raise ValueError
        elif group == "dhcp-server" and isinstance(data, dict):
            out = fields(data, "ntag enable min_ip max_ip mask gateway leasetime")
            if isinstance(data.get("dns"), list):
                out["dns"] = [address(ip) for ip in data["dns"]]
            if not out:
                raise ValueError
        else:
            raise ValueError
        if group in KEY and len({x[KEY[group]] for x in out}) != len(out):
            raise ValueError
        if file and out != data:
            raise ValueError
        return out
    except (AttributeError, KeyError, TypeError, ValueError, IptimeError):
        raise SnapshotFormatError(f"cannot read {group} settings in a supported format") from None


def capture(router, scope, *, required):
    values, unavailable = {}, []
    for group, ids in scope.items():
        try:
            if group == "guest-wifi":
                profiles = guest.read_profiles(router)
                if not ids or any(k not in profiles for k in ids):
                    raise SnapshotFormatError("cannot read every requested guest Wi-Fi flag")
                values[group] = {k: guest.enabled(profiles[k]) for k in ids}
                continue
            data = projection(group, router.call(*READS[group]))
            if ids is not None:
                key = "bss" if group == "wifi" else KEY[group]
                data = [row for row in data if row.get(key) in ids]
                if group == "wifi":
                    if sorted(row["bss"] for row in data) != sorted(set(ids)) or any(
                            type(row.get("enable")) is not bool for row in data):
                        raise SnapshotFormatError("cannot read every requested Wi-Fi enable flag")
            values[group] = data
        except (ApiError, SnapshotFormatError):
            if group in required:
                raise
            unavailable.append(group)
    return values, unavailable


def snapshot(router, operation, scope, *, undoable):
    now = datetime.now(timezone.utc)
    values, unavailable = capture(router, scope, required=scope if undoable else ())
    return {"version": 1, "id": now.strftime("%Y%m%dT%H%M%S%fZ") + "-" + uuid4().hex[:8],
            "timestamp": now.isoformat(), "router": origin(router.base), "mac": router_mac(router),
            "operation": operation, "undoable": undoable, "scope": scope,
            "settings": values, "unavailable": unavailable}


def full_scope():
    return dict.fromkeys(READS)


def record(router, operation, scope, *, undoable=True):
    if router.dry_run:
        return None
    entry = snapshot(router, operation, scope, undoable=undoable)
    path = directory() / (entry["id"] + ".json")
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    write_json(path, entry)
    return entry["id"]


def read_json(path):
    try:
        with path.open(encoding="utf-8") as fh:
            data = json.load(fh)
        if isinstance(data, dict) and data.get("version") == 1:
            return data
    except (OSError, ValueError):
        pass
    raise IptimeError(f"cannot read an iptime-cli snapshot from {path}")


def entries(host):
    for path in sorted(directory().glob("*.json"), reverse=True):
        if ID.fullmatch(path.stem):
            data = read_json(path)
            if data.get("id") == path.stem and data.get("router") == origin(host):
                yield data


def select(host, entry_id):
    if entry_id is not None and not ID.fullmatch(entry_id):
        raise IptimeError("invalid history ID; use iptime history to find the ID")
    for entry in entries(host):
        if entry_id is None or entry["id"] == entry_id:
            if entry.get("undoable") is not True:
                raise IptimeError("this write has no automatic undo; choose another ID from iptime history")
            return entry
    raise IptimeError("no matching history entry for this router")


def apply_plan(router, data, *, undo):
    if data.get("router") != origin(router.base) or data.get("mac") != router_mac(router):
        raise IptimeError("snapshot belongs to a different router")
    wanted, saved_scope = data.get("settings"), data.get("scope")
    if not isinstance(wanted, dict) or not isinstance(saved_scope, dict):
        raise IptimeError("invalid snapshot settings or scope")
    if not undo and (data.get("operation") != "backup" or saved_scope != full_scope()):
        raise IptimeError("restore expects a file from iptime backup; use undo for history")
    groups = (*RESTORABLE, "wifi", "guest-wifi") if undo else RESTORABLE
    scope = {g: saved_scope[g] for g in groups if g in wanted and g in saved_scope}
    for group, ids in scope.items():
        rows = projection(group, wanted[group], file=True)
        if group == "wifi":
            if (not isinstance(ids, list) or not ids or not all(isinstance(i, str) and i for i in ids)
                    or any(not isinstance(row.get("bss"), str) or type(row.get("enable")) is not bool
                           for row in rows)
                    or sorted(set(ids)) != sorted(row["bss"] for row in rows)):
                raise IptimeError("invalid snapshot scope for Wi-Fi enable flags")
        elif group == "guest-wifi":
            if not isinstance(ids, list) or not all(isinstance(i, str) for i in ids) or set(ids) != rows.keys():
                raise IptimeError("invalid snapshot scope for guest Wi-Fi flags")
        elif ids is not None and (group not in KEY or not isinstance(ids, list) or
                                  not all(isinstance(i, str) for i in ids) or
                                  any(row[KEY[group]] not in ids for row in rows)):
            raise IptimeError(f"invalid snapshot scope for {group}")
    if undo and (not scope or set(scope) != saved_scope.keys() or set(scope) != wanted.keys()):
        raise IptimeError("incomplete undo snapshot; no settings changed")
    current, _ = capture(router, scope, required=scope)
    requests = []
    changed = {}
    for group, ids in scope.items():
        old, new = current[group], wanted[group]
        if old == new:
            continue
        if group in KEY:
            key = KEY[group]
            before, after = ({x[key]: x for x in rows} for rows in (old, new))
            remove = [i for i in before if before[i] != after.get(i)]
            add = [x for i, x in after.items() if x != before.get(i)]
            if not (remove or add):
                continue
            changed[group] = list(dict.fromkeys(remove + [x[key] for x in add]))
            if group == "ports":
                if remove:
                    requests.append(("portforward/del", {"type": "user", "list": remove}))
                requests.extend(("portforward/add", row) for row in add)
            else:
                if remove:
                    requests.append(("dhcpd/reservedaddr/del", {"ntag": "lan", "mac": remove}))
                requests.extend(("dhcpd/reservedaddr/add", {"ntag": "lan", **row}) for row in add)
        elif group == "remote-admin":
            if old.keys() != new.keys():
                raise IptimeError("router no longer reports the same remote-admin fields")
            changed[group] = None
            requests.append(("http/config", {**new, "commit": True}))
        elif group == "upnp":
            changed[group] = None
            requests.append(("upnp/config", new["enable"]))
        elif group == "wifi":
            before = {row["bss"]: row["enable"] for row in old}
            for row in new:
                bss, enabled = row["bss"], row["enable"]
                if before[bss] != enabled:
                    changed.setdefault(group, []).append(bss)
                    requests.append(("wireless/bss/set", {"bss": bss, "enable": enabled, "commit": True}))
        elif group == "guest-wifi":
            wanted_flags = {k: v for k, v in new.items() if v != old[k]}
            changed[group] = list(wanted_flags)
            requests.extend(guest.plan(guest.read_profiles(router), wanted_flags))
    # Make remote administration the last change; it might end the connection.
    requests.sort(key=lambda req: req[0] == "http/config")
    return changed, requests


def raw_scope(method, params):
    if method == "upnp/config" and type(params) is bool:
        return {"upnp": None}, True
    if isinstance(params, dict):
        if (method == "wireless/bss/set" and set(params) == {"bss", "enable", "commit"}
                and isinstance(params["bss"], str) and params["bss"]
                and type(params["enable"]) is bool and params["commit"] is True):
            return {"wifi": [params["bss"]]}, True
        if method in ("portforward/add", "portforward/set") and isinstance(params.get("name"), str):
            return {"ports": [params["name"]]}, method == "portforward/add"
        if (method == "portforward/del" and params.get("type") == "user"
                and isinstance(params.get("list"), list) and all(isinstance(i, str) for i in params["list"])):
            return {"ports": params["list"]}, True
        if method in ("dhcpd/reservedaddr/add", "dhcpd/reservedaddr/del") and params.get("ntag") == "lan":
            macs = params.get("mac")
            macs = macs if isinstance(macs, list) else [macs]
            if all(isinstance(i, str) and MAC_RE.fullmatch(i) for i in macs):
                return {"dhcp": [normalize_mac(i) for i in macs]}, True
        if method == "http/config" and set(params) <= {*REMOTE, "commit"}:
            return {"remote-admin": None}, True
    for prefix, group in (("wireless/wps/", "wps"), ("wireless/", "wifi"), ("dhcpd/config/", "dhcp-server")):
        if method.startswith(prefix):
            return {group: None}, False
    return full_scope(), False
