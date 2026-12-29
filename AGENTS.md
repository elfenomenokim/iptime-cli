# AGENTS.md — iptime-cli

Instructions for an AI agent asked to look at or change an ipTIME router from a terminal.

## Set up for a user

Goal: the user can run `iptime info` against their own ipTIME router. Run these steps in order.

1. Check what is present.
   - `uv --version` prints a version. If not: `curl -LsSf https://astral.sh/uv/install.sh | sh`, then open a new shell or `export PATH="$HOME/.local/bin:$PATH"`.
   - Ask which router model and firmware the user has. The classic UI has experimental read-only support; check [the supported reads](docs/old-admin-ui.md). Use the new UI for writes.
2. Install: `uv tool install iptime-cli` (one program, no other dependency). `iptime --version` prints `0.4.0` or newer.
3. Rehearse on the fake router of the last Python version before touching hardware:
   `uvx --from iptime-cli==0.3.2 python -m iptime_cli.fake_router --port 8089 &`, then
   `IPTIME_HOST=127.0.0.1:8089 IPTIME_USER=admin IPTIME_PASSWORD=secret iptime info` prints `Model            ipTIME FAKE-1000`. Stop the fake router afterwards.
4. Only the person can supply these. Ask exactly: "공유기 관리 주소(보통 192.168.0.1)와 관리자 아이디, 비밀번호를 알려주세요. 지금 공유기 관리 화면을 브라우저에 열어 두셨다면 로그인이 풀릴 수 있으니 닫아 주세요."
   Save them without printing the password: `IPTIME_HOST`, `IPTIME_USER` as environment variables, and the password in `~/.config/iptime-cli/config` (`password = ...`, `chmod 600`). Never put it in a command line, a commit or a message.
5. On the new UI, run `iptime checkup` first for read-only safety findings. Then `iptime info --json` exits 0 and prints one JSON object with `product` and `firmware`. Then `iptime clients` lists the user's devices.
6. If it fails, in this order:
   - `error: cannot reach http://...`: wrong address, or the user is not on the router's network. Ask the user; do not scan the network.
   - `error: login failed: ...`: wrong user or password. Stop after one try (a captcha or login block follows repeated failures) and ask the user to check by logging in from a browser.
   - `classic admin requests a CAPTCHA` or an unrecognized classic form: stop and use the router's browser interface. A classic IUX read error means the image may not offer that route.
   - HTTPS router with a self-signed certificate: add `--insecure` only after the user agrees.
7. Writes (`port add`, `dhcp reserve`, `remote-admin`, `reboot`, `firmware upgrade`) are not part of setup; see "Writes: always dry-run first" below.

## Repository work

- The program is one Rust crate: `src/`, with the API methods in `src/catalog.txt` and the MCP tools in `src/tools.json`; user and protocol notes: `skill/iptime-cli/SKILL.md`.
- Run from this directory with `cargo run -- --help` or `cargo run -- <command>`.
- Try read commands against the fake router: `cargo run --example fake_router -- --port 8080`, then set `IPTIME_HOST=127.0.0.1:8080` and `IPTIME_PASSWORD=secret` in another shell.
- The Python package around it only carries the program (maturin, `bindings = "bin"`): `uvx maturin build --release --locked` builds the wheel for this computer, `.github/workflows/wheels.yml` those for all platforms.
- Before a change is done: `cargo fmt`, `cargo clippy --all-targets` and `cargo test` (the tests use the fake router only).
  Do not claim router-model coverage from the fake server.
- Keep dependencies few and add no async runtime. JSON output and error lines keep the form of 0.3; `src/text.rs` holds it.
- Keep fake-router data synthetic. Never add a real router address, credential, MAC address, device name or hostname.
- Never send write calls to real hardware while testing. Writes, remote administration, firmware upgrade and reboot require the user’s exact authorization and the dry-run procedure below.

## When to use it

Use it for connected devices, DHCP reservations, port forwards, Wi-Fi/WAN/firmware reads, remote-admin settings, and toggling already configured guest Wi-Fi on an active EasyMesh controller.

Do not use it for another brand or to change Wi-Fi credentials. On the classic UI, do not attempt writes or assume IUX support based on the firmware number.

## Use

```console
$ iptime checkup                # start here; reports only checks with router evidence
$ iptime info --json            # model, firmware, latest firmware
$ iptime clients --json         # every device: ip, mac, name, wired/wireless, lease
$ iptime port list --json
$ iptime dhcp list --json
$ iptime methods --json         # every known API method, kind and status
$ iptime call <method> [params-json]
```

Every read command takes `--json` and prints one JSON value. On failure the exit code is 1 and stderr has `error: ...`.

## Local MCP

Run `iptime mcp` over stdio; it accepts the same local credential config as the CLI. Claude Code:
`claude mcp add --transport stdio iptime -- /absolute/path/to/iptime mcp`. For Claude Desktop,
use that executable as `command` and `["mcp"]` as `args` under `mcpServers.iptime` and restart Desktop.
Preview a write tool with `confirm` omitted. Show the preview to the user, get explicit approval,
then repeat with the same arguments and `confirm: true`. CLI and MCP share history and undo.

## Writes: always dry-run first

`port add|rm`, `open-port`, `dhcp reserve|unreserve`, `guest-wifi on|off`, `remote-admin on|off`,
`firmware upgrade`, `reboot`, `undo`, `restore`, and non-read `call` methods change router settings.

1. Run the command with `--dry-run` and read the printed request.
2. Show it to the user and get a yes for that exact change.
3. Run it again with `--yes` instead of `--dry-run`, then read it back (`port list`, `dhcp list`, `remote-admin`).

Writes make a password-free pre-change snapshot or stop before changing the router. `iptime history` lists attempted writes; a failed request may still have a snapshot. Use `iptime undo [--to ID] --dry-run` to see how to restore the affected settings, and get the same exact-change authorization before applying it. Undo is not available for all writes. For a broader preview, export with `iptime backup > router-backup.json` and run `iptime restore router-backup.json --dry-run`; supported sections are replaced, not merged.

`iptime firmware check --json` is a read. `firmware upgrade` reboots the router and drops the network for a few minutes (a person should run it by hand at a quiet time; never schedule it). Do not run `reboot`, `firmware upgrade` or `remote-admin on` without the user asking for exactly that. `remote-admin on` opens the admin page to the internet.

## Things to know

- Logging in can end a browser admin session the user has open. Say so before you connect to a router someone may be using.
- Wi-Fi passwords are hidden unless `--show-secrets` is given. Do not print them into logs or messages.
- Do not retry a failed login in a loop; the router can ask for a captcha or block logins. Stop and report the error text.
- `iptime call` refuses methods that are not reads unless `--write` is given; use `iptime methods --kind write` to see them. Unknown methods count as writes.
- Do not paste real MAC addresses, IPs or device names of the user's network into public places.

## Verify

1. The command exited 0.
2. For a write: read the state again and check the change is there.
3. If the router was unreachable, say so; do not guess its state.

## Code Review Rules

A change is a real defect when it:

- lets a write method run without `--yes`, or makes `--dry-run` send the change.
- puts a flag, JSON field or exit code out of step with the README, or makes a read print more than one JSON value.
- loses the `error: ...` stderr line or the exit code 1 on failure.
- makes the installed program need anything besides itself, or changes the saved history so that older entries cannot be undone.
- commits a real router address, credential, MAC address, device name or hostname.
- prints a Wi-Fi password without `--show-secrets`, or retries a failed login in a loop.
- treats an unknown API method as a read.

Not defects: wording, formatting, comment style, requested extra tests, or a renamed helper.
