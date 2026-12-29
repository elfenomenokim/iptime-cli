mod args;
mod catalog;
mod checkup;
mod cli;
mod client;
mod config;
mod error;
mod guest;
mod history;
mod mcp;
mod old_ui;
mod text;

fn main() {
    let args: Vec<String> = std::env::args_os().skip(1).map(|arg| arg.to_string_lossy().into_owned()).collect();
    std::process::exit(cli::run(&args, &mut std::io::stdout(), &mut std::io::stderr()));
}
