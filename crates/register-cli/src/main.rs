mod args;
#[cfg(test)]
#[path = "../tests/cloud/mod.rs"]
mod cloud;
mod commands;
mod out;
mod text;

use std::io::{IsTerminal, Read};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use register_core::engine::{Engine, Error, Secret, local};
use serde_json::json;

use crate::args::{Cli, Command};
use crate::out::Out;
use crate::text::problem_text;

enum Failure {
    Engine(Error),
    Input(std::io::Error),
    FolderNotEmpty { folder: String, project: String },
    Command(String),
}

impl Failure {
    fn message(self) -> String {
        match self {
            Self::Engine(error) => {
                let mut lines = vec![error.to_string()];
                if let Error::BlockedByFiles(problems) = &error {
                    lines.extend(problems.iter().map(problem_text));
                }
                lines.join("\n")
            }
            Self::Input(error) => format!("could not read the input: {error}"),
            Self::FolderNotEmpty { folder, project } => format!(
                "there is already a folder {folder:?} with other files in it; compare \
                 it with the shared version with `register compare {project:?}`, or \
                 rename it"
            ),
            Self::Command(message) => message,
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Engine(error)
    }
}

type Outcome = Result<(), Failure>;

struct Input<'a> {
    stdin: &'a mut dyn Read,
    terminal: bool,
    passphrase: Option<&'a Secret>,
}

impl Input<'_> {
    fn read_code(&mut self, what: &str) -> Result<Secret, Failure> {
        if self.terminal {
            eprintln!("Paste the {what}, then press Ctrl-D:");
        }
        let mut text = String::new();
        self.stdin
            .read_to_string(&mut text)
            .map_err(Failure::Input)?;
        Ok(Secret::new(text))
    }
}

async fn run(cli: &Cli) -> Outcome {
    let engine = match (&cli.local_storage, &cli.local_keychain) {
        (Some(storage), Some(keys)) => Engine::new(
            Arc::new(local::Keys(keys.clone())),
            Arc::new(local::Folder(storage.clone())),
        ),
        _ => Engine::system(),
    };
    let out = if cli.json { Out::Json } else { Out::Text };
    let mut stdin = std::io::stdin();
    let passphrase = match cli.command {
        Command::Join(_) | Command::JoinAgain | Command::Invite(_) => {
            std::env::var("REGISTER_PASSPHRASE").ok().map(Secret::new)
        }
        _ => None,
    };
    let input = Input {
        terminal: stdin.is_terminal(),
        stdin: &mut stdin,
        passphrase: passphrase.as_ref(),
    };
    commands::run(cli, &engine, &out, input).await
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let message = error.message();
            if cli.json {
                println!("{}", json!({ "error": message }));
            } else {
                eprintln!("register: {message}");
            }
            ExitCode::FAILURE
        }
    }
}
