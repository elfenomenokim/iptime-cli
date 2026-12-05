"""EasyMesh guest policies; only an active controller applies these profiles."""
from __future__ import annotations

from .client import IptimeError

METHOD = "easymesh/config"


def read_profiles(router):
    data = router.call(METHOD)
    global_config = data.get("global") if isinstance(data, dict) else None
    if (not isinstance(global_config, dict) or global_config.get("enable") is not True
            or global_config.get("role") != "controller"):
        raise IptimeError("guest Wi-Fi requires an active EasyMesh controller; no changes made")

    def bss(rows):
        if not isinstance(rows, list) or len(rows) != 2 or any(not isinstance(row, dict) for row in rows):
            raise IptimeError("router did not report main and guest Wi-Fi profiles")
        out = []
        for row in rows:
            strings, flags = ("type", "ssid", "access", "authenc", "password"), ("enable", "hide")
            if (any(not isinstance(row.get(k), str) for k in strings)
                    or any(type(row.get(k)) is not bool for k in flags)):
                raise IptimeError("router did not report a complete EasyMesh Wi-Fi profile")
            out.append({k: row[k] for k in (*strings, *flags)})
        if {row["type"] for row in out} != {"main", "guest"}:
            raise IptimeError("router did not report main and guest Wi-Fi profiles")
        return out

    profiles = {"all": {"bss": bss(data.get("wifi_all"))}}
    if not isinstance(data.get("wifi_band"), list):
        raise IptimeError("router did not report per-band EasyMesh settings")
    seen = set(profiles)
    for row in data["wifi_band"]:
        if (not isinstance(row, dict) or not isinstance(row.get("band"), str) or not row["band"]
                or row["band"] in seen or type(row.get("enable")) is not bool
                or type(row.get("separated")) is not bool):
            raise IptimeError("router did not report an unambiguous EasyMesh band")
        band = row["band"]
        seen.add(band)
        if row["enable"] and row["separated"]:
            profiles[band] = {"band": band, "enable": True, "separated": True, "bss": bss(row.get("bss"))}
    return profiles


def enabled(profile):
    return next(x["enable"] for x in profile["bss"] if x["type"] == "guest")


def plan(profiles, wanted):
    requests = []
    for key, state in wanted.items():
        if key not in profiles:
            raise IptimeError("the saved guest Wi-Fi profile is no longer active")
        profile = profiles[key]
        if enabled(profile) == state:
            continue
        rows = [{**row, "enable": state} if row["type"] == "guest" else row for row in profile["bss"]]
        if state and any(not row["ssid"].strip() for row in rows if row["type"] == "guest"):
            raise IptimeError("set the guest network name in the EasyMesh admin page before enabling it")
        params = ({"global": {"enable": True}, "wifi_all": rows} if key == "all" else
                  {"wifi_band": [{**profile, "bss": rows}]})
        requests.append((METHOD, params))
    return requests
