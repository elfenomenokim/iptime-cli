---
name: iptime-cli
description: Read or change a home ipTIME router from the terminal (new UI; experimental reads on classic UI). Covers connected devices, DHCP, port forwarding, Wi-Fi, WAN, and remote admin.
---

# iptime-cli

Unofficial CLI for ipTIME routers. The new admin UI supports reads and writes; the classic UI has [experimental read-only support](../../docs/old-admin-ui.md). Install with `pipx install iptime-cli`; address and credentials come from `IPTIME_HOST`, `IPTIME_USER`, `IPTIME_PASSWORD` or `~/.config/iptime-cli/config`.

## Reads (safe)

```console
iptime info --json
iptime clients --json
iptime wan --json
iptime wifi --json
iptime port list --json
iptime dhcp list --json
iptime remote-admin --json
iptime firmware check --json
iptime checkup
iptime history
```

## Writes (change the real router)

`iptime port add NAME --target IP --ext PORT [--int PORT] [--proto tcp|udp|tcpudp]`, `iptime port rm NAME`, `iptime dhcp reserve MAC IP [--name N]`, `iptime dhcp unreserve MAC`, `iptime remote-admin on|off`, `iptime firmware upgrade`, `iptime reboot`.

Use `iptime open-port NAME --device NAME-OR-IP --port N` for a forward that also reserves an unreserved DHCP address, and `iptime guest-wifi on|off` on an active EasyMesh controller. See the README to connect `iptime mcp` to Claude Desktop or Claude Code. Its writes require a matching preview and explicit `confirm: true`.

Writes require the new admin UI. Always: run with `--dry-run`, show the request to the user, get a yes, run again with `--yes`, then read the state back. `firmware upgrade` and `reboot` drop the network for minutes. Never run `reboot`, `firmware upgrade` or `remote-admin on` unless the user asked for exactly that.

## Cautions

- Logging in can end the user's open browser admin session.
- Wi-Fi passwords stay hidden unless `--show-secrets`; do not print them.
- Do not loop on a failed login (captcha / lockout risk).
- Do not copy the user's real MACs, IPs or device names into public text.

Full instructions: `AGENTS.md`.
