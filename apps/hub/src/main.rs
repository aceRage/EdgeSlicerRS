//! `edge-hub`: the Mobile Hub without the desktop app (`edge_hub`), for a
//! computer that is always on. It has no window: what the app's dialog
//! does is done by its commands, and a phone scans the code it draws in
//! the terminal. It is described in docs/HUB.md.

mod commands;
mod printers;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match commands::run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("edge-hub: {error}");
            ExitCode::FAILURE
        }
    }
}
