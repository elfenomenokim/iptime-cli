# Classic ipTIME admin UI: compatibility notes

This is a static inspection of official Korean or multilingual firmware. No router was contacted, emulated or flashed. The bundled fake is hand-written from the login templates and observed IUX response shapes; it is not the vendor runtime.

## Images inspected

Each model's newest official download located on 2026-12-05 was inspected. A3004NS-M also has two older samples to locate the UI transition. SquashFS offsets are relative to the downloaded image. REA recognized the uImage wrappers; 7-Zip read the carved filesystems, including the older big-endian filesystem. Inspection focused on the web files and CGI templates, not firmware execution.

| Model and reason | Official release | SquashFS offset | UI evidence |
|---|---|---|---|
| N104Q, early single-band 11n | [10.06.8](https://iptime.com/support/downloads/19670) | `0xc8000` | Classic desktop login and `timepro.cgi`; no bundled IUX CGI. |
| A1004, entry dual-band 11ac | [12.18.0](https://iptime.com/support/downloads/27033) | `0x168d13` | Classic desktop plus IUX links into `/tmp/iux`; the IUX handler binaries are not in the root filesystem. `iux_upload.cgi` references an IUX archive. |
| N604Black, late maintenance build for single-band 11n | [12.18.0](https://iptime.com/support/downloads/27033) | `0x14ac2b` | Classic desktop and unpacked mobile IUX JS and JSON CGI. |
| A3004NS-M, dual-band EasyMesh model across the UI transition | [14.07.2](https://iptime.com/support/downloads/24319), [15.36.6](https://iptime.com/support/downloads/27469), [16.01.6](https://iptime.com/support/downloads/28039?dftid=397) | `0x350000` in all three | 14.07.2 has classic desktop and unpacked mobile IUX. Both 15.36.6 and 16.01.6 already have `/ui/index.html` loading `flutter_bootstrap.js` and `/cgi/service.cgi`. Do not route by firmware major version. |

Image SHA-256, in table order:

```text
N104Q 10.06.8       556460765188265050b436e4d4b74c2ed6bdf8bcd1d2cf272a42f560262d9594
A1004 12.18.0       be9644f879e762edbed20dbcd1e61ad6b57791438c6192f50e6f958631e1a4d2
N604Black 12.18.0   1b8323b5d9892ed0d3e1c16035473e8e62926f02e99b6f9aa0fe44fe23295511
A3004NS-M 14.07.2   c5cb785147bbc609c6678fa466d45d15f3bd80d19fee3482dbdde2441ccabadc
A3004NS-M 15.36.6   5e5bd931ae4767c24d28bce8dfcd30e6813693c7e57de6ef26c968fcc8de42cd
A3004NS-M 16.01.6   022e17c51ea1138c12cbce75652090b814485ba73327f58fefcc174dcd6434db
```

## Detection and authentication

`home/httpd/index.html` in all four classic images points to `login/login.cgi`. The desktop login CGI emits a form that posts URL-encoded `username`, `passwd`, `captcha_on`, `captcha_file`, and `captcha_code` to `/sess-bin/login_handler.cgi`. `target` is optional in the later images. The handler returns a JavaScript `setCookie(...)` call for `efm_session_id`; N104Q's template does not include an explicit cookie path, whereas the later templates use `path=/`. `timepro.cgi` has an explicit logout link to `/sess-bin/login_session.cgi?logout=1`.

N604Black and A3004NS-M 14.07.2 separately bundle a mobile `/m_login.cgi` → `/m_handler.cgi` form with the same credential/challenge fields and session cookie. It lands on `/sysconf/info/iux.cgi`. An expired IUX response can be HTML redirecting to `/m_login.cgi`, not JSON. Classic data reads use the issued cookie; the CLI does not run vendor JavaScript. It requires the real form to report CAPTCHA off before submitting credentials. It does not solve a challenge, change the challenge state, or retry failed or expired login automatically. These paths and field names have high static confidence; desktop-to-IUX cookie acceptance and live error responses still need hardware.

## Read routes and limits

IUX requests are authenticated `GET /cgi/iux_get.cgi` with the query fields below. Firmware files here are under `home/httpd/`. High static confidence means both the browser JS and rendered-response templates agree, not that the parser has been tested on hardware.

| CLI | Query and response fields | Confidence and support |
|---|---|---|
| `info` | `tmenu=firmware, smenu=sysinfo` → `productname`, `firmversion`; `sysconf/info, act=status` → `extra.version`, `extra.time`, `internal.sip/eip`; `netinfo/laninfo, act=config` → `laninfo.ip/netmask`. | High for IUX. Does not infer a model or missing WAN details. |
| `clients` | `netinfo/laninfo, act=status` → `addlist[].ipaddr/hwaddr/hostname/connect_type/dynamic`. `S_WIRE` and `S_WIRELESS` denote known link types; ignore the terminal empty object. | High for IUX. No per-client lease timer, reservation flag or radio metrics. |
| `wan` | `firmware/sysinfo` → `connectinfo[].wanname/wantype/wanstatus/ipaddr`; prefer `wan1` if present. `netinfo/waninfo, act=status` is the browser's detailed page. | High for the summary. Detailed WAN fields are not translated. |
| `wifi` | `sysconf/info, act=status` → `wireless[].mhzstr/ssid/mode/wpapsk`; `wirelessconf/basicsetup, act=config` is the browser's configuration read. | High for the status fields; channel, width, hidden mode and counts left unknown. `wpapsk` is only shown with `--show-secrets`. |
| `port list [--upnp]` | `natrouterconf/portforward, act=config, category=portforward` → `pf_rules[]`; `category=upnp` → `upnp_rules[]`. Fields include `name`, `ip`, `protocol`, `extsport/exteport`, `intsport/inteport`, `disabled`, and `fixed`. | High. Single-port and range rows exercised with the fake. |
| `dhcp list` | `netinfo/dhcpd, act=data` → `dellease[].ipaddr/hwaddr/hostname` (the browser labels this list as registered reservations). `addlist` is a candidate-device list, not a lease table. | High for reservations. No active leases. A1004's runtime IUX list does not name this page. |
| `remote-admin` | `firewallconf/accesslist, act=config` → `remote.remoteflag/remoteport`. | High for the classic remote-admin setting. LAN settings and a separate HTTPS flag are not inferred. |
| `firmware check` | `GET /version` and `GET /build_date` have static files in all classic images. IUX `sysconf/swupgrade, act=config` also yields `routerinfo.cversion/cbuilddate`; `act=findfirm` starts lookup and `act=status, type=auto_readyfirmup` reads `upgradeinfo.readyfirmup/newversion`. | High for the shipped files and IUX request fields; device serving paths and vendor lookup timing are unverified. The CLI reads the running build and reports latest as unknown. |

### Changes intentionally not sent on classic firmware

The IUX UI posts URL-encoded `tmenu`, `smenu`, `service_name` and operation fields to `/cgi/iux_set.cgi`. Static form evidence is not a read-back or rollback check.

| Operation | Observed IUX form | Classic HTML difference and confidence |
|---|---|---|
| Add / remove port forward | `natrouterconf/portforward`, `service_name=forwardrule`, `act=add` with `name`, `ip`, `protocol`, `extsport/exteport`, `intsport/inteport`, and form controls such as `disabled`/`wan_name`; `act=del` with `name`. | N104Q posts an iframe form (`smenu=user_portforward`, `internal_ip`, `ext_sport`/`ext_eport`, `int_sport`/`int_eport`). High form evidence; unset controls, duplicate names and ordering need read-back. |
| Reserve / remove DHCP address | `netinfo/dhcpd`, `service_name=addmanual` with `ipaddr`, `macaddr`, `desc`; `service_name=dellease` serializes selected `lease` fields as `ip/MAC/hostname`. | N104Q adds via `dhcp_pcinfo` (`act=add`, `manual_check`, `manual_ip`, `manual_hw`, `desc`) and removes via `static_lease` (`act=remove`, checked `dellease`). High form evidence; acceptance and collisions unverified. |
| Switch remote administration | `firewallconf/accesslist`, `service_name=remote`, controls `remoteflag` and `remoteport`; the page also inspects the management access policy before posting. | High form evidence on IUX; no verified safe translation for WAN access rules or separate HTTP/HTTPS toggles. |
| Reboot | No shared immediate-reboot IUX form established. The `autoreboot` screen is for scheduling, not immediate reboot. | N104Q and A1004 desktop `sysconf_misc.js` select `service=restart` and set `restarth=1` in the `smenu=sysconf_misc` form targeting `timepro.cgi`. High confidence that this is the browser's restart action; no device acknowledgement or recovery interval observed. |

On N104Q, `timepro.cgi` serves framed HTML for data such as `smenu=lan_pcinfo`, `wansetup`, `user_portforward`, and `static_lease`, not the IUX schemas above. A1004 exposes the classic forms and expects runtime IUX assets; do not infer that IUX routes are installed or respond on a unit. On either model, the running firmware read is a candidate, not a claim that `info` or the other IUX reads work.

## Hardware follow-up

Start with owned spare N604Black/12.18.0 or A3004NS-M/14.07.2: confirm positive UI detection, site-scoped cookie acceptance, CAPTCHA behavior, character encoding, and representative empty/nonempty read responses. Check N104Q's older cookie path and A1004's runtime IUX availability separately. Only then validate writes with exact authorization on a spare, compare form defaults, and read back results. The fake confirms CLI request shapes, errors and presentation; it does not verify a device or a firmware update service.
