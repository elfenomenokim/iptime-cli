//! The command line. Connection and output flags are accepted before and after the command.
use clap::{ArgAction, Args, Parser, Subcommand};

const AFTER: &str = "\
Write commands (port add/rm, dhcp reserve/unreserve, remote-admin on|off, reboot) change the router.
Add --dry-run to print the request instead of sending it.  Logging in may end an admin session that
is open in a browser.  Unofficial; not affiliated with EFM Networks.";

fn seconds(text: &str) -> Result<f64, String> {
    text.parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0).ok_or_else(|| "not a number of seconds".to_owned())
}

#[derive(Parser)]
#[command(
    name = "iptime",
    display_name = "iptime-cli",
    version,
    about = "Unofficial ipTIME CLI. The classic admin UI has experimental read-only support; writes require the new UI.",
    after_help = AFTER,
    infer_long_args = true,
    args_override_self = true,
    disable_help_subcommand = true,
    disable_version_flag = true
)]
pub struct Cli {
    /// Show the version and exit
    #[arg(long, action = ArgAction::Version)]
    version: (),
    #[command(flatten)]
    pub common: Common,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Args, Clone)]
pub struct Common {
    /// Router address (default: IPTIME_HOST or 192.168.0.1)
    #[arg(long, global = true, help_heading = "Connection")]
    pub host: Option<String>,
    /// Admin user (default: IPTIME_USER or admin)
    #[arg(long, global = true, help_heading = "Connection")]
    pub user: Option<String>,
    /// Config file (default ~/.config/iptime-cli/config)
    #[arg(long, global = true, help_heading = "Connection", value_name = "FILE")]
    pub config: Option<String>,
    /// Seconds per request
    #[arg(long, global = true, help_heading = "Connection", default_value = "15", value_parser = seconds)]
    pub timeout: f64,
    /// Do not verify a self-signed https certificate
    #[arg(long, global = true, help_heading = "Connection")]
    pub insecure: bool,
    /// Print JSON instead of a table
    #[arg(long, global = true, help_heading = "Output")]
    pub json: bool,
    /// Show Wi-Fi passwords (hidden by default)
    #[arg(long, global = true, help_heading = "Output")]
    pub show_secrets: bool,
    /// Print the request instead of sending a write
    #[arg(long, global = true, help_heading = "Writes")]
    pub dry_run: bool,
    /// Do not ask before a write
    #[arg(short, long, global = true, help_heading = "Writes")]
    pub yes: bool,
}

#[derive(Subcommand)]
pub enum Command {
    /// Model, firmware (and whether a newer one exists), uptime, LAN/WAN summary
    Info,
    /// Every device the router sees: wired and Wi-Fi, with DHCP lease info
    Clients {
        /// Only Wi-Fi devices
        #[arg(long)]
        wireless: bool,
        /// Only wired devices
        #[arg(long)]
        wired: bool,
    },
    /// WAN link: type, IP, gateway, DNS, link speed, traffic
    Wan,
    /// SSIDs, bands, channels and security
    Wifi,
    /// Read-only safety checks with suggested fixes
    Checkup,
    /// Serve authenticated router tools over local MCP stdio
    Mcp,
    /// Forward a TCP port to a client by name or IP, reserving its DHCP address if needed
    OpenPort {
        /// Name for the new forwarding rule
        name: String,
        #[arg(long, value_name = "NAME-OR-IP")]
        device: String,
        #[arg(long, allow_negative_numbers = true)]
        port: i64,
    },
    /// Switch configured guest Wi-Fi on an active EasyMesh controller
    GuestWifi {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
    /// List pre-change snapshots for this router address (offline)
    History,
    /// Print a readable, password-free settings snapshot as JSON
    Backup,
    /// Restore settings from before a recorded change
    Undo {
        /// History entry to use instead of the latest
        #[arg(long, value_name = "ID")]
        to: Option<String>,
    },
    /// Apply supported settings from a backup; preview with --dry-run
    Restore { file: std::path::PathBuf },
    /// Port forwarding rules
    #[command(subcommand)]
    Port(Port),
    /// DHCP leases and static reservations
    #[command(subcommand)]
    Dhcp(Dhcp),
    /// Show, or switch, admin access from the internet (WAN)
    RemoteAdmin {
        /// Omit to just show the state
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
        /// WAN admin port when switching on (default: the stored one)
        #[arg(long, allow_negative_numbers = true)]
        port: Option<i64>,
    },
    /// Check for, or install, a newer firmware (the router's own online upgrade)
    #[command(subcommand)]
    Firmware(Firmware),
    /// Reboot the router now (asks first; connection drops for a minute or two)
    Reboot,
    /// Send one raw API call (escape hatch)
    Call {
        method: String,
        /// JSON, e.g. '"user"' or '{"ntag":"lan"}'
        #[arg(allow_negative_numbers = true)]
        params: Option<String>,
        /// Allow a method that is not a read
        #[arg(long)]
        write: bool,
    },
    /// List the API methods found in the admin UI bundle (no router needed)
    Methods {
        #[arg(long, value_parser = ["read", "write", "danger", "session"])]
        kind: Option<String>,
        /// Only methods called on real hardware
        #[arg(long)]
        seen: bool,
    },
}

#[derive(Subcommand)]
pub enum Port {
    /// List rules
    List {
        /// Show rules added by UPnP instead
        #[arg(long)]
        upnp: bool,
    },
    /// Add a rule
    Add {
        name: String,
        /// LAN address to forward to
        #[arg(long, value_name = "IP")]
        target: String,
        #[arg(long, default_value = "tcp", value_parser = ["tcp", "udp", "tcpudp"])]
        proto: String,
        /// External (WAN) port or range
        #[arg(long, value_name = "PORT[-END]")]
        ext: String,
        /// Internal port or range (default: same as --ext)
        #[arg(long = "int", value_name = "PORT[-END]")]
        internal: Option<String>,
        /// Add the rule switched off
        #[arg(long)]
        disabled: bool,
    },
    /// Remove rules by name
    Rm {
        #[arg(required = true)]
        names: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum Dhcp {
    /// Leases and reservations
    List,
    /// Reserve an address for a MAC
    Reserve {
        mac: String,
        ip: String,
        /// Description shown in the admin UI
        #[arg(long, default_value = "iptime-cli")]
        name: String,
    },
    /// Remove the reservation of a MAC
    Unreserve { mac: String },
}

#[derive(Subcommand)]
pub enum Firmware {
    /// Running firmware vs the newest one the router knows of
    Check,
    /// Install the newest firmware; the router reboots and the network drops for a few minutes
    Upgrade {
        /// Do nothing, quietly, when already up to date
        #[arg(long)]
        if_available: bool,
        /// How long to wait for the router to come back on the new version
        #[arg(long, value_name = "SECONDS", default_value = "1800", value_parser = seconds)]
        wait_timeout: f64,
        /// Status poll interval
        #[arg(long, value_name = "SECONDS", default_value = "10", value_parser = seconds)]
        poll: f64,
    },
}
