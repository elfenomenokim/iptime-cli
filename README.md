<div align="center">

<img src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/logo.svg" width="96" height="96" alt="iptime-cli: a router reached from a terminal">

# iptime-cli

[한국어](README.ko.md)

An unofficial CLI and Python library for ipTIME routers. Supports the new admin UI, with experimental read-only support for the classic UI.

Python 3.9+ · no dependencies

[![pypi](https://img.shields.io/pypi/v/iptime-cli?label=pypi)](https://pypi.org/project/iptime-cli/)
[![license](https://img.shields.io/github/license/elfenomenokim/iptime-cli)](https://github.com/elfenomenokim/iptime-cli/blob/main/LICENSE)

[Install](#install) · [Quick start](#quick-start) · [Why](#why)

</div>

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-dark.gif">
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-light.gif">
  <img alt="iptime-cli lists made-up router clients and previews a port-forwarding change" src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-light.gif">
</picture>
</p>

<!-- x-post -->

## Install

```console
$ pipx install iptime-cli
$ uv tool install iptime-cli
```

Python 3.9 or newer. The package uses only the standard library.

## Quick start

Set `IPTIME_HOST`, `IPTIME_USER` and `IPTIME_PASSWORD`, or save them in the config file. Try the commands below against the bundled fake router before connecting real hardware.

```console
$ iptime clients
IP            MAC                NAME        LINK          LEASE LEFT  RESERVED
192.168.0.10  AA:BB:CC:00:00:01  desktop     lan2 wired    static
192.168.0.11  AA:BB:CC:00:00:02  nas         lan4 wired    22h 13m     yes
192.168.0.20  AA:BB:CC:00:00:03  laptop      5g.1 -48 dBm  1h 46m

$ iptime info
Model            ipTIME FAKE-1000
Firmware         16.000  (built 2026.01.01 00:00:00)
Latest firmware  16.010  (update available)
Uptime           1d 2h 3m
LAN              192.168.0.1 / 255.255.255.0
DHCP pool        192.168.0.2 - 192.168.0.254
WAN              dhcp 203.0.113.7  gateway 203.0.113.1  up
WAN link         1000f

$ iptime port add "Game server" --target 192.168.0.10 --ext 25565 --dry-run
dry run, nothing sent:
POST http://127.0.0.1:18180/cgi/service.cgi
{"method": "portforward/add", "params": {"name": "Game server", "active": true, "protocol": "tcp", "target": "192.168.0.10", "src": {"start": 25565}, "dst": {"start": 25565}}}
```

The fake router serves fixed, invented devices on localhost. Start it with `python -m iptime_cli.fake_router --port 18180`, then set `IPTIME_HOST=127.0.0.1:18180` and `IPTIME_PASSWORD=secret`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.light.svg">
  <img alt="iptime-cli sends commands to the router API and returns readable output; dry-run previews a write" src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.light.svg">
</picture>

## Why

The new admin UI talks to the router through a JSON endpoint. `iptime-cli` uses that endpoint for terminal commands and Python calls. On the classic admin UI, it uses separate read-only CGI routes. Other router brands are not supported.

Read commands do not change router settings. Write commands show a confirmation or accept `--dry-run`; in non-interactive use they require `--yes`. Login may end an admin session open in a browser. A firmware upgrade reboots the router and interrupts the network.

## Commands

| Command | Reads or changes |
|---|---|
| `iptime info`, `clients`, `wan`, `wifi` | Router and connection status |
| `iptime dhcp list`, `port list` | Existing leases, reservations and forwarding rules |
| `iptime dhcp reserve`, `port add`, `port rm` | DHCP and forwarding settings |
| `iptime remote-admin`, `firmware check` | Remote access and firmware status |
| `iptime checkup` | Read-only safety findings and suggested fixes; Korean when `LANG` starts with `ko` |
| `iptime history`, `iptime undo [--to ID] --dry-run` | List attempted writes and preview reverting one |
| `iptime backup`, `iptime restore FILE --dry-run` | Export password-free JSON and preview restoring supported settings |
| `iptime call`, `iptime methods` | Raw API methods and their recorded status |

Add `--json` to read commands for scripts. Wi-Fi passwords are hidden unless you pass `--show-secrets`. The Python API starts with `Router(host, user, password).call(method, params)`.

## Check before changing settings

Start with `iptime checkup`. It skips checks the router cannot answer. Some fixes require the router's admin page; where the CLI supports a fix, the report gives a preview command. Show the preview to the person before applying the change.

```console
$ iptime backup > router-backup.json
$ iptime history
$ iptime undo --dry-run
$ iptime restore router-backup.json --dry-run
```

Before a write, iptime-cli saves a timestamped JSON snapshot in `~/.local/state/iptime-cli/history/` (or under `$XDG_STATE_HOME`). If it cannot save the snapshot, it stops before writing. Dry runs do not create history entries. Entries record **attempted** changes, including requests that fail. `undo --to ID` restores the settings from just before that attempt, not every change since then; without an ID it selects the latest attempt for that router address. Both `undo` and `restore` require the normal write confirmation.

Undo covers supported user port forwards, DHCP reservations, remote admin settings and UPnP. Restoring a backup **replaces** these supported settings, including removing entries absent from the backup. Wi-Fi, WPS and DHCP server information is included when readable but is not restored. Passwords and opaque vendor backup data are never saved. Firmware updates, reboots and unsupported raw writes do not have automatic undo. Backup files still contain private network settings; keep them local.

## Limits

The new admin UI is the supported path for writes, raw API calls, checkup and backup/restore. `--dry-run` commands that do not connect can only preview new-UI requests.

**Experimental classic UI:** `info`, `clients`, `wan`, `wifi`, `port list`, `dhcp list` (reservations only), `remote-admin` (view only), and `firmware check` (running build only) use data available on the old screens. Most reads require IUX, which is not present in all classic firmware. If the sign-in screen requires a CAPTCHA, use the browser. Use `python -m iptime_cli.fake_router --old-ui` to rehearse locally. See [firmware findings and hardware limits](docs/old-admin-ui.md); these commands were exercised on the fake, not on classic hardware.

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the fake router, the regression tests and the review process.

## License

MIT. This unofficial project is not affiliated with, endorsed by or supported by EFM Networks. ipTIME is its trademark.
