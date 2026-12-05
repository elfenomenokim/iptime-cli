"""``iptime`` command line."""
from __future__ import annotations

import argparse
import ipaddress
import json
import sys
import time
from pathlib import Path

from . import __version__, checkup, config, guest, history
from .catalog import all_methods, classify
from .client import ApiError, IptimeError, PortForward, Router, _mask, normalize_mac, parse_ports
from .render import human_bytes, human_duration, pairs, table

EPILOG = """\
Write commands (port add/rm, dhcp reserve/unreserve, remote-admin on|off, reboot) change the router.
Add --dry-run to print the request instead of sending it.  Logging in may end an admin session that
is open in a browser.  Unofficial; not affiliated with EFM Networks."""


def build_parser() -> argparse.ArgumentParser:
    def make_common(sub: bool) -> argparse.ArgumentParser:
        """Connection/output flags; accepted before and after the command."""
        S = argparse.SUPPRESS

        def d(value):
            return S if sub else value

        c = argparse.ArgumentParser(add_help=False)
        g = c.add_argument_group("connection")
        g.add_argument("--host", default=d(None), help="router address (default: IPTIME_HOST or 192.168.0.1)")
        g.add_argument("--user", default=d(None), help="admin user (default: IPTIME_USER or admin)")
        g.add_argument("--config", metavar="FILE", default=d(None), help="config file (default ~/.config/iptime-cli/config)")
        g.add_argument("--timeout", type=float, default=d(15), help="seconds per request (default 15)")
        g.add_argument("--insecure", action="store_true", default=d(False), help="do not verify a self-signed https certificate")
        o = c.add_argument_group("output")
        o.add_argument("--json", action="store_true", default=d(False), help="print JSON instead of a table")
        o.add_argument("--show-secrets", action="store_true", default=d(False), help="show Wi-Fi passwords (hidden by default)")
        w = c.add_argument_group("writes")
        w.add_argument("--dry-run", action="store_true", default=d(False), help="print the request instead of sending a write")
        w.add_argument("-y", "--yes", action="store_true", default=d(False), help="do not ask before a write")
        return c

    common = make_common(True)

    p = argparse.ArgumentParser(prog="iptime", description="Unofficial ipTIME CLI. The classic admin UI has experimental read-only support; writes require the new UI.",
                                epilog=EPILOG, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--version", action="version", version=f"iptime-cli {__version__}")
    for action in make_common(False)._actions:
        if action.dest != "help":
            p._add_action(action)
    sub = p.add_subparsers(dest="command", required=True, metavar="COMMAND")

    def add(name, help, **kw):
        return sub.add_parser(name, help=help, parents=[common], description=help, **kw)

    add("info", "model, firmware (and whether a newer one exists), uptime, LAN/WAN summary")
    c = add("clients", "every device the router sees: wired and Wi-Fi, with DHCP lease info")
    c.add_argument("--wireless", action="store_true", help="only Wi-Fi devices")
    c.add_argument("--wired", action="store_true", help="only wired devices")
    add("wan", "WAN link: type, IP, gateway, DNS, link speed, traffic")
    add("wifi", "SSIDs, bands, channels and security")
    add("checkup", "read-only safety checks with suggested fixes")
    add("mcp", "serve authenticated router tools over local MCP stdio")
    op = add("open-port", "forward a TCP port to a client by name or IP, reserving its DHCP address if needed")
    op.add_argument("name", help="name for the new forwarding rule")
    op.add_argument("--device", required=True, metavar="NAME-OR-IP")
    op.add_argument("--port", required=True, type=int, metavar="PORT")
    gw = add("guest-wifi", "switch configured guest Wi-Fi on an active EasyMesh controller")
    gw.add_argument("state", choices=["on", "off"])
    add("history", "list pre-change snapshots for this router address (offline)")
    add("backup", "print a readable, password-free settings snapshot as JSON")
    undo = add("undo", "restore settings from before a recorded change")
    undo.add_argument("--to", metavar="ID", help="history entry to use instead of the latest")
    restore = add("restore", "apply supported settings from a backup; preview with --dry-run")
    restore.add_argument("file", type=Path, metavar="FILE")

    pt = add("port", "port forwarding rules")
    ps = pt.add_subparsers(dest="action", required=True, metavar="ACTION")

    def padd(name, help):
        return ps.add_parser(name, help=help, parents=[common], description=help)

    pl = padd("list", "list rules")
    pl.add_argument("--upnp", action="store_true", help="show rules added by UPnP instead")
    pa = padd("add", "add a rule")
    pa.add_argument("name")
    pa.add_argument("--target", required=True, metavar="IP", help="LAN address to forward to")
    pa.add_argument("--proto", default="tcp", choices=["tcp", "udp", "tcpudp"])
    pa.add_argument("--ext", required=True, metavar="PORT[-END]", help="external (WAN) port or range")
    pa.add_argument("--int", dest="internal", metavar="PORT[-END]", help="internal port or range (default: same as --ext)")
    pa.add_argument("--disabled", action="store_true", help="add the rule switched off")
    pr = padd("rm", "remove rules by name")
    pr.add_argument("names", nargs="+")

    dh = add("dhcp", "DHCP leases and static reservations")
    ds = dh.add_subparsers(dest="action", required=True, metavar="ACTION")

    def dadd(name, help):
        return ds.add_parser(name, help=help, parents=[common], description=help)

    dadd("list", "leases and reservations")
    dr = dadd("reserve", "reserve an address for a MAC")
    dr.add_argument("mac")
    dr.add_argument("ip")
    dr.add_argument("--name", default="iptime-cli", help="description shown in the admin UI")
    du = dadd("unreserve", "remove the reservation of a MAC")
    du.add_argument("mac")

    ra = add("remote-admin", "show, or switch, admin access from the internet (WAN)")
    ra.add_argument("state", nargs="?", choices=["on", "off"], help="omit to just show the state")
    ra.add_argument("--port", type=int, help="WAN admin port when switching on (default: the stored one)")

    fw = add("firmware", "check for, or install, a newer firmware (the router's own online upgrade)")
    fs = fw.add_subparsers(dest="action", required=True, metavar="ACTION")

    def fadd(name, help):
        return fs.add_parser(name, help=help, parents=[common], description=help)

    fadd("check", "running firmware vs the newest one the router knows of")
    fu = fadd("upgrade", "install the newest firmware; the router reboots and the network drops for a few minutes")
    fu.add_argument("--if-available", action="store_true", help="do nothing, quietly, when already up to date")
    fu.add_argument("--wait-timeout", type=float, default=1800, metavar="SECONDS",
                    help="how long to wait for the router to come back on the new version (default 1800)")
    fu.add_argument("--poll", type=float, default=10, metavar="SECONDS", help="status poll interval (default 10)")

    add("reboot", "reboot the router now (asks first; connection drops for a minute or two)")

    ca = add("call", "send one raw API call (escape hatch)")
    ca.add_argument("method")
    ca.add_argument("params", nargs="?", help='JSON, e.g. \'"user"\' or \'{"ntag":"lan"}\'')
    ca.add_argument("--write", action="store_true", help="allow a method that is not a read")

    m = sub.add_parser("methods", help="list the API methods found in the admin UI", parents=[common],
                       description="List the API methods found in the admin UI bundle (no router needed).")
    m.add_argument("--kind", choices=["read", "write", "danger", "session"])
    m.add_argument("--seen", action="store_true", help="only methods called on real hardware")
    return p


def emit(args, data, text: str) -> None:
    print(json.dumps(data, ensure_ascii=False, indent=2) if args.json else text)


def confirm(args, router: Router, what: str) -> bool:
    if args.dry_run:
        return True
    if not args.yes:
        if not sys.stdin.isatty():
            raise IptimeError(f"refusing to {what} without --yes (no terminal to ask on); "
                              "use --dry-run to see the request")
        try:
            if input(f"{what}? [y/N] ").strip().lower() not in ("y", "yes"):
                return False
        except EOFError:
            return False
    if router.legacy_ui:
        raise IptimeError("writes are not supported on the experimental classic UI")
    return True


def rules_table(rules: list) -> str:
    return table(["NAME", "PROTO", "EXTERNAL", "TARGET", "INTERNAL", "ON"],
                 [[x["name"], x.get("protocol"), PortForward.span(x.get("src", {})), x.get("target"),
                   PortForward.span(x.get("dst", {})), "yes" if x.get("active") else "no"] for x in rules])


def show_write(args, result) -> None:
    if isinstance(result, list) and not args.json and all(isinstance(x, dict) and "src" in x for x in result):
        print("ok, rules now:\n" + rules_table(result))
    elif isinstance(result, dict) and result.get("dry_run"):
        sent = result["would_send"]
        emit(args, result, f"dry run, nothing sent:\nPOST {sent['POST']}\n"
                           f"{json.dumps(sent['body'], ensure_ascii=False)}")
    else:
        emit(args, {"ok": True, "result": result}, f"ok: {json.dumps(result, ensure_ascii=False)}")


def _ipkey(ip: str) -> tuple:
    return tuple(int(p) if p.isdigit() else 0 for p in ip.split("."))


def cmd_info(args, r: Router):
    prod, fw, sys_ = r.product(), r.firmware(), r.system()
    lan, wan = r.lan(), r.wan()
    data = {"product": prod, "firmware": fw, "system": {k: v for k, v in sys_.items() if k != "wireless"},
            "lan": lan, "wan": wan}
    latest = fw.get("latest")
    note = f"{latest}  (update available)" if fw.get("update_available") else f"{latest}  (up to date)" if latest else "unknown"
    dhcp = lan.get("dhcp") or {}
    emit(args, data, pairs([
        ("Model", prod.get("name")),
        ("Firmware", f"{fw.get('version')}  (built {fw.get('build_date')})"),
        ("Latest firmware", note),
        ("Uptime", human_duration(sys_.get("uptime"))),
        ("LAN", f"{lan.get('ip')} / {lan.get('mask')}"),
        ("DHCP pool", f"{dhcp.get('min_ip')} - {dhcp.get('max_ip')}" if dhcp else ""),
        ("WAN", f"{wan.get('type')} {wan.get('ip')}  gateway {wan.get('gateway')}  {wan.get('status')}"),
        ("WAN link", wan.get("link_speed")),
    ]))


def cmd_clients(args, r: Router):
    rows = r.stations()
    if args.wireless:
        rows = [x for x in rows if x.link == "wireless"]
    if args.wired:
        rows = [x for x in rows if x.link == "wired"]
    rows.sort(key=lambda x: _ipkey(x.ip))
    if args.json:
        print(json.dumps([x.as_dict() for x in rows], ensure_ascii=False, indent=2))
        return
    body = []
    for x in rows:
        link = x.link if not x.where else (f"{x.where} {x.rssi} dBm" if x.link == "wireless" else f"{x.where} wired")
        lease = human_duration(x.lease_remaining) if x.lease_remaining is not None else ("static" if x.addressing == "static" else "")
        body.append([x.ip, x.mac, x.name, link, lease, "yes" if x.reserved else ""])
    print(table(["IP", "MAC", "NAME", "LINK", "LEASE LEFT", "RESERVED"], body))


def cmd_wan(args, r: Router):
    w = r.wan()
    emit(args, w, pairs([
        ("Type", w.get("type")), ("Status", f"{w.get('status')} ({w.get('protocol_status')})"),
        ("IP", w.get("ip")), ("Mask", w.get("mask")), ("Gateway", w.get("gateway")),
        ("DNS", ", ".join(w.get("dns") or [])), ("MAC", w.get("mac")), ("MTU", w.get("mtu")),
        ("Link speed", w.get("link_speed")), ("Connected for", human_duration(w.get("connected_period"))),
        ("Received", human_bytes(w.get("rx_bytes"))), ("Sent", human_bytes(w.get("tx_bytes"))),
    ]))


def cmd_wifi(args, r: Router):
    rows = r.wifi(secrets=args.show_secrets)
    if args.json:
        print(json.dumps(rows, ensure_ascii=False, indent=2))
        return
    head = ["BSS", "SSID", "BAND", "CH", "SECURITY", "ON", "HIDDEN", "CLIENTS"]
    if args.show_secrets:
        head.append("PASSWORD")
    body = []
    for x in rows:
        radio = f"{x['band']} {x['mode']}/{x['width']}MHz" if x["width"] is not None else x["band"]
        row = [x["bss"], x["ssid"], radio, x["channel"], x["security"],
               "unknown" if x["running"] is None else "yes" if x["running"] else "no",
               "yes" if x["hidden"] else "", x["clients"]]
        if args.show_secrets:
            row.append(x.get("password", ""))
        body.append(row)
    print(table(head, body))


def cmd_port(args, r: Router):
    if args.action == "list":
        rules = r.port_forwards("upnp" if args.upnp else "user")
        if args.json:
            print(json.dumps([x.as_dict() for x in rules], ensure_ascii=False, indent=2))
            return
        print(table(["NAME", "PROTO", "EXTERNAL", "TARGET", "INTERNAL", "ON"],
                    [[x.name, x.protocol, PortForward.span(x.external), x.target,
                      PortForward.span(x.internal), "yes" if x.active else "no"] for x in rules]))
    elif args.action == "add":
        if not confirm(args, r, f"add port forward {args.name!r} {args.ext} -> {args.target}"):
            return
        history.record(r, "port add", {"ports": [args.name]})
        show_write(args, r.add_port_forward(args.name, args.target, args.proto, args.ext,
                                               args.internal, not args.disabled))
    elif args.action == "rm":
        if not confirm(args, r, f"remove port forward {', '.join(args.names)}"):
            return
        history.record(r, "port rm", {"ports": args.names})
        show_write(args, r.del_port_forward(args.names))


def apply_goal(args, r, operation, scope, requests):
    if requests and (args.dry_run or (not args.yes and sys.stdin.isatty())):
        was_dry = r.dry_run
        r.dry_run = True
        try:
            preview = [_mask(r.call_raw(m, p)["would_send"]) for m, p in requests]
        finally:
            r.dry_run = was_dry
        lines = ["dry run, no settings changed:" if args.dry_run else "Proposed requests (passwords hidden):"]
        lines.extend(f"POST {x['POST']}\n{json.dumps(x['body'], ensure_ascii=False)}" for x in preview)
        emit(args, {"dry_run": True, "would_send": preview}, "\n".join(lines))
        if args.dry_run:
            return
    if not requests:
        emit(args, {"ok": True, "applied": 0}, "No changes to apply.")
    elif confirm(args, r, operation):
        entry = history.record(r, operation, scope)
        send_plan(r, requests, entry)
        emit(args, {"ok": True, "applied": len(requests), "history_id": entry},
             f"Sent {len(requests)} request(s). Pre-change snapshot: {entry}.")


def send_plan(router, requests, entry_id):
    try:
        for method, params in requests:
            router.call(method, params)
    except IptimeError as exc:
        raise IptimeError(f"{exc}; some changes may have applied. "
                          f"Check the state and preview undo --to {entry_id} --dry-run") from exc


def cmd_open_port(args, r: Router):
    if not args.name.strip() or not args.device.strip():
        raise IptimeError("provide a rule name and client name or IP")
    ports = parse_ports(str(args.port))
    name = args.device.casefold()
    matches = [x for x in r.stations()
               if args.device == x.ip or (isinstance(x.name, str) and name == x.name.casefold())]
    if len(matches) != 1:
        raise IptimeError("client not found" if not matches else "client is ambiguous; use a unique IP from iptime clients")
    client = matches[0]
    try:
        ip = str(ipaddress.IPv4Address(client.ip))
    except ValueError:
        raise IptimeError("the client does not have a usable LAN IPv4 address") from None
    mac = normalize_mac(client.mac)
    existing = r.port_forwards()
    if any(x.name == args.name for x in existing):
        raise IptimeError("this port forward name already exists; use iptime port list")
    scope, requests = {"ports": [args.name]}, []
    reservations = r.reservations()
    if any((x.mac == mac) != (x.ip == ip) for x in reservations):
        raise IptimeError("an existing DHCP reservation conflicts with the client's current address")
    if not any(x.mac == mac and x.ip == ip for x in reservations):
        if client.addressing == "dhcp" or client.lease_remaining is not None:
            requests.append(("dhcpd/reservedaddr/add", {"ntag": "lan", "mac": mac, "ip": ip,
                                                        "desc": client.name or args.name}))
            scope["dhcp"] = [mac]
        elif client.addressing != "static":
            raise IptimeError("the router did not identify the client's IPv4 address as DHCP or static")
    requests.append(("portforward/add", {"name": args.name, "active": True, "protocol": "tcp", "target": ip,
                                         "src": ports, "dst": ports}))
    apply_goal(args, r, "open-port", scope, requests)


def cmd_guest_wifi(args, r: Router):
    profiles = guest.read_profiles(r)
    changed = {key: args.state == "on" for key, row in profiles.items()
               if guest.enabled(row) != (args.state == "on")}
    apply_goal(args, r, "guest-wifi " + args.state, {"guest-wifi": list(changed)}, guest.plan(profiles, changed))


def cmd_dhcp(args, r: Router):
    if args.action == "list":
        reserved = {x.mac: x for x in r.reservations()}
        legacy = r.legacy_ui
        if legacy:
            print("classic UI: showing reservations only; active DHCP leases are unavailable", file=sys.stderr)
        leases = {} if legacy else {x.mac: x for x in r.leases()}
        rows = []
        for mac in sorted(set(reserved) | set(leases), key=lambda m: _ipkey((reserved.get(m) or leases[m]).ip)):
            res, lease = reserved.get(mac), leases.get(mac)
            state = "reserved+leased" if res and lease else "reserved" if res else "leased"
            rows.append({"ip": (res or lease).ip, "mac": mac, "name": (res.name if res and res.name else lease.name if lease else ""),
                         "state": state, "lease_remaining": lease.remaining if lease else None})
        if args.json:
            print(json.dumps(rows, ensure_ascii=False, indent=2))
            return
        print(table(["IP", "MAC", "NAME", "STATE", "LEASE LEFT"],
                    [[x["ip"], x["mac"], x["name"], x["state"],
                      human_duration(x["lease_remaining"]) if x["lease_remaining"] is not None else ""] for x in rows]))
    elif args.action == "reserve":
        if not confirm(args, r, f"reserve {args.ip} for {normalize_mac(args.mac)}"):
            return
        history.record(r, "dhcp reserve", {"dhcp": [normalize_mac(args.mac)]})
        show_write(args, r.reserve(args.mac, args.ip, args.name))
    elif args.action == "unreserve":
        if not confirm(args, r, f"remove the reservation of {normalize_mac(args.mac)}"):
            return
        history.record(r, "dhcp unreserve", {"dhcp": [normalize_mac(args.mac)]})
        show_write(args, r.unreserve(args.mac))


def cmd_remote_admin(args, r: Router):
    if args.state is None:
        c = r.remote_admin()
        def remote_status(scheme):
            flag, port = c.get(f"remote{scheme}_flag"), c.get(f"remote{scheme}_port")
            return "unknown" if flag is None else f"{'on' if flag else 'off'}, port {port}"

        lan = f"{c['mode']} port {c.get('http_port')}" if c.get("mode") else "unknown"
        emit(args, c, pairs([("LAN admin", lan), ("Remote HTTP", remote_status("http")),
                            ("Remote HTTPS", remote_status("https"))]))
        return
    on = args.state == "on"
    if on:
        print("warning: this opens the router's admin page to the internet.", file=sys.stderr)
    if not confirm(args, r, f"switch remote admin {args.state}"):
        return
    history.record(r, "remote-admin " + args.state, {"remote-admin": None})
    show_write(args, r.set_remote_admin(on, args.port))


def cmd_firmware(args, r: Router):
    if args.action == "upgrade" and r.legacy_ui:
        raise IptimeError("firmware upgrades are not supported on the experimental classic UI")
    fw = r.firmware()
    if args.action == "check":
        latest = fw.get("latest")
        state = "update available" if fw["update_available"] else "up to date" if latest else "unknown"
        emit(args, fw, pairs([("Running", f"{fw.get('version')}  (built {fw.get('build_date')})"),
                              ("Latest", latest), ("State", state)]))
        return
    if not fw["update_available"]:
        if fw.get("latest") is None:
            # firmware/version/latest did not answer: unknown is not "up to date".
            raise IptimeError(
                f"cannot tell whether firmware {fw.get('version')} is current: "
                "the router did not answer firmware/version/latest")
        if not args.if_available:
            emit(args, {"upgraded": False, "from": fw.get("version"), "latest": fw.get("latest")},
                 f"firmware {fw.get('version')} is already the newest ({fw.get('latest')}); nothing to do")
        return
    if not confirm(args, r, f"upgrade firmware {fw.get('version')} -> {fw.get('latest')} "
                         "(the router reboots; the network drops for a few minutes)"):
        return
    history.record(r, "firmware upgrade", history.full_scope(), undoable=False)
    log = (lambda m: print(f"[{time.strftime('%H:%M:%S')}] {m}", file=sys.stderr, flush=True))
    res = r.upgrade_firmware(args.wait_timeout, args.poll, progress=None if args.json else log)
    if res.get("dry_run"):
        print(f"dry run, nothing sent ({res['from']} -> {res['latest']}):" if not args.json else "", end="")
        if args.json:
            print(json.dumps(res, ensure_ascii=False, indent=2))
        else:
            print()
            for sent in res["would_send"]:
                print(f"POST {sent['POST']}\n{json.dumps(sent['body'], ensure_ascii=False)}")
        return
    if not res.get("upgraded"):
        # The second firmware() inside the upgrade can see a change or a
        # transient error and report "nothing happened"; there is no `to` then.
        emit(args, res, f"nothing to do: {res.get('reason') or 'the upgrade did not start'}")
        return
    emit(args, res, f"firmware upgraded {res['from']} -> {res['to']} in {human_duration(res['seconds'])}")


def cmd_reboot(args, r: Router):
    if not confirm(args, r, "reboot the router now"):
        return
    history.record(r, "reboot", {}, undoable=False)
    show_write(args, r.reboot())


def cmd_call(args, r: Router):
    params = None
    if args.params is not None:
        try:
            params = json.loads(args.params)
        except json.JSONDecodeError:
            params = args.params          # a bare word such as: call portforward/get user
    kind = classify(args.method, params)
    if kind in ("write", "danger") and not (args.write or args.dry_run):
        raise IptimeError(f"{args.method} is not a read ({kind}); add --write to send it, or --dry-run to see the request")
    if kind in ("write", "danger") and not confirm(args, r, f"send {args.method}"):
        return
    if kind in ("write", "danger"):
        scope, undoable = history.raw_scope(args.method, params)
        history.record(r, "call", scope, undoable=undoable)
    resp = r.call_raw(args.method, params)
    if resp.get("dry_run"):
        show_write(args, resp)
        return
    # the raw answer can hold Wi-Fi passwords in clear (system/info, wireless/bss/show):
    # mask them unless --show-secrets, exactly like Router.system()/wifi() do
    print(json.dumps(resp if args.show_secrets else _mask(resp), ensure_ascii=False, indent=1))
    if resp.get("error"):
        err = resp["error"]
        raise ApiError(args.method, err.get("code"), err.get("message", "error"))


def cmd_methods(args):
    rows = all_methods()
    if args.kind:
        rows = [x for x in rows if x["kind"] == args.kind]
    if args.seen:
        rows = [x for x in rows if x["status"] != "bundle"]
    if args.json:
        print(json.dumps(rows, ensure_ascii=False, indent=2))
        return
    print(table(["METHOD", "KIND", "STATUS", "FIRMWARE", "NOTE"],
                [[x["method"], x["kind"], x["status"], x["firmware"], x["note"]] for x in rows]))


def cmd_checkup(args, router):
    data, korean = checkup.findings(router)
    emit(args, data, checkup.render(data, korean))


def cmd_history(args, host):
    rows = [{"id": x["id"], "timestamp": x["timestamp"], "operation": x["operation"],
             "undoable": x["undoable"], "captured": list(x["settings"]), "unavailable": x["unavailable"]}
            for x in history.entries(host)]
    emit(args, rows, table(["ID", "ATTEMPTED CHANGE", "AUTO UNDO"],
                           [[x["id"], x["operation"], "yes" if x["undoable"] else "no"] for x in rows])
         if rows else "No recorded writes for this router address.")


def cmd_backup(args, router):
    data = history.snapshot(router, "backup", history.full_scope(), undoable=False)
    print(json.dumps(data, ensure_ascii=False, indent=2))


def cmd_restore(args, router):
    undo = args.command == "undo"
    data = history.select(router.base, args.to) if undo else history.read_json(args.file)
    scope, requests = history.apply_plan(router, data, undo=undo)
    skipped = [] if undo else [g for g in history.READS if g not in data["settings"] or g not in history.RESTORABLE]
    if args.dry_run:
        preview = [_mask(router.call_raw(m, p)["would_send"]) for m, p in requests]
        lines = ["dry run, no settings changed:"]
        lines.extend(f"POST {x['POST']}\n{json.dumps(x['body'], ensure_ascii=False)}" for x in preview)
        if not preview:
            lines.append("No changes to apply.")
        if skipped:
            lines.append("Not restored: " + ", ".join(skipped))
        emit(args, {"dry_run": True, "would_send": preview, "not_restored": skipped}, "\n".join(lines))
    elif not requests:
        emit(args, {"ok": True, "applied": 0, "not_restored": skipped}, "No changes to apply." +
             (" Not restored: " + ", ".join(skipped) if skipped else ""))
    elif confirm(args, router, f"{args.command} {len(requests)} request(s) affecting {', '.join(scope)} (preview with --dry-run)"):
        entry_id = history.record(router, args.command, scope)
        send_plan(router, requests, entry_id)
        emit(args, {"ok": True, "applied": len(requests), "history_id": entry_id, "not_restored": skipped},
             f"Sent {len(requests)} request(s). Pre-change snapshot: {entry_id}." +
             (" Not restored: " + ", ".join(skipped) if skipped else ""))


HANDLERS = {"info": cmd_info, "clients": cmd_clients, "wan": cmd_wan, "wifi": cmd_wifi, "port": cmd_port,
            "dhcp": cmd_dhcp, "firmware": cmd_firmware, "remote-admin": cmd_remote_admin, "reboot": cmd_reboot,
            "call": cmd_call, "checkup": cmd_checkup, "backup": cmd_backup, "restore": cmd_restore, "undo": cmd_restore,
            "open-port": cmd_open_port, "guest-wifi": cmd_guest_wifi}


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "methods":
            cmd_methods(args)
            return 0
        if args.command == "mcp":
            from .mcp import serve
            serve(args)
            return 0
        s = config.resolve(args.host, args.user, args.config, prompt=args.command != "history")
        if args.command == "history":
            cmd_history(args, s.host)
            return 0
        with Router(s.host, s.user, s.password, timeout=args.timeout, verify_tls=not args.insecure,
                    dry_run=args.dry_run) as router:
            if args.command in ("checkup", "backup", "restore", "undo", "open-port", "guest-wifi") and router.legacy_ui:
                raise IptimeError(f"{args.command} requires the new admin UI")
            HANDLERS[args.command](args, router)
        return 0
    except (IptimeError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    except json.JSONDecodeError as exc:
        print(f"error: params are not valid JSON: {exc}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
