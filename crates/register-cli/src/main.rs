use clap::Parser;

#[derive(Parser)]
#[command(name = "register", version, about = "Versioned shared project folders")]
struct Cli {}

fn main() {
    Cli::parse();
}
