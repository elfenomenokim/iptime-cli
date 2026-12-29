//! Local MCP server: newline-delimited JSON-RPC on stdin and stdout. Each tool runs one command line.
use crate::args::Common;
use crate::cli;
use crate::client::{ipv4, normalize_mac};
use crate::error::{Result, fail};
use crate::text::{json_ascii, shown};
use serde_json::{Value, json};
use std::io::Write;

const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn tools() -> Vec<Value> {
    serde_json::from_str(include_str!("tools.json")).expect("tools.json is valid")
}

/// The command line of a tool; the arguments have passed its schema.
fn command(tool: &str, a: &Value) -> Result<Vec<String>> {
    let text = |key: &str| a[key].as_str().unwrap_or_default().to_owned();
    let words = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    Ok(match tool {
        "port_list" => words(if a["upnp"] == true { &["port", "list", "--upnp"] } else { &["port", "list"] }),
        "port_add" => {
            let target = format!("--target={}", ipv4(&text("target"))?);
            let protocol = a["protocol"].as_str().unwrap_or("tcp");
            words(&["port", "add", &target, &format!("--ext={}", a["port"]), &format!("--proto={protocol}"), "--", &text("name")])
        }
        "port_remove" => words(&["port", "rm", "--", &text("name")]),
        "dhcp_reserve" => {
            let name = format!("--name={}", a["name"].as_str().unwrap_or("iptime-cli"));
            words(&["dhcp", "reserve", &name, "--", &normalize_mac(&text("mac"))?, &ipv4(&text("ip"))?])
        }
        "dhcp_unreserve" => words(&["dhcp", "unreserve", "--", &normalize_mac(&text("mac"))?]),
        "upnp_set" => words(&["call", "upnp/config", &a["enabled"].to_string(), "--write"]),
        "undo" if a.get("id").is_some() => words(&["undo", &format!("--to={}", text("id"))]),
        _ => words(&[tool]),
    })
}

fn validate(schema: &Value, args: &Value) -> Result<()> {
    let properties = &schema["properties"];
    let required = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let Some(given) = args.as_object().filter(|args| args.keys().all(|k| properties.get(k).is_some())) else {
        return fail("missing or unrecognized tool arguments");
    };
    if !required.into_iter().all(|key| given.contains_key(key)) {
        return fail("missing or unrecognized tool arguments");
    }
    for (name, value) in given {
        let spec = &properties[name.as_str()];
        let valid = match spec["type"].as_str() {
            Some("boolean") => value.is_boolean(),
            Some("integer") => {
                value.as_i64().is_some_and(|n| spec["minimum"].as_i64() <= Some(n) && Some(n) <= spec["maximum"].as_i64())
            }
            _ => {
                let listed = spec["enum"].as_array().is_none_or(|allowed| allowed.contains(value));
                listed && value.as_str().is_some_and(|text| !text.trim().is_empty())
            }
        };
        if !valid {
            return fail(format!("invalid tool argument: {name}"));
        }
    }
    Ok(())
}

struct Server {
    common: Vec<String>,
    tools: Vec<Value>,
    /// The last preview: only the same request with the same preview may be confirmed next.
    pending: Option<(Vec<String>, String)>,
}

impl Server {
    fn cli(&self, words: &[String], flags: &[&str]) -> Result<String> {
        let flags = std::iter::once("--json").chain(flags.iter().copied()).map(str::to_owned);
        let args: Vec<String> = self.common.iter().cloned().chain(flags).chain(words.iter().cloned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run(&args, &mut out, &mut err);
        let text = |raw: Vec<u8>| String::from_utf8_lossy(&raw).trim().to_owned();
        match (code, text(err)) {
            (0, _) => Ok(text(out)),
            (_, error) if error.is_empty() => fail("command failed"),
            (_, error) => fail(error),
        }
    }

    fn call(&mut self, params: &Value) -> Result<String> {
        let Some(tool) = self.tools.iter().find(|tool| tool["name"] == params["name"]) else {
            return fail("unknown tool");
        };
        let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        validate(&tool["inputSchema"], &args)?;
        let words = command(tool["name"].as_str().unwrap_or_default(), &args)?;
        if tool["annotations"]["readOnlyHint"] == true {
            return self.cli(&words, &[]);
        }
        let previous = self.pending.take();
        let preview = self.cli(&words, &["--dry-run"])?;
        let current = Some((words.clone(), preview.clone()));
        if args["confirm"] != true {
            self.pending = current;
            return Ok(preview);
        }
        if previous != current {
            return fail("no matching current preview; preview again and get explicit user approval");
        }
        self.cli(&words, &["--yes"])
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> Option<Value> {
        Some(match method {
            "initialize" => {
                let version = PROTOCOLS.iter().find(|p| params["protocolVersion"] == **p).unwrap_or(&PROTOCOLS[0]);
                json!({"protocolVersion": version, "capabilities": {"tools": {}},
                       "serverInfo": {"name": "iptime-cli", "version": env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools": self.tools}),
            "tools/call" => match self.call(params) {
                Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
                Err(error) => json!({"content": [{"type": "text", "text": error.text}], "isError": true}),
            },
            _ => return None,
        })
    }

    fn receive(&mut self, line: &[u8]) -> Option<Value> {
        let error = |code: i32, message: &str, id: &Value| {
            Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
        };
        let Ok(request) = serde_json::from_slice::<Value>(line) else {
            return error(-32700, "Parse error", &Value::Null);
        };
        let Some(method) = request["method"].as_str().filter(|_| request["jsonrpc"] == "2.0") else {
            return error(-32600, "Invalid request", &Value::Null);
        };
        let id = request.get("id")?; // notifications never run tools or get responses
        if !(id.is_string() || id.is_i64() || id.is_u64()) {
            return error(-32600, "Invalid request", &Value::Null);
        }
        let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
        if !params.is_object() {
            return error(-32602, "Invalid params", id);
        }
        match self.dispatch(method, &params) {
            Some(result) => Some(json!({"jsonrpc": "2.0", "id": id, "result": result})),
            None => error(-32601, "Method not found", id),
        }
    }
}

pub fn serve(a: &Common, out: &mut dyn Write) -> Result<()> {
    let mut common = vec![format!("--timeout={}", shown(&a.timeout.into()))];
    for (key, value) in [("host", &a.host), ("user", &a.user), ("config", &a.config)] {
        if let Some(value) = value.as_ref().filter(|v| !v.is_empty()) {
            common.push(format!("--{key}={value}"));
        }
    }
    if a.insecure {
        common.push("--insecure".into());
    }
    let mut server = Server { common, tools: tools(), pending: None };
    // No lock on stdin between lines: a command may look at it.
    let mut line = Vec::new();
    while std::io::BufRead::read_until(&mut std::io::stdin().lock(), b'\n', &mut line)? > 0 {
        if let Some(response) = server.receive(&line) {
            writeln!(out, "{}", json_ascii(&response))?;
            out.flush()?;
        }
        line.clear();
    }
    Ok(())
}
