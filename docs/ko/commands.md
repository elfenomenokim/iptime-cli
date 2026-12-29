<!-- language-check: allow — public Korean documentation -->
# 명령어, 설정 변경, 한계

[README](https://github.com/elfenomenokim/iptime-cli/blob/main/README.ko.md) · [English](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/commands.md)

## 명령어

| 명령 | 보거나 바꾸는 것 |
|---|---|
| `iptime info`, `clients`, `wan`, `wifi` | 공유기와 연결 상태 |
| `iptime dhcp list`, `port list` | 임대, 고정 할당, 포트포워딩 규칙 |
| `iptime dhcp reserve`, `dhcp unreserve`, `port add`, `port rm` | DHCP와 포트포워딩 설정 |
| `iptime open-port 이름 --device 기기이름또는IP --port N` | 연결된 기기로 TCP 포트를 열고, 필요하면 주소를 고정 |
| `iptime guest-wifi on\|off` | 작동 중인 EasyMesh 컨트롤러의 게스트 와이파이 켜기·끄기 |
| `iptime remote-admin [on\|off]` | 인터넷에서 관리 화면 접속 허용 여부 보기·바꾸기 |
| `iptime firmware check`, `firmware upgrade` | 펌웨어 확인, 새 펌웨어 설치 |
| `iptime reboot` | 공유기 다시 켜기 |
| `iptime checkup` | 읽기만 하는 보안 점검과 조치 안내. `LANG`이 `ko`로 시작하면 한국어 |
| `iptime history`, `undo [--to ID]` | 바꾼 기록 보기, 바꾸기 전 설정으로 되돌리기 |
| `iptime backup`, `restore 파일` | 비밀번호 없는 JSON 백업과 복원 |
| `iptime call`, `methods` | API 직접 호출과 확인 상태 |
| `iptime mcp` | AI 앱용 로컬 서버 |

조회 명령에 `--json`을 붙이면 스크립트에서 쓰기 좋은 JSON이 나옵니다. 와이파이 비밀번호는 `--show-secrets`를 붙여야 보입니다.

## 접속 설정

옵션, 환경 변수, 설정 파일, 기본값(`192.168.0.1`, `admin`) 순서로 적용됩니다.

| 옵션 | 환경 변수 | 설정 파일 |
|---|---|---|
| `--host` | `IPTIME_HOST` | `host` |
| `--user` | `IPTIME_USER` | `user` |
| 없음 | `IPTIME_PASSWORD` | `password` |

설정 파일은 `~/.config/iptime-cli/config`(또는 `$XDG_CONFIG_HOME` 아래, 윈도우는 `%APPDATA%\iptime-cli\config`)입니다. 맥과 리눅스에서는 권한을 600으로 두세요. `--config 파일`로 다른 파일을 고를 수 있습니다. 자체 서명 인증서를 쓰는 HTTPS 공유기는 `--insecure`로 인증서 확인을 건너뜁니다.

## 설정 바꾸기

바꾸기 전에 `[y/N]`을 묻습니다. 터미널이 없는 환경에서는 `--yes`가 있어야 바꿉니다. `--dry-run`은 보낼 요청만 보여 주고 바꾸지 않습니다.

변경은 새 관리자 화면에서만 됩니다. 이 도구의 변경 요청은 함께 들어 있는 가짜 공유기에서 확인했고 실기기에서는 아직 확인하지 않았습니다. 조회는 16.x 펌웨어 실기기에서 확인했습니다. API별 확인 상태는 `iptime methods`에 나옵니다.

```console
$ iptime open-port "Game server" --device desktop --port 25565 --dry-run
$ iptime guest-wifi off --dry-run
```

`open-port`는 연결된 기기를 IP나 이름(대소문자 구분 없음)으로 찾아, 외부 TCP 포트를 그 기기의 같은 포트로 보냅니다. 주소가 고정되지 않은 기기는 먼저 지금 주소를 고정합니다. 두 변경은 한 번에 되돌립니다. 두 번째 요청이 실패해도 주소 고정은 적용됐을 수 있고, 오류에 되돌릴 기록 번호가 나옵니다.

`guest-wifi`는 EasyMesh 공통 와이파이 설정과, 따로 켜 둔 대역 설정의 게스트 사용 여부를 바꿉니다. 게스트 네트워크를 새로 만들거나 EasyMesh를 켜지는 않습니다. 단독 공유기와 EasyMesh 에이전트에서는 안 됩니다. 미리 보기의 비밀번호는 가려집니다.

## 기록, 되돌리기, 백업

```console
$ iptime backup > router-backup.json
$ iptime history
$ iptime undo --dry-run
$ iptime restore router-backup.json --dry-run
```

바꾸기 전 설정을 `~/.local/state/iptime-cli/history/`(또는 `$XDG_STATE_HOME` 아래)에 JSON으로 저장합니다. 저장하지 못하면 바꾸지 않습니다. 미리 보기는 기록하지 않습니다. 실패한 요청도 **변경 시도**로 남습니다. `undo --to ID`는 그 시도 직전 설정으로 돌립니다(그 뒤의 모든 변경을 되돌리는 것은 아닙니다). ID가 없으면 그 공유기의 마지막 시도를 고릅니다. `undo`와 `restore`도 실행 전에 확인합니다.

포트포워딩, DHCP 고정 할당, 원격 관리, UPnP, 와이파이 켜기·끄기, 게스트 와이파이를 되돌릴 수 있습니다. 백업 복원은 포트포워딩, DHCP 고정 할당, 원격 관리, UPnP를 **교체**하며, 백업에 없는 항목은 지웁니다. 와이파이, WPS, DHCP 서버 설정은 파일에 들어갈 수 있지만 그 파일로 복원하지는 않습니다. 비밀번호와 제조사 전용 백업 데이터는 저장하지 않습니다. WPS 연결 중지, 펌웨어 업데이트, 재부팅, 지원하지 않는 직접 호출은 자동으로 되돌릴 수 없습니다. 백업 파일에는 내부 네트워크 설정이 있으니 밖에 올리지 마세요.

## 보안 점검

관리자 계정 초기 상태, 인터넷에서의 접속, 펌웨어, 민감한 서비스 포트를 여는 포트포워딩, WPS 연결 대기, 와이파이 암호 방식, UPnP를 확인하고, 공유기가 답하지 않은 항목은 따로 알려 줍니다. 계정은 초기 상태인지만 보고 비밀번호 강도는 보지 않습니다. WPS는 지금 대기 중인지만 봅니다. 어떤 조치는 관리 화면에서 해야 합니다.

## AI 앱에서 쓰기 (MCP)

연결 방법은 README에 있습니다. 조회 도구는 `info`, `clients`, `checkup`, `port_list`, `history`, 변경 도구는 `port_add`, `port_remove`, `dhcp_reserve`, `dhcp_unreserve`, `upnp_set`, `undo`입니다. 재부팅, 펌웨어, 원격 관리 도구는 없습니다.

변경 도구는 먼저 미리 보기를 돌려줍니다. 같은 요청에 `confirm: true`를 붙이면 보내며, 서버는 미리 보기와 여전히 같은지 확인합니다. 사람이 미리 보기를 봤는지는 알 수 없으니 AI 앱의 승인 창을 켜 두세요. CLI와 같은 기록과 되돌리기를 씁니다.

![바꾸기 전에 미리 보기, 승인, 지금 설정 저장을 거칩니다](https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/diagrams/router-flow.light.ko.png)

## 스크립트

파이썬 라이브러리는 0.3.2가 마지막이고, 0.4.0부터 `import iptime_cli`는 되지 않습니다. 대신 명령을 실행해 JSON을 읽으세요.

```python
import json, subprocess

info = json.loads(subprocess.check_output(["iptime", "info", "--json"]))
print(info["firmware"]["version"])
```

`iptime call 메서드 [JSON]`은 API 하나를 호출합니다. 로그인하면 브라우저에 열어 둔 관리 화면이 로그아웃될 수 있습니다.

## 예전 관리자 화면

실험적으로 조회만 됩니다: `info`, `clients`, `wan`, `wifi`, `port list`, `dhcp list`(고정 할당만), `remote-admin`(보기만), `firmware check`(설치 버전만). 대부분 구형 모바일 화면인 IUX가 있어야 합니다. 로그인 화면이 보안 문자를 요구하면 브라우저를 쓰세요. 가짜 공유기에서만 확인했고 예전 실기기에서는 확인하지 않았습니다. [펌웨어 분석과 확인 범위](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/old-admin-ui.md)(영어)

## 공유기 없이 연습하기

```sh
uvx --from iptime-cli==0.3.2 python -m iptime_cli.fake_router --port 18180
```

마지막 파이썬 버전에 들어 있는 가짜 공유기를 빌려 쓰는 명령입니다. 소스를 받았다면 `cargo run --example fake_router -- --port 18180`으로 지금 버전을 켭니다.

다른 터미널에서 `IPTIME_HOST=127.0.0.1:18180`, `IPTIME_PASSWORD=secret`을 지정합니다. `--old-ui`를 붙이면 예전 화면을 연습합니다. 기기 목록은 지어낸 것입니다.

## 한계

- ipTIME 공유기만 됩니다. 다른 브랜드는 지원하지 않습니다.
- 확인한 모델 목록은 없습니다. 모델이나 펌웨어에 따라 일부 API가 없을 수 있습니다.
- 변경, API 직접 호출, 보안 점검, 백업과 복원은 새 관리자 화면이 필요합니다.
- 공유기에 연결하지 않는 `--dry-run`은 새 화면용 요청만 보여 줍니다.

## 비슷한 도구

2026-12-26에 각 프로젝트의 README를 보고 정리했습니다.

| 도구 | 이럴 때 고르세요 |
|---|---|
| 공유기 관리 화면 | 가끔 바꾸고 모든 설정을 눈으로 보고 싶을 때 |
| [iptime-mcp](https://github.com/mikusnuz/iptime-mcp) | AI 앱으로만 쓰고 훨씬 넓은 기능 목록이 필요할 때 (Node) |
| [iptime-console](https://github.com/YangTaeyoung/iptime-console) | 사용량 기록이 있는 새 웹 화면을 원할 때 (소스를 받아 실행) |
| [iptime_manager](https://github.com/plplaaa2/iptime_manager) | Home Assistant 안에서 다루고 싶을 때 |
| iptime-cli | 터미널, 스크립트, AI 앱에서 쓰고 위험 점검과 되돌리기가 필요할 때. 프로그램 하나면 됩니다. |
| AI 브라우저 | 에이전트가 관리 화면을 직접 누르게 하고 싶을 때. 화면 전체를 AI가 보게 되고, 보낼 요청 미리 보기와 되돌릴 저장본은 없습니다. |

## 개발

```sh
cargo test
```
