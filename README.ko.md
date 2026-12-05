<div align="center">

<img src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/logo.svg" width="96" height="96" alt="터미널에서 접속하는 공유기 아이콘">

# iptime-cli

[English](README.md)

ipTIME 공유기를 터미널과 파이썬에서 관리하는 비공식 CLI·라이브러리입니다. 새 관리자 화면을 지원하며, 구형 화면은 조회만 실험적으로 지원합니다.

Python 3.9+ · no dependencies

[![pypi](https://img.shields.io/pypi/v/iptime-cli?label=pypi)](https://pypi.org/project/iptime-cli/)
[![license](https://img.shields.io/github/license/elfenomenokim/iptime-cli)](https://github.com/elfenomenokim/iptime-cli/blob/main/LICENSE)

[설치](#설치) · [빠르게 써 보기](#빠르게-써-보기) · [이 도구가 하는 일](#이-도구가-하는-일)

</div>

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-dark.gif">
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-light.gif">
  <img alt="가짜 공유기의 접속 기기를 확인하고 포트포워딩 변경 요청을 미리 봅니다" src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-light.gif">
</picture>
</p>

## 설치

```console
$ pipx install iptime-cli
$ uv tool install iptime-cli
```

Python 3.9 이상이면 됩니다. 표준 라이브러리만 사용합니다.

## 빠르게 써 보기

`IPTIME_HOST`, `IPTIME_USER`, `IPTIME_PASSWORD`를 지정하거나 설정 파일에 저장하세요. 실제 공유기에 연결하기 전에 함께 들어 있는 가짜 공유기로 명령을 익힐 수 있습니다.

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

가짜 공유기는 localhost에서 지어낸 기기 목록을 제공합니다. `python -m iptime_cli.fake_router --port 18180`으로 띄운 뒤 `IPTIME_HOST=127.0.0.1:18180`, `IPTIME_PASSWORD=secret`을 설정하세요.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.dark.ko.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.light.ko.svg">
  <img alt="iptime-cli가 공유기 API에 명령을 보내고 결과를 보여 주며, dry-run은 변경 요청을 미리 확인합니다" src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.light.ko.svg">
</picture>

## 이 도구가 하는 일

새 관리자 화면은 JSON 엔드포인트로 공유기와 통신합니다. `iptime-cli`는 같은 엔드포인트를 명령과 파이썬 호출에 씁니다. 구형 관리자 화면에서는 별도의 CGI로 설정을 조회합니다. 다른 브랜드 공유기는 지원하지 않습니다.

조회 명령은 설정을 바꾸지 않습니다. 변경 명령은 실행 전 확인을 받거나 `--dry-run`으로 요청만 보여 줍니다. 터미널이 없는 환경에서는 `--yes`가 있어야 변경합니다. 로그인하면 브라우저 관리자 세션이 끝날 수 있습니다. 펌웨어 업그레이드 중에는 공유기가 재부팅되어 네트워크가 끊깁니다.

## 명령

| 명령 | 조회하거나 바꾸는 항목 |
|---|---|
| `iptime info`, `clients`, `wan`, `wifi` | 공유기와 연결 상태 |
| `iptime dhcp list`, `port list` | 임대, 고정 할당, 포트포워딩 규칙 |
| `iptime dhcp reserve`, `port add`, `port rm` | DHCP·포트포워딩 설정 |
| `iptime remote-admin`, `firmware check` | 원격 관리와 펌웨어 상태 |
| `iptime checkup` | 설정 변경 없이 보안 점검과 조치 안내. `LANG`이 `ko`로 시작하면 한국어로 표시 |
| `iptime history`, `iptime undo [--to ID] --dry-run` | 변경 시도 이력 조회와 되돌리기 미리 보기 |
| `iptime backup`, `iptime restore FILE --dry-run` | 비밀번호 없는 JSON 백업과 복원 미리 보기 |
| `iptime call`, `iptime methods` | API 메서드 호출과 기록된 상태 |

조회 명령에 `--json`을 붙이면 스크립트에서 읽기 편한 JSON을 받습니다. 와이파이 비밀번호는 `--show-secrets`를 줘야 보입니다. 파이썬 API는 `Router(host, user, password).call(method, params)`로 시작합니다.

## 설정을 바꾸기 전에

`iptime checkup`부터 실행하세요. 공유기가 정보를 주지 않는 항목은 따로 표시합니다. 명령으로 조치할 수 있으면 미리 보기 명령을 보여 줍니다. 나머지는 공유기 관리 화면에서 바꾸세요. 실제 변경 전에 미리 보기를 사용자에게 보여 주세요.

```console
$ iptime backup > router-backup.json
$ iptime history
$ iptime undo --dry-run
$ iptime restore router-backup.json --dry-run
```

변경 전에 `~/.local/state/iptime-cli/history/`(또는 `$XDG_STATE_HOME` 아래)에 시간과 설정을 JSON으로 저장합니다. 저장하지 못하면 공유기 설정을 바꾸지 않습니다. 미리 보기만 하면 이력이 남지 않습니다. 이력에는 실패한 요청도 **변경 시도**로 남습니다. `undo --to ID`는 해당 시도 직전의 설정으로 되돌립니다. ID가 없으면 이 공유기 주소의 마지막 시도를 선택합니다. `undo`와 `restore`도 실제 실행 전에 확인이 필요합니다.

사용자가 만든 포트포워딩 규칙, DHCP 고정 할당, 원격 관리, UPnP 설정을 되돌릴 수 있습니다. 백업에서 복원하면 이 항목들을 **교체**하므로 백업에 없는 항목은 삭제합니다. 와이파이, WPS, DHCP 서버 설정은 읽을 수 있을 때 저장하지만 복원하지 않습니다. 비밀번호와 제조사 전용 백업 데이터는 저장하지 않습니다. 펌웨어 업데이트, 재부팅, 지원하지 않는 API 변경은 자동으로 되돌릴 수 없습니다. 백업에는 내부 네트워크 설정이 있으므로 로컬에 보관하세요.

## 지원 범위

설정 변경, API 직접 호출, 보안 점검, 백업과 복원은 새 관리자 화면이 필요합니다. 공유기에 연결하지 않는 `--dry-run`은 새 화면용 요청만 보여 줍니다.

**구형 관리자 화면(실험적 지원):** `info`, `clients`, `wan`, `wifi`, `port list`, `dhcp list`(고정 할당만), `remote-admin`(조회만), `firmware check`(설치 버전만)를 지원합니다. 대부분의 조회는 구형 모바일 관리 화면인 IUX가 있어야 합니다. 로그인 화면에서 보안 문자를 요구하면 브라우저를 사용하세요. `python -m iptime_cli.fake_router --old-ui`로 연습할 수 있습니다. 가짜 공유기에서 확인했으며 구형 실기기에서는 확인하지 않았습니다. [펌웨어 분석과 실기기 확인 범위](docs/old-admin-ui.md)를 참고하세요.

## 기여

이슈와 풀 리퀘스트를 환영합니다. 가짜 공유기, 회귀 테스트, 리뷰 방식은 [CONTRIBUTING.md](CONTRIBUTING.md)에 있습니다.

## 라이선스

MIT입니다. EFM Networks와 관계가 없으며 보증하거나 지원하지 않습니다. ipTIME은 해당 회사의 상표입니다.
