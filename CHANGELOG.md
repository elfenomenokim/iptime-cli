# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses `MAJOR.MINOR.PATCH`.

## [Unreleased]

## [0.4.0] - 2026-12-29

iptime-cli is now one program written in Rust. The commands, options, output, config file, saved
history and MCP tools stay the same, and so does the way to install it.

### Removed

- **`import iptime_cli` no longer works.** The last version with the Python library is **0.3.2**:
  `pip install "iptime-cli==0.3.2"`. From a script, run `iptime ... --json` instead.
- `python -m iptime_cli` and the bundled `python -m iptime_cli.fake_router`. The fake router is now
  `cargo run --example fake_router` in the source.

### Changed

- The package carries a ready program for macOS (Apple silicon, Intel), Linux (x86-64, Arm64; glibc
  2.28 or later) and Windows (x86-64). Elsewhere, such as Alpine Linux, installing builds it from
  source and needs [Rust](https://rustup.rs).
- `iptime port rm A --dry-run B` accepts names on both sides of an option.
- Help and usage-error texts are laid out differently; the exit code for wrong usage is still 2.
- An HTTPS router must offer TLS 1.2 or later with a forward-secret cipher.

### 한국어

- iptime-cli가 Rust로 만든 프로그램 하나로 바뀌었습니다. 명령어, 옵션, 출력, 설정 파일, 저장된 기록,
  MCP 도구, 설치 방법은 그대로입니다. 0.3.2로 바꾼 설정도 `iptime undo`로 되돌릴 수 있습니다.
- **`import iptime_cli`는 더 이상 되지 않습니다.** 파이썬 라이브러리가 들어 있는 마지막 버전은
  **0.3.2**입니다(`pip install "iptime-cli==0.3.2"`). 스크립트에서는 `iptime ... --json`을 실행하세요.
- 맥, 리눅스(x86-64, Arm64), 윈도우(x86-64)용 프로그램이 패키지에 들어 있습니다. 그 밖의 환경에서는
  설치할 때 소스에서 빌드하므로 [Rust](https://rustup.rs)가 필요합니다.

## [0.3.2] - 2026-12-26

### Added

- An MCP Registry manifest and release workflow for the existing `iptime mcp` server.
  Clients can use your saved router login or ask for the connection settings.

## [0.3.1] - 2026-12-26

### Fixed

- A config file that starts with a byte order mark, as some Windows editors save it, keeps its
  first line.
- A refused login now names the ID that was used and how to change it (`--user`, `IPTIME_USER`).

### Changed

- New README in English and Korean. Commands, settings and limits moved to `docs/`. The page now
  says that the write requests have only been exercised against the bundled fake router.

## [0.3.0] - 2026-12-05

### Fixed

- Read the 16.x admin-account changed flag, per-band WPS pairing status and boolean UPnP state.
  Preview the actual UI requests for stopping active WPS pairing and disabling UPnP.
  Undo supports the boolean UPnP setter and enable-only Wi-Fi writes. Active WPS pairing cannot be undone.

### Added

- A dependency-free local MCP server (`iptime mcp`) for reads and selected reversible changes.
  Writes take a matching preview followed by explicit confirmation.
- `iptime open-port NAME --device NAME-OR-IP --port N` previews and opens a TCP port, reserving a
  dynamic client's IP if needed. Both changes share one undo entry.
- `iptime guest-wifi on|off` previews and toggles configured guest networks on an active EasyMesh
  controller. Undo remembers the enable flags without storing Wi-Fi passwords.

## [0.2.0] - 2026-12-05

### Added

- Every write first saves a snapshot of the settings it changes; `iptime history` lists them and
  `iptime undo [--to ID] [--dry-run]` restores port forwards, DHCP reservations, remote admin and UPnP.
  `iptime backup` and `iptime restore FILE --dry-run` cover a full readable snapshot. A write is refused
  when its snapshot cannot be saved, and without a terminal a write needs `--yes`.
- `iptime checkup`: a read-only report in plain words (Korean under a Korean locale) with severity and
  the exact dry-run fix command, covering firmware, exposed service ports, remote admin and more.
- Experimental reads for the classic ipTIME admin UI, a local `--old-ui` fake router, and [firmware compatibility notes](docs/old-admin-ui.md). Classic writes are not supported.

## [0.1.4] - 2026-11-18

### Fixed

- A connection dropped or a body cut short while the router answers is reported as a connect error
  instead of a traceback, so the firmware-upgrade poll keeps working through the reboot.
- `firmware upgrade` reports an unknown newest version as unknown instead of claiming the router is
  already on the newest one; this holds with or without `--if-available`.
- An upgrade that ends without upgrading prints "nothing to do" with the router's reason instead of
  failing with `KeyError: 'to'`.
- `session/login`, `session/logout` and `session/update` count as writes, so `iptime call` requires
  `--write` for them and `--dry-run` no longer sends them.
- `iptime call` prints `error: <method>: <message> (code <code>)` to stderr when the router answers
  with an error, instead of exiting 1 with an empty stderr.

## [0.1.3] - 2026-11-18

### Fixed

- `iptime call` hides Wi-Fi passwords unless `--show-secrets` is set.
- A method that is not in the catalog is treated as a write, so it cannot skip the write guard with
  a name ending in `/get`, `/show` or `/config`.
- A rejected re-login during a firmware upgrade stops the upgrade and reports the error instead of
  polling until the timeout.
- `remote-admin off` clears remote HTTPS administration as well as HTTP.

## [0.1.2] - 2026-11-18

### Changed

- Documentation release: the README, the Korean README, the demo recording and the social preview
  were rewritten, and the version moved with them. No behaviour change.

## [0.1.1] - 2026-11-17

### Fixed

- The config file is found in the Windows location, and the false permission warning is gone.

## [0.1.0] - 2026-11-17

### Added

- Command-line and Python client for the firmware 16.x admin UI: clients, DHCP reservations, port
  forwards, Wi-Fi and WAN status, remote administration, firmware check.
- `iptime methods` lists every known API method with its recorded kind and status.
- Bundled fake router, so the client can be exercised without hardware.
- Wi-Fi passwords hidden by default.
