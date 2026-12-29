//! Settings: flags, then environment, then config file, then defaults.
use crate::error::{Error, Kind, Result, fail};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

const HOST: ([&str; 4], [&str; 2]) = (["host", "url", "iptime_host", "iptime_admin_url"], ["IPTIME_HOST", "IPTIME_ADMIN_URL"]);
const USER: ([&str; 4], [&str; 2]) =
    (["user", "username", "iptime_user", "iptime_admin_user"], ["IPTIME_USER", "IPTIME_ADMIN_USER"]);
const PASSWORD: ([&str; 4], [&str; 2]) =
    (["password", "pass", "iptime_password", "iptime_admin_password"], ["IPTIME_PASSWORD", "IPTIME_ADMIN_PASSWORD"]);

pub struct Settings {
    pub host: String,
    pub user: String,
    pub password: String,
}

pub fn variable(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

pub fn home() -> PathBuf {
    env::home_dir().unwrap_or_default()
}

/// ~/.config/iptime-cli/config (XDG); on Windows %APPDATA%\iptime-cli\config unless XDG_CONFIG_HOME is set.
fn default_path() -> PathBuf {
    let base = variable("XDG_CONFIG_HOME").or_else(|| variable("APPDATA").filter(|_| cfg!(windows)));
    base.map_or_else(|| home().join(".config"), PathBuf::from).join("iptime-cli").join("config")
}

/// "key = value" lines; also IPTIME_HOST=... and export forms.
fn read(path: &Path, err: &mut dyn Write) -> Result<Vec<(String, String)>> {
    let bytes = fs::read(path).map_err(|e| Error::file(&e, path))?;
    let Ok(text) = String::from_utf8(bytes) else {
        return fail(format!("{} is not UTF-8 text", path.display()));
    };
    let mut out = Vec::new();
    // Windows editors may start the file with a byte order mark, which would hide the first key.
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((key, value)) = line.split_once('=').or_else(|| line.split_once(':')) {
            let value = value.trim().trim_matches(['\'', '"']);
            out.push((key.trim().to_lowercase(), value.to_owned()));
        }
    }
    #[cfg(not(unix))]
    let _ = err;
    #[cfg(unix)] // Windows has no mode bits; the user profile ACL protects the file there.
    if !lookup(&out, &PASSWORD.0).is_empty() {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path).map_err(|e| Error::file(&e, path))?.permissions().mode() & 0o7777;
        if mode & 0o077 != 0 {
            let path = path.display();
            writeln!(err, "warning: {path} holds a password but is readable by others (mode {mode:04o}); run: chmod 600 {path}")?;
        }
    }
    Ok(out)
}

fn lookup(values: &[(String, String)], keys: &[&str]) -> String {
    values.iter().rev().find(|(key, _)| keys.contains(&key.as_str())).map(|(_, v)| v.clone()).unwrap_or_default()
}

pub fn resolve(
    host: Option<&str>,
    user: Option<&str>,
    config: Option<&str>,
    prompt: bool,
    err: &mut dyn Write,
) -> Result<Settings> {
    let config = config.filter(|c| !c.is_empty());
    let path = config.map(str::to_owned).or_else(|| variable("IPTIME_CONFIG")).map_or_else(default_path, PathBuf::from);
    let values = if path.exists() {
        read(&path, err)?
    } else if let Some(config) = config {
        return Err(Error::new(Kind::Plain, format!("config file not found: {config}")));
    } else {
        Vec::new()
    };
    let pick = |flag: Option<&str>, (keys, names): &([&str; 4], [&str; 2]), default: &str| {
        let given = flag.filter(|f| !f.is_empty()).map(str::to_owned);
        let found = given.or_else(|| names.iter().find_map(|n| variable(n))).unwrap_or_else(|| lookup(&values, keys));
        if found.is_empty() { default.to_owned() } else { found }
    };
    let mut settings = Settings {
        host: pick(host, &HOST, "192.168.0.1"),
        user: pick(user, &USER, "admin"),
        password: pick(None, &PASSWORD, ""),
    };
    if settings.password.is_empty() && prompt {
        if !std::io::stdin().is_terminal() {
            let path = default_path();
            let text = format!(
                "error: no password. Set IPTIME_PASSWORD, put it in {}, or run in a terminal to be asked.",
                path.display()
            );
            return Err(Error::new(Kind::Plain, text));
        }
        settings.password = rpassword::prompt_password(format!("password for {}@{}: ", settings.user, settings.host))?;
    }
    Ok(settings)
}
