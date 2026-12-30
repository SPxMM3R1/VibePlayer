#![windows_subsystem = "windows"]
use vibeplayer::{app, win};

fn main() {
    let args = std::env::args().skip(1).collect();
    if let Err(e) = app::run(args) {
        win::error(&format!("VibePlayer no pudo iniciar.\n\n{e}"));
        std::process::exit(1)
    }
}
