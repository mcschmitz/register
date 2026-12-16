use std::collections::BTreeMap;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use clap::{Parser, Subcommand, ValueEnum};
use register_core::engine::{
    self, AbsentAnswer, AbsentFiles, BackupInfo, ChangePreview, ConflictChoice, Engine, Error,
    FileChange, FileProblem, FolderComparison, OwnerSetup, Phase, ProjectId, ProjectStatus,
    ProjectSummary, Register, RelPath, Secret, Settled, SharePreview, StorageProvider, VersionInfo,
    Warning, local,
};
use register_core::model::ContentHash;
use serde::Serialize;
use serde_json::json;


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
