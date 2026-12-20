#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;
use lake_deck_lib::system::cli::{run_control_command, CliArgs};

fn main() {
    let args = CliArgs::parse();
    if args.is_control_command() {
        if let Err(err) = run_control_command(&args) {
            eprintln!("Error: {err}");
            std::process::exit(1);
        }
        return;
    }
    lake_deck_lib::run(args.minimized);
}
