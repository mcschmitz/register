mod args;
#[cfg(test)]
#[path = "../tests/cloud/mod.rs"]
mod cloud;
mod commands;
mod out;
mod text;

use std::process::ExitCode;

use clap::Parser;
use register_core::engine::Error;
use serde_json::json;

use crate::args::Cli;
use crate::commands::run;
use crate::text::problem_text;

struct Failure(String);

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let mut lines = vec![error.to_string()];
        if let Error::BlockedByFiles(problems) = &error {
            lines.extend(problems.iter().map(problem_text));
        }
        Self(lines.join("\n"))
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self(format!("could not read the input: {error}"))
    }
}

type Outcome = Result<(), Failure>;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(message)) => {
            if cli.json {
                println!("{}", json!({ "error": message }));
            } else {
                eprintln!("register: {message}");
            }
            ExitCode::FAILURE
        }
    }
}
