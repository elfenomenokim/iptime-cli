<div align="center">

<img src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/logo.svg" width="96" height="96" alt="A router reached from a terminal">

# iptime-cli

**Ask Claude to look after your ipTIME router. It shows you a change before making it.**

[한국어](https://github.com/elfenomenokim/iptime-cli/blob/main/README.ko.md) · [Connect](#connect) · [Commands](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/commands.md) · [Similar tools](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/commands.md#similar-tools)

[![PyPI](https://img.shields.io/pypi/v/iptime-cli)](https://pypi.org/project/iptime-cli/) [![license](https://img.shields.io/github/license/elfenomenokim/iptime-cli)](https://github.com/elfenomenokim/iptime-cli/blob/main/LICENSE)

</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-dark.gif">
    <img src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-light.gif" width="880" alt="On a fake router: a check finds a risky setting, the fix is previewed and applied, then undone from history">
  </picture>
</p>

ipTIME is a home router brand common in Korea, with an admin page in your browser. iptime-cli does that page's everyday jobs from a terminal or an AI app. It is not made by ipTIME. Changing settings has not yet been tried on a real router, so start with previews.

Try asking Claude:

- "Check my router for risky settings."
- "Which devices are on my network right now?"
- "Open port 25565 to my desktop. Show me what you will send first."

## Why

- **It starts with what is risky.** A read-only check looks at the factory admin account, access from the internet, UPnP, Wi-Fi encryption, firmware and more.
- **There is a way back.** The settings are saved on your computer before a change, and no save means no change. `iptime undo` puts back port forwards and address reservations.
- **You stop hunting through menus.** Ask in words, or run one command.
- **The tool talks only to your router.** There is no server in between, and it is one program with nothing else to install.

## Install

With [uv](https://docs.astral.sh/uv/getting-started/installation/) it is one line. `pipx install iptime-cli` also works. The package holds a ready program for macOS, Linux and 64-bit Windows.

```sh
uv tool install iptime-cli
```

`iptime --version` prints a version when it is ready. If the command is not found, run `uv tool update-shell` and open a new terminal.

**From 0.4.0 this is a Rust program, not a Python library: `import iptime_cli` no longer works.** The last version with the library is 0.3.2 (`pip install "iptime-cli==0.3.2"`). The commands, config file and saved history are the same.

## Connect

**1. Check the router,** from a computer on its network.

```sh
iptime checkup
```

It asks for the admin password and lists anything worth fixing. If your ID is not `admin`, run `iptime --user YOURID checkup`; if the router is not at `192.168.0.1`, add `--host ADDRESS`. An admin page open in your browser may be logged out.

**2. Save the login,** because an AI app cannot type a password for you.

```sh
mkdir -p ~/.config/iptime-cli
touch ~/.config/iptime-cli/config
chmod 600 ~/.config/iptime-cli/config
```

Open that file in an editor (on macOS, `open -e ~/.config/iptime-cli/config`) and write your own values. On Windows, create it in PowerShell:

```powershell
mkdir -Force $env:APPDATA\iptime-cli
New-Item $env:APPDATA\iptime-cli\config
notepad $env:APPDATA\iptime-cli\config
```

The password is stored there as plain text, so a program or AI agent that can read your files can read it. Never paste it into a chat.

```ini
host = 192.168.0.1
user = admin
password = your-admin-password
```

**3. Add it to your agent.** If you installed with `pipx`, put the full path of `iptime` where these say `uvx --from iptime-cli iptime`.

```sh
# Claude Code
claude mcp add --scope user iptime -- uvx --from iptime-cli iptime mcp

# Codex
codex mcp add iptime -- uvx --from iptime-cli iptime mcp
```

For Claude Desktop, open Settings → Developer → Edit Config, add this and restart the app. If it cannot find `uvx`, use the full path from `command -v uvx` (`where uvx` on Windows).

```json
{
  "mcpServers": {
    "iptime": { "command": "uvx", "args": ["--from", "iptime-cli", "iptime", "mcp"] }
  }
}
```

**4. Open a new conversation and ask.** "Check my router for risky settings."

## Before you use it

- **Changing settings has only been tested on a fake router so far.** Reading was checked on real 16.x firmware. Preview your first change with `--dry-run`, then confirm it in the admin page.
- It is built for the new admin UI, the one with `/ui/` in its address. The classic UI has experimental read-only support that has not been tried on real hardware.
- A reboot, a firmware upgrade and stopping WPS cannot be undone. The first two drop your network for a while.
- With an AI app, results such as device names, IP and MAC addresses reach that AI service. Do not set the port, address, UPnP and undo tools to "always allow": they require a preview, but cannot tell whether a person approved it.
- Repeated wrong passwords can make the router ask for a captcha or block logins for a while.

[All commands and limits](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/commands.md) · [Changes](https://github.com/elfenomenokim/iptime-cli/blob/main/CHANGELOG.md) · [Contributing](https://github.com/elfenomenokim/iptime-cli/blob/main/CONTRIBUTING.md)

MCP Registry name: `mcp-name: io.github.elfenomenokim/iptime-cli`

---

If it saved you a trip through the router menus, a star helps the next person find it. Not working on your model? [Open an issue](https://github.com/elfenomenokim/iptime-cli/issues) with the model and firmware version.

[MIT](https://github.com/elfenomenokim/iptime-cli/blob/main/LICENSE) · An independent project, not affiliated with EFM Networks. ipTIME is its trademark.

[![iptime-cli on Glama](https://glama.ai/mcp/servers/elfenomenokim/iptime-cli/badges/score.svg)](https://glama.ai/mcp/servers/elfenomenokim/iptime-cli)
