//! The program against the fake router on loopback, with private temporary state. No real router is touched.
#[path = "../examples/fake_router.rs"]
mod fake_router;

use fake_router::Fake;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};

struct Bench {
    home: tempfile::TempDir,
    host: String,
    fake: Arc<Mutex<Fake>>,
}

struct Done {
    code: i32,
    out: String,
    err: String,
}

impl Bench {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(set: impl FnOnce(&mut Fake)) -> Self {
        let mut fake = Fake::default();
        fake.outage = 0.3;
        set(&mut fake);
        let (port, fake) = fake.serve(0).unwrap();
        Self { home: tempfile::tempdir().unwrap(), host: format!("127.0.0.1:{port}"), fake }
    }

    fn fake(&self) -> MutexGuard<'_, Fake> {
        self.fake.lock().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_iptime"));
        command.args(args).env("IPTIME_HOST", &self.host).env("IPTIME_PASSWORD", "secret").env("LANG", "en_US.UTF-8");
        command.env("XDG_STATE_HOME", self.home.path()).env("IPTIME_CONFIG", self.home.path().join("no-config"));
        command.env_remove("IPTIME_USER").env_remove("IPTIME_ADMIN_USER").stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Done {
        finish(self.command(args))
    }

    /// Standard output of a command that must succeed.
    fn ok(&self, args: &[&str]) -> String {
        let done = self.run(args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.out, done.err);
        done.out
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(&[args, &["--json"]].concat())).unwrap()
    }

    /// The error of a command that must fail.
    fn fails(&self, args: &[&str]) -> String {
        let done = self.run(args);
        assert_eq!(done.code, 1, "{args:?}: {}{}", done.out, done.err);
        done.err
    }

    fn folder(&self) -> PathBuf {
        self.home.path().join("iptime-cli").join("history")
    }

    fn names(&self) -> Vec<String> {
        self.fake().state["forwards"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_owned()).collect()
    }
}

fn finish(mut command: Command) -> Done {
    let done = command.output().unwrap();
    let text = |raw| String::from_utf8(raw).unwrap();
    Done { code: done.status.code().unwrap(), out: text(done.stdout), err: text(done.stderr) }
}

fn sent(preview: &Value) -> Vec<&str> {
    preview["would_send"].as_array().unwrap().iter().map(|x| x["body"]["method"].as_str().unwrap()).collect()
}

fn is_write(call: &Value) -> bool {
    let method = call["method"].as_str().unwrap();
    ["/add", "/del", "/set", "/stop"].iter().any(|end| method.ends_with(end))
        || (method.ends_with("/config") && call.get("params").is_some())
}

#[test]
fn a_refused_login_names_the_user_and_is_not_repeated() {
    let b = Bench::new();
    let err = b.fails(&["--user", "someone-else", "info"]);
    assert!(
        err.contains("login failed") && err.contains("logged in as 'someone-else'; set another ID with --user or IPTIME_USER"),
        "{err}"
    );
    assert!(!err.contains("secret"));
    assert_eq!(b.fake().logins, 1);
    let captcha = Bench::with(|f| f.captcha = true);
    assert!(captcha.fails(&["info"]).contains("asks for a captcha"));
    assert_eq!(captcha.fake().logins, 1);
}

#[test]
fn config_file_with_a_byte_order_mark_and_open_mode() {
    let b = Bench::new();
    let path = b.home.path().join("config");
    fs::write(&path, format!("\u{feff}host = {}\nuser = admin\nexport IPTIME_PASSWORD='secret'\n", b.host)).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let mut command = b.command(&["info"]);
    command.env("IPTIME_CONFIG", &path).env_remove("IPTIME_HOST").env_remove("IPTIME_PASSWORD");
    let done = finish(command);
    assert!(done.out.contains("ipTIME FAKE-1000"), "{}", done.err);
    assert_eq!(done.err.contains("readable by others (mode 0644)"), cfg!(unix));
}

#[test]
fn raw_calls_hide_passwords_and_guard_unknown_methods() {
    let b = Bench::new();
    assert!(b.ok(&["call", "system/info"]).contains(r#""password": "********""#));
    assert!(!b.ok(&["call", "wireless/bss/show", "--json"]).contains("example-wifi-key"));
    assert!(b.ok(&["call", "system/info", "--show-secrets"]).contains("example-wifi-key"));
    b.fake().calls.clear();
    for method in ["unregistered/info", "wireless/bogus/list", "session/update"] {
        assert!(b.fails(&["call", method]).contains("not a read"));
        assert!(b.ok(&["call", method, "--dry-run"]).contains("dry run"));
    }
    assert!(b.fake().calls.is_empty());
    let done = b.run(&["--yes", "call", "unregistered/info", "--write"]);
    assert_eq!(done.code, 1);
    assert!(done.out.contains("\"error\"") && done.err.contains("error: unregistered/info: Method not found (code -32601)"));
}

#[test]
fn upgrade_waits_for_the_reboot_and_stops_on_a_refused_login() {
    let b = Bench::new();
    let done = b.json(&["firmware", "upgrade", "--yes", "--poll", "0.05"]);
    assert_eq!((&done["upgraded"], &done["to"]), (&json!(true), &json!("16.010")));
    assert!(b.fails(&["undo", "--yes"]).contains("no automatic undo"));

    let b = Bench::new();
    let child = b.command(&["firmware", "upgrade", "--yes", "--poll", "0.2"]).stderr(Stdio::piped()).spawn().unwrap();
    while !b.fake().calls.iter().any(|c| c["method"] == "firmware/upgrade/status") {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    b.fake().captcha = true;
    let done = child.wait_with_output().unwrap();
    assert!(!done.status.success() && String::from_utf8_lossy(&done.stderr).contains("asks for a captcha"));
    assert_eq!(b.fake().logins, 2);

    let b = Bench::with(|f| f.missing = vec!["firmware/version/latest"]);
    assert!(b.fails(&["firmware", "upgrade", "--if-available"]).contains("cannot tell"));
}

#[test]
fn a_cut_off_answer_is_a_connection_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut b = Bench::new();
    b.host = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = [0; 4096];
            let n = stream.read(&mut request).unwrap();
            let body = if request[..n].starts_with(b"GET") { "<script src=flutter.js></script>" } else { "{\"result\"" };
            let length = if body.starts_with('<') { body.len() } else { 500 };
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}").unwrap();
            // Windows resets a connection that is closed with a part of the request still unread.
            stream.shutdown(std::net::Shutdown::Write).unwrap();
            let _ = std::io::copy(&mut stream, &mut std::io::sink());
        }
    });
    assert!(b.fails(&["info"]).contains("the router dropped the connection mid-answer"));
}

#[test]
fn undo_restores_only_the_touched_rule_and_can_be_undone() {
    let b = Bench::new();
    let original = b.fake().state["forwards"][0].clone();
    b.ok(&["port", "rm", "Web server", "--yes"]);
    let history = b.json(&["history"]);
    assert_eq!(history[0]["captured"], json!(["ports"]));
    let id = history[0]["id"].as_str().unwrap();
    #[cfg(unix)]
    {
        let mode =
            std::os::unix::fs::PermissionsExt::mode(&fs::metadata(b.folder().join(format!("{id}.json"))).unwrap().permissions());
        assert_eq!(mode & 0o077, 0);
    }
    b.ok(&["port", "add", "Unrelated", "--target", "192.0.2.2", "--ext", "30000", "--yes"]);
    let state = b.fake().state.clone();
    assert_eq!(sent(&b.json(&["undo", "--to", id, "--dry-run"])), ["portforward/add"]);
    assert_eq!(b.fake().state, state);
    assert_eq!(b.json(&["history"]).as_array().unwrap().len(), 2);
    b.ok(&["undo", "--to", id, "--yes"]);
    let mut restored = b.fake().state["forwards"].as_array().unwrap().iter().find(|x| x["name"] == "Web server").unwrap().clone();
    restored["priority"] = original["priority"].clone();
    assert_eq!(restored, original);
    b.ok(&["undo", "--yes"]);
    assert_eq!(b.names(), ["Game range", "Unrelated"]);
}

#[test]
fn undo_reads_an_entry_saved_by_0_3_2() {
    let b = Bench::new();
    let id = "20261226T010203000004Z-0123abcd";
    let entry = include_str!("history-0.3.2.json").replace("ROUTER", &format!("http://{}", b.host));
    fs::create_dir_all(b.folder()).unwrap();
    fs::write(b.folder().join(format!("{id}.json")), entry).unwrap();
    b.fake().state["forwards"].as_array_mut().unwrap().remove(0);
    b.ok(&["undo", "--to", id, "--yes"]);
    assert_eq!(b.names(), ["Game range", "Web server"]);
}

#[test]
fn dhcp_remote_admin_and_wifi_round_trips() {
    let b = Bench::new();
    let reserved = b.fake().state["reserved"].clone();
    b.ok(&["dhcp", "unreserve", "aa-bb-cc-00-00-02", "--yes"]);
    assert_eq!(b.fake().state["reserved"], json!([]));
    b.ok(&["undo", "--yes"]);
    assert_eq!(b.fake().state["reserved"], reserved);

    b.fake().state["http"]["remotehttps_flag"] = true.into();
    let http = b.fake().state["http"].clone();
    b.ok(&["remote-admin", "off", "--yes"]);
    assert_eq!(b.fake().state["http"]["remotehttps_flag"], false);
    b.ok(&["undo", "--yes"]);
    assert_eq!(b.fake().state["http"], http);

    b.fake().state["wps"][0]["status"] = "run".into();
    b.ok(&["call", "wireless/wps/stop", "2g", "--write", "--yes"]);
    assert_eq!(b.fake().state["wps"][0]["status"], "stop");
    assert_eq!(b.json(&["history"])[0]["undoable"], false);
    b.ok(&["call", "wireless/bss/set", r#"{"bss":"2g.1","enable":false,"commit":true}"#, "--write", "--yes"]);
    b.fake().state["wifi"][0]["ssid"] = "Changed independently".into();
    b.ok(&["undo", "--yes"]);
    let wifi = b.fake().state["wifi"][0].clone();
    assert_eq!((&wifi["enable"], &wifi["ssid"]), (&json!(true), &json!("Changed independently")));
}

#[test]
fn restore_replaces_supported_sections_of_the_same_router() {
    let b = Bench::new();
    let before = b.fake().state["forwards"].clone();
    let text = b.ok(&["backup", "--show-secrets"]);
    assert!(!text.contains("example-wifi-key"));
    let path = b.home.path().join("backup.json");
    fs::write(&path, &text).unwrap();
    let file = path.to_str().unwrap();
    b.ok(&["port", "add", "New port", "--target", "192.0.2.2", "--ext", "5000", "--yes"]);
    let preview = b.json(&["restore", file, "--dry-run"]);
    assert_eq!(preview["not_restored"], json!(["wifi", "wps", "dhcp-server"]));
    assert_eq!(preview["would_send"][0]["body"]["params"]["list"], json!(["New port"]));
    assert_eq!(b.names().len(), 3);
    b.ok(&["restore", file, "--yes"]);
    assert_eq!(b.fake().state["forwards"], before);
    fs::write(&path, text.replace("AA:BB:CC:00:10:01", "AA:BB:CC:00:00:50")).unwrap();
    assert!(b.fails(&["restore", file, "--yes"]).contains("different router"));
}

#[test]
fn open_port_reserves_a_dynamic_client_and_one_undo_covers_both() {
    let b = Bench::new();
    let args = ["open-port", "Example service", "--device", "LAPTOP", "--port", "18080"];
    let before = b.fake().state.clone();
    let preview = b.json(&[&args[..], &["--dry-run"]].concat());
    assert_eq!(sent(&preview), ["dhcpd/reservedaddr/add", "portforward/add"]);
    assert!(b.fails(&args).contains("without --yes"));
    assert_eq!(b.fake().state, before);
    assert_eq!(b.json(&["history"]), json!([]));
    b.ok(&[&args[..], &["--yes"]].concat());
    assert_eq!(b.fake().state["reserved"][1]["ip"], "192.168.0.20");
    assert_eq!(b.json(&["history"])[0]["captured"], json!(["ports", "dhcp"]));
    b.ok(&["undo", "--yes"]);
    assert_eq!(b.fake().state, before);

    b.fake().state["stations"][0]["info"]["name"] = "laptop".into();
    assert!(b.fails(&[&args[..], &["--yes"]].concat()).contains("ambiguous"));
    let fixed = b.json(&["open-port", "Example", "--device", "192.168.0.10", "--port", "8080", "--dry-run"]);
    assert_eq!(sent(&fixed), ["portforward/add"]);
}

#[test]
fn guest_wifi_needs_a_controller_hides_passwords_and_undoes_only_guest_flags() {
    let b = Bench::new();
    assert!(b.fails(&["guest-wifi", "on", "--dry-run"]).contains("active EasyMesh controller"));
    b.fake().state["mesh"]["global"] = json!({"enable": true, "role": "controller"});
    b.fake().state["mesh"]["wifi_band"][1]["separated"] = true.into();
    let preview = b.ok(&["guest-wifi", "on", "--dry-run", "--json", "--show-secrets"]);
    assert!(!preview.contains("example-guest-key") && !preview.contains("example-mesh-key"));
    b.ok(&["guest-wifi", "on", "--yes"]);
    let guest = |b: &Bench, path: &str| b.fake().state["mesh"].pointer(path).unwrap().clone();
    let flags = ["/wifi_all/1/enable", "/wifi_band/1/bss/1/enable", "/wifi_band/0/bss/1/enable"];
    assert_eq!(flags.map(|path| guest(&b, path)), [true, true, false]);
    let id = b.json(&["history"])[0]["id"].as_str().unwrap().to_owned();
    let saved: Value = serde_json::from_slice(&fs::read(b.folder().join(id + ".json")).unwrap()).unwrap();
    assert_eq!(saved["settings"], json!({"guest-wifi": {"all": false, "5g": false}}));
    b.fake().state["mesh"]["wifi_all"][0]["password"] = "changed-outside".into();
    b.ok(&["undo", "--yes"]);
    assert_eq!(flags.map(|path| guest(&b, path)), [false, false, false]);
    assert_eq!(guest(&b, "/wifi_all/0/password"), "changed-outside");
}

#[test]
fn no_saved_snapshot_means_no_change() {
    let b = Bench::new();
    fs::write(b.home.path().join("iptime-cli"), "a file where the folder should be").unwrap();
    assert!(b.fails(&["remote-admin", "on", "--yes"]).contains("error: ["));
    assert_eq!(b.fake().state["http"]["remotehttp_flag"], false);
    assert!(!b.fake().calls.iter().any(is_write));
}

#[test]
fn checkup_only_reads_and_its_commands_run() {
    let b = Bench::with(|f| {
        f.state["admin_changed"] = false.into();
        f.state["http"]["remotehttps_flag"] = true.into();
        f.state["upnp_enabled"] = true.into();
        f.state["wifi"][0]["authenc"] = "open".into();
        f.state["wps"][0]["status"] = "run".into();
        f.state["forwards"][0]["dst"] = json!({"start": 445});
    });
    let before = b.fake().state.clone();
    let report = b.json(&["checkup"]);
    let mut checks: Vec<&str> = report["findings"].as_array().unwrap().iter().map(|x| x["check"].as_str().unwrap()).collect();
    checks.sort();
    assert_eq!(checks, ["admin-password", "firmware", "port-forward", "remote-admin", "upnp", "wifi-encryption", "wps"]);
    assert_eq!(report["unavailable"], json!([]));
    assert!(!b.fake().calls.iter().any(is_write));
    b.ok(&["call", "wireless/wps/stop", "2g", "--write", "--dry-run"]);
    b.ok(&["port", "rm", "--dry-run", "--", "Web server"]);
    b.ok(&["call", "upnp/config", "false", "--write", "--dry-run"]);
    assert_eq!(b.fake().state, before);
    let mut korean = b.command(&["checkup"]);
    korean.env("LANG", "ko_KR.UTF-8");
    assert!(finish(korean).out.contains("관리자 계정"));

    let b = Bench::with(|f| f.missing = vec!["upnp/config"]);
    assert_eq!(b.json(&["checkup"])["unavailable"], json!(["upnp"]));
    assert_eq!(b.json(&["backup"])["unavailable"], json!(["upnp"]));
}

#[test]
fn classic_ui_reads_and_refuses_writes() {
    let b = Bench::with(|f| f.old_ui = true);
    assert!(b.ok(&["info"]).contains("ipTIME FAKE-CLASSIC"));
    assert!(b.ok(&["clients"]).contains("smart-plug"));
    assert!(b.ok(&["port", "list"]).contains("27000-27010"));
    assert!(b.fails(&["port", "rm", "Web server", "--yes"]).contains("not supported on the experimental classic UI"));
    assert!(b.fails(&["backup"]).contains("requires the new admin UI"));
    let b = Bench::with(|f| (f.old_ui, f.captcha) = (true, true));
    assert!(b.fails(&["info"]).contains("CAPTCHA"));
    assert_eq!(b.fake().logins, 0);
}

fn mcp(b: &Bench, messages: &[Value]) -> Vec<Value> {
    let mut child = b.command(&["mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for (id, message) in messages.iter().enumerate() {
        let mut message = message.clone();
        (message["jsonrpc"], message["id"]) = ("2.0".into(), id.into());
        writeln!(stdin, "{message}").unwrap();
    }
    drop(stdin);
    let done = child.wait_with_output().unwrap();
    assert!(done.status.success() && done.stderr.is_empty());
    String::from_utf8(done.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["result"].take())
        .collect()
}

fn tool(name: &str, arguments: Value) -> Value {
    json!({"method": "tools/call", "params": {"name": name, "arguments": arguments}})
}

fn content(reply: &Value) -> Value {
    serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn mcp_lists_reads_and_writes_only_after_a_matching_preview() {
    let b = Bench::new();
    let rule = |port: u16, confirm: Value| {
        tool("port_add", json!({"name": "--yes", "target": "192.0.2.2", "port": port, "confirm": confirm}))
    };
    let (yes, no) = (json!(true), json!(false));
    let replies = mcp(
        &b,
        &[
            json!({"method": "initialize", "params": {"protocolVersion": "2024-11-05"}}),
            json!({"method": "tools/list"}),
            tool("info", json!({})),
            rule(8085, yes.clone()),
            rule(8085, json!("true")),
            rule(8085, no.clone()),
            rule(8086, yes.clone()),
            rule(8085, no),
            rule(8085, yes),
            tool("undo", json!({})),
            tool("undo", json!({"confirm": true})),
        ],
    );
    assert_eq!(replies[0]["protocolVersion"], "2024-11-05");
    assert_eq!(replies[1]["tools"].as_array().unwrap().len(), 11);
    assert_eq!(content(&replies[2])["product"]["name"], "ipTIME FAKE-1000");
    for refused in [3, 4, 6] {
        assert_eq!(replies[refused]["isError"], true, "{refused}");
    }
    assert_eq!(content(&replies[5])["would_send"]["body"]["params"]["name"], "--yes");
    assert_eq!(content(&replies[8])["ok"], true);
    assert_eq!(content(&replies[9])["dry_run"], true);
    assert_eq!(content(&replies[10])["ok"], true);
    let writes: Vec<Value> = b.fake().calls.iter().filter(|c| is_write(c)).map(|c| c["method"].clone()).collect();
    assert_eq!(writes, ["portforward/add", "portforward/del"]);
}
