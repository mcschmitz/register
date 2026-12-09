// Without this, Windows opens a console window next to the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    match register_desktop::Mode::from_args(std::env::args().skip(1)) {
        Ok(mode) => register_desktop::run(mode),
        Err(message) => {
            eprintln!("register: {message}");
            std::process::exit(2);
        }
    }
}
