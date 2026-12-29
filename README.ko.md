<div align="center">

<img src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/logo.svg" width="96" height="96" alt="터미널에서 접속하는 공유기 아이콘">

# iptime-cli

**ipTIME 공유기, 클로드에게 시키세요. 바꾸기 전에 먼저 보여 줍니다.**

[English](https://github.com/elfenomenokim/iptime-cli/blob/main/README.md) · [처음 쓰기](#처음-쓰기) · [명령어](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/ko/commands.md) · [비슷한 도구](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/ko/commands.md#비슷한-도구)

[![PyPI](https://img.shields.io/pypi/v/iptime-cli)](https://pypi.org/project/iptime-cli/) [![라이선스](https://img.shields.io/github/license/elfenomenokim/iptime-cli)](https://github.com/elfenomenokim/iptime-cli/blob/main/LICENSE)

</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-dark-ko.gif">
    <img src="https://raw.githubusercontent.com/elfenomenokim/iptime-cli/main/docs/demo/iptime-light-ko.gif" width="880" alt="가짜 공유기에서 위험한 설정을 점검하고, 고칠 내용을 미리 본 뒤 적용하고, 기록을 보고 되돌리는 화면">
  </picture>
</p>

이렇게 물어보면 됩니다.

- "위험한 설정이 있는지 확인해 줘"
- "지금 공유기에 붙어 있는 기기 알려 줘"
- "데스크톱으로 25565 포트 열어 줘. 바꾸기 전에 뭘 보낼지 보여 줘"

터미널에서 직접 써도 됩니다. ipTIME이 만든 도구는 아닙니다. 설정을 바꾸는 기능은 아직 실제 공유기에서 확인하지 않았으니 처음에는 미리 보기로만 써 보세요.

## 다른 점

- **위험한 설정부터 알려 줍니다.** 관리자 계정이 초기 상태인지, 밖에서 관리 화면에 들어올 수 있는지, UPnP와 와이파이 암호 방식, 펌웨어까지 읽기만 해서 확인합니다.
- **되돌릴 길이 있습니다.** 바꾸기 전 설정을 내 컴퓨터에 저장하고, 저장하지 못하면 바꾸지 않습니다. 포트 열기나 IP 고정은 `iptime undo`로 돌립니다.
- **화면을 눌러 가며 찾지 않습니다.** 같은 일을 말로 시키거나 명령 한 줄로 합니다.
- **도구는 공유기에만 접속합니다.** 중간 서버가 없고, 프로그램 하나라 따로 깔 것도 없습니다.

## 설치

[uv](https://docs.astral.sh/uv/getting-started/installation/)가 있으면 한 줄입니다. `pipx install iptime-cli`도 됩니다. 맥, 리눅스, 64비트 윈도우용 프로그램이 패키지에 들어 있습니다.

```sh
uv tool install iptime-cli
```

`iptime --version`에 버전이 나오면 설치된 것입니다. 명령을 못 찾으면 `uv tool update-shell`을 실행하고 터미널을 새로 여세요.

**0.4.0부터는 파이썬 라이브러리가 아니라 Rust 프로그램입니다. `import iptime_cli`는 더 이상 되지 않습니다.** 라이브러리가 들어 있는 마지막 버전은 0.3.2입니다(`pip install "iptime-cli==0.3.2"`). 명령어, 설정 파일, 저장된 기록은 그대로입니다.

## 처음 쓰기

**1. 공유기에 연결된 컴퓨터에서 점검합니다.**

```sh
iptime checkup
```

관리자 비밀번호를 물어보고, 고칠 것이 있으면 항목마다 알려 줍니다. 아이디가 `admin`이 아니면 `iptime --user 내아이디 checkup`, 공유기 주소가 `192.168.0.1`이 아니면 `--host 주소`를 붙이세요. 브라우저에 열어 둔 관리 화면은 로그아웃될 수 있습니다.

**2. 접속 정보를 저장합니다.** AI는 비밀번호를 물어볼 수 없으므로 파일이 필요합니다.

```sh
mkdir -p ~/.config/iptime-cli
touch ~/.config/iptime-cli/config
chmod 600 ~/.config/iptime-cli/config
```

편집기로 그 파일을 열어 세 줄을 내 값으로 적습니다(맥은 `open -e ~/.config/iptime-cli/config`). 윈도우 PowerShell에서는 이렇게 만듭니다.

```powershell
mkdir -Force $env:APPDATA\iptime-cli
New-Item $env:APPDATA\iptime-cli\config
notepad $env:APPDATA\iptime-cli\config
```

비밀번호는 이 파일에 그대로 저장되니, 이 컴퓨터의 파일을 읽는 프로그램이나 AI는 볼 수 있습니다. 채팅창에는 붙여 넣지 마세요.

```ini
host = 192.168.0.1
user = admin
password = 관리자비밀번호
```

**3. AI에 연결합니다.** `pipx`로 깔았다면 아래 `uvx --from iptime-cli iptime` 자리에 `iptime`의 전체 경로를 넣습니다.

```sh
# 클로드 코드
claude mcp add --scope user iptime -- uvx --from iptime-cli iptime mcp

# 코덱스
codex mcp add iptime -- uvx --from iptime-cli iptime mcp
```

클로드 데스크톱은 설정 → 개발자 → 구성 편집(Edit Config)으로 연 파일에 이렇게 넣고 앱을 다시 켭니다. `uvx`를 못 찾는다고 하면 `command -v uvx`(윈도우는 `where uvx`)가 알려 주는 전체 경로를 적으세요.

```json
{
  "mcpServers": {
    "iptime": { "command": "uvx", "args": ["--from", "iptime-cli", "iptime", "mcp"] }
  }
}
```

**4. 새 대화를 열고 물어보세요.** "위험한 설정이 있는지 확인해 줘"

## 알아 둘 것

- **설정 변경 기능은 아직 가짜 공유기에서만 확인했습니다.** 조회는 16.x 펌웨어 실기기에서 확인했습니다. 처음 바꿀 때는 `--dry-run`으로 먼저 보고, 바꾼 뒤 관리 화면에서 확인하세요.
- 새 관리자 화면(주소에 `/ui/`가 보이는 화면)이 기준입니다. 예전 화면은 조회 일부만 실험적으로 되고 실기기에서는 확인하지 않았습니다.
- 재부팅, 펌웨어 업데이트, WPS 중지는 되돌릴 수 없습니다. 재부팅과 업데이트 중에는 인터넷이 끊깁니다.
- AI로 쓰면 기기 이름, IP, MAC 같은 조회 결과가 그 AI 서비스에도 전달됩니다. 포트 열기·닫기, IP 고정, UPnP, 되돌리기 도구는 '항상 허용'으로 두지 마세요. 미리 보기를 거치게는 하지만, 사람이 승인했는지는 도구가 알 수 없습니다.
- 틀린 비밀번호로 여러 번 로그인하면 공유기가 보안 문자를 요구하거나 잠깐 막을 수 있습니다.

[전체 명령어와 한계](https://github.com/elfenomenokim/iptime-cli/blob/main/docs/ko/commands.md) · [바뀐 점](https://github.com/elfenomenokim/iptime-cli/blob/main/CHANGELOG.md) · [기여](https://github.com/elfenomenokim/iptime-cli/blob/main/CONTRIBUTING.md)

---

공유기 관리 화면에서 메뉴 찾는 시간을 줄였다면 별 하나 눌러 주세요. 같은 걸 찾는 사람에게 보입니다. 내 모델에서 안 되면 [이슈](https://github.com/elfenomenokim/iptime-cli/issues)로 모델명과 펌웨어 버전을 알려 주세요.

[MIT](https://github.com/elfenomenokim/iptime-cli/blob/main/LICENSE) · EFM Networks와 관계없는 개인 프로젝트입니다. ipTIME은 해당 회사의 상표입니다.
