# Commands, changes and limits

[README](https://github.com/elfenomenokim/iptime-cli/blob/main/README.md) · [한국어](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/ko/commands.md)

## Commands

| Command | What it reads or changes |
|---|---|
| `iptime info`, `clients`, `wan`, `wifi` | Router and connection status |
| `iptime dhcp list`, `port list` | Leases, reservations and port forwarding rules |
| `iptime dhcp reserve`, `dhcp unreserve`, `port add`, `port rm` | DHCP and port forwarding settings |
| `iptime open-port NAME --device NAME-OR-IP --port N` | Forward a TCP port to a connected client, reserving its address if needed |
| `iptime guest-wifi on\|off` | Switch configured guest Wi-Fi on an active EasyMesh controller |
| `iptime remote-admin [on\|off]` | Show or switch admin access from the internet |
| `iptime firmware check`, `firmware upgrade` | Firmware state, or install the newer firmware |
| `iptime reboot` | Restart the router |
| `iptime checkup` | Read-only safety check with next steps. In Korean when `LANG` starts with `ko`. |
| `iptime history`, `undo [--to ID]` | Attempted changes, and restoring the settings from before one |
| `iptime backup`, `restore FILE` | Password-free JSON backup and restore |
| `iptime call`, `methods` | Raw API calls and their recorded status |
| `iptime mcp` | Local stdio server for MCP clients |

Add `--json` to a read command for scripts. Wi-Fi passwords stay hidden unless you add `--show-secrets`.

## Connection settings

Flags win over environment variables, which win over the config file, then the defaults (`192.168.0.1`, `admin`).

| Flag | Environment | Config key |
|---|---|---|
| `--host` | `IPTIME_HOST` | `host` |
| `--user` | `IPTIME_USER` | `user` |
| none | `IPTIME_PASSWORD` | `password` |

The config file is `~/.config/iptime-cli/config` (or under `$XDG_CONFIG_HOME`; on Windows `%APPDATA%\iptime-cli\config`). Keep it at mode 600 on macOS and Linux. `--config FILE` picks another. For an HTTPS router with a self-signed certificate, `--insecure` skips certificate checking.

## Changing settings

A change asks `[y/N]` first. Without a terminal it needs `--yes`. `--dry-run` prints the request and sends no change.

Writes go to the new admin UI only. This package's own write requests have been exercised against the bundled fake router, not yet on real hardware. Reads were checked on real firmware 16.x. `iptime methods` shows the status recorded for each API method.

```console
$ iptime open-port "Game server" --device desktop --port 25565 --dry-run
$ iptime guest-wifi off --dry-run
```

`open-port` looks up a connected client by exact IP or case-insensitive name and forwards the same TCP port from the internet to it. For an unreserved DHCP client it reserves the current address first. One undo entry covers both steps. If the second request fails, the reservation may still have applied; the error names the undo entry.

`guest-wifi` changes the guest enable flags in the shared EasyMesh Wi-Fi profile and any enabled separate band profiles. It does not create a guest network or enable EasyMesh, and is not supported on a standalone router or mesh agent. Preview passwords are masked.

## History, undo and backup

```console
$ iptime backup > router-backup.json
$ iptime history
$ iptime undo --dry-run
$ iptime restore router-backup.json --dry-run
```

Before a change, a JSON snapshot goes to `~/.local/state/iptime-cli/history/` (or under `$XDG_STATE_HOME`). If it cannot be saved, nothing is changed. Dry runs create no entry. Entries record **attempted** changes, including failed ones. `undo --to ID` restores the settings from just before that attempt, not every change since; without an ID it takes the latest attempt for that router address. `undo` and `restore` ask for confirmation too.

Undo covers user port forwards, DHCP reservations, remote admin, UPnP, enable-only Wi-Fi changes and guest Wi-Fi. Restoring a backup **replaces** user port forwards, DHCP reservations, remote admin and UPnP, and removes entries absent from the backup. Wi-Fi, WPS and DHCP server information may be in the file but is not restored from it. Passwords and vendor backup data are never saved. Stopping WPS pairing, firmware upgrades, reboots and unsupported raw writes have no automatic undo. A backup file holds private network settings; keep it local.

## Checkup

It checks the factory admin account, access from the internet, firmware, port forwards to sensitive service ports, WPS pairing, Wi-Fi encryption and UPnP, and lists what the router did not answer. The admin account check detects factory settings, not password strength. The WPS check detects a running pairing session only. Some fixes need the router's admin page.

## AI apps (MCP)

The README shows how to connect. Read tools: `info`, `clients`, `checkup`, `port_list`, `history`. Change tools: `port_add`, `port_remove`, `dhcp_reserve`, `dhcp_unreserve`, `upnp_set`, `undo`. There is no reboot, firmware or remote admin tool.

A change tool returns a preview first. The same call with `confirm: true` sends it, and the server rechecks that it still matches the preview. It cannot tell whether a person saw the preview, so keep your app's approval prompt on. Changes made this way share the CLI's history and undo.

![A change goes through preview, your yes and a saved copy of the old settings](https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.light.png)

## Scripts

The Python library ended with 0.3.2; `import iptime_cli` does not work from 0.4.0 on. Run the command and read its JSON instead:

```python
import json, subprocess

info = json.loads(subprocess.check_output(["iptime", "info", "--json"]))
print(info["firmware"]["version"])
```

`iptime call METHOD [JSON]` sends one API method. Logging in may end an admin session that is open in a browser.

## Classic admin UI

Experimental and read-only: `info`, `clients`, `wan`, `wifi`, `port list`, `dhcp list` (reservations only), `remote-admin` (view only) and `firmware check` (running build only). Most reads need IUX, which not every classic firmware has. If the sign-in screen asks for a captcha, use the browser. These were exercised on the fake router, not on classic hardware. See [firmware findings and hardware limits](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/old-admin-ui.md).

## Practise without a router

```sh
uvx --from iptime-cli==0.3.2 python -m iptime_cli.fake_router --port 18180
```

This borrows the fake router of the last Python version. In a source checkout, `cargo run --example fake_router -- --port 18180` starts the current one.

In another terminal, set `IPTIME_HOST=127.0.0.1:18180` and `IPTIME_PASSWORD=secret`. Add `--old-ui` to rehearse the classic UI. The device list is made up.

## Limits

- Only ipTIME routers. Other brands are not supported.
- Model coverage is not listed; a method can be missing on a given model or firmware.
- The new admin UI is required for changes, raw calls, checkup, backup and restore.
- `--dry-run` commands that do not connect preview new-UI requests only.

## Similar tools

Checked on 2026-12-26 from each project's README.

| Tool | Choose it when |
|---|---|
| Your router's admin page | You change something rarely and want to see every setting. |
| [iptime-mcp](https://github.com/mikusnuz/iptime-mcp) | You work only through an AI app and want a much wider catalog of operations (Node). |
| [iptime-console](https://github.com/YangTaeyoung/iptime-console) | You want a new web interface with usage history (runs from a checkout). |
| [iptime_manager](https://github.com/plplaaa2/iptime_manager) | You want the router inside Home Assistant. |
| iptime-cli | You want terminal commands, scripts or an AI app, a read-only risk check and undo, in one program. |
| An AI browser | You would rather let an agent click the admin page. It sees the whole page, and there is no request preview or saved copy to undo from. |

## Development

```sh
cargo test
```
