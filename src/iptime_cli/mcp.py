"""Local MCP server: newline-delimited JSON-RPC on stdin/stdout."""
from __future__ import annotations

import io
import ipaddress
import json
import sys
from contextlib import redirect_stderr, redirect_stdout

from . import __version__
from .client import IptimeError, normalize_mac

PROTOCOLS = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")
TEXT = {"type": "string", "minLength": 1}
PORT = {"type": "integer", "minimum": 1, "maximum": 65535}
BOOL = {"type": "boolean"}
CONFIRM = {**BOOL, "default": False,
           "description": "Set true only after a matching preview and explicit user approval."}


def ipv4(value):
    return str(ipaddress.IPv4Address(value))


def tool(description, argv, properties=None, required=(), *, write=False):
    schema = {"type": "object", "properties": dict(properties or {}), "additionalProperties": False}
    if write:
        schema["properties"]["confirm"] = CONFIRM
        description += " Preview first with confirm omitted; then ask the user before confirming."
    if required:
        schema["required"] = list(required)
    return {"description": description, "inputSchema": schema,
            "annotations": {"readOnlyHint": not write}}, argv


TOOLS = {
    "info": tool("Read model, firmware and network status.", lambda a: ["info"]),
    "clients": tool("List connected devices and DHCP lease information.", lambda a: ["clients"]),
    "checkup": tool("Read router safety findings and suggested fixes.", lambda a: ["checkup"]),
    "port_list": tool("List manual or UPnP port forwards.",
                      lambda a: ["port", "list"] + (["--upnp"] if a.get("upnp") else []), {"upnp": BOOL}),
    "history": tool("List locally recorded router write attempts.", lambda a: ["history"]),
    "port_add": tool("Add a TCP or UDP port forward.",
                     lambda a: ["port", "add", f"--target={ipv4(a['target'])}", f"--ext={a['port']}",
                                f"--proto={a.get('protocol', 'tcp')}", "--", a["name"]],
                     {"name": TEXT, "target": TEXT, "port": PORT,
                      "protocol": {**TEXT, "enum": ["tcp", "udp", "tcpudp"]}},
                     ("name", "target", "port"), write=True),
    "port_remove": tool("Remove a port forward by name.", lambda a: ["port", "rm", "--", a["name"]],
                        {"name": TEXT}, ("name",), write=True),
    "dhcp_reserve": tool("Reserve a LAN IPv4 address for a MAC address.",
                         lambda a: ["dhcp", "reserve", f"--name={a.get('name', 'iptime-cli')}",
                                    "--", normalize_mac(a["mac"]), ipv4(a["ip"])],
                         {"mac": TEXT, "ip": TEXT, "name": TEXT}, ("mac", "ip"), write=True),
    "dhcp_unreserve": tool("Remove a DHCP reservation.",
                           lambda a: ["dhcp", "unreserve", "--", normalize_mac(a["mac"])],
                           {"mac": TEXT}, ("mac",), write=True),
    "upnp_set": tool("Switch UPnP on or off.",
                     lambda a: ["call", "upnp/config", json.dumps(a["enabled"]), "--write"],
                     {"enabled": BOOL}, ("enabled",), write=True),
    "undo": tool("Undo a past write attempt (latest by default).",
                 lambda a: ["undo"] + ([f"--to={a['id']}"] if "id" in a else []), {"id": TEXT}, write=True),
}


def validate(schema, args):
    props = schema["properties"]
    if not isinstance(args, dict) or args.keys() - props.keys() or set(schema.get("required", ())) - args.keys():
        raise IptimeError("missing or unrecognized tool arguments")
    for name, val in args.items():
        spec = props[name]
        valid = (type(val) is bool if spec["type"] == "boolean" else
                 type(val) is int and spec["minimum"] <= val <= spec["maximum"] if spec["type"] == "integer" else
                 isinstance(val, str) and bool(val.strip()) and val in spec.get("enum", (val,)))
        if not valid:
            raise IptimeError(f"invalid tool argument: {name}")


def result(text, *, error=False):
    return {"content": [{"type": "text", "text": text}], **({"isError": True} if error else {})}


def cli(common, argv, *flags):
    from .cli import main

    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        try:
            exit_code = main([*common, "--json", *flags, *argv])
        except SystemExit as exc:
            exit_code = exc.code
            if isinstance(exc.code, str):
                print(exc.code, file=err)
    if exit_code:
        raise IptimeError(err.getvalue().strip() or "command failed")
    return out.getvalue().strip()


class Server:
    def __init__(self, common):
        self.common = common
        self.pending = None

    def call(self, params):
        name = params.get("name")
        if not isinstance(name, str) or name not in TOOLS:
            return result("unknown tool", error=True)
        spec, make_argv = TOOLS[name]
        args = params.get("arguments", {})
        try:
            validate(spec["inputSchema"], args)
            argv = make_argv(args)
            if spec["annotations"]["readOnlyHint"]:
                return result(cli(self.common, argv))
            previous = self.pending
            self.pending = None
            preview = cli(self.common, argv, "--dry-run")
            if not args.get("confirm"):
                self.pending = (argv, preview)
                return result(preview)
            if previous != (argv, preview):
                raise IptimeError("no matching current preview; preview again and get explicit user approval")
            return result(cli(self.common, argv, "--yes"))
        except (IptimeError, OSError, ValueError) as exc:
            return result(str(exc), error=True)

    def dispatch(self, method, params):
        if method == "initialize":
            version = params.get("protocolVersion")
            return {"protocolVersion": version if version in PROTOCOLS else PROTOCOLS[0],
                    "capabilities": {"tools": {}}, "serverInfo": {"name": "iptime-cli", "version": __version__}}
        if method == "ping":
            return {}
        if method == "tools/list":
            return {"tools": [{"name": name, **spec} for name, (spec, _) in TOOLS.items()]}
        if method == "tools/call":
            return self.call(params)
        raise KeyError(method)

    def receive(self, line):
        def error(code, message, request_id=None):
            return {"jsonrpc": "2.0", "id": request_id, "error": {"code": code, "message": message}}

        try:
            request = json.loads(line)
        except ValueError:
            return error(-32700, "Parse error")
        if not isinstance(request, dict) or request.get("jsonrpc") != "2.0" or not isinstance(request.get("method"), str):
            return error(-32600, "Invalid request")
        if "id" not in request:
            return None  # notifications never run tools or get responses
        request_id, params = request["id"], request.get("params", {})
        if type(request_id) not in (str, int):
            return error(-32600, "Invalid request")
        if not isinstance(params, dict):
            return error(-32602, "Invalid params", request_id)
        try:
            data = self.dispatch(request["method"], params)
        except KeyError:
            return error(-32601, "Method not found", request_id)
        return {"jsonrpc": "2.0", "id": request_id, "result": data}


def serve(args):
    common = [f"--timeout={args.timeout}"]
    common.extend(f"--{key}={getattr(args, key)}" for key in ("host", "user", "config") if getattr(args, key))
    if args.insecure:
        common.append("--insecure")
    server = Server(common)
    for line in sys.stdin:
        response = server.receive(line)
        if response is not None:
            print(json.dumps(response), flush=True)
