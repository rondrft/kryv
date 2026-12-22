use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

const EXIT_CODES: &str = "\
Exit codes:
  0    success
  1    unexpected failure
  2    wrong usage
  3    vault locked, or wrong password
  4    vault, project or file not found
  5    ambiguous project
  6    conflicting changes
  7    git tracks a private file
  8    a check found something that needs attention
  125  `kryv run` failed before starting the program; otherwise it returns the program's code";

/// Encrypted vault for the .env files of your projects.
#[derive(Debug, Parser)]
#[command(name = "kryv", version, after_help = EXIT_CODES)]
pub struct Args {
    /// Folder to work in, instead of the current one
    #[arg(short = 'C', long = "dir", value_name = "FOLDER", global = true)]
    pub folder: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create the vault
    Init,
    /// Unlock the vault until it goes unused for 15 minutes
    Unlock {
        /// Use the recovery key instead of the password
        #[arg(long)]
        recovery: bool,
    },
    /// Lock the vault now
    Lock,
    /// Manage the master password
    #[command(subcommand)]
    Password(PasswordCommand),
    /// Manage the projects in the vault
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Check the installation, the vault and the folders of the projects
    Doctor {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Compare the env files of this project with the vault
    Status {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Compare two environments, by name and not by value
    Diff {
        /// Env file of this project, such as .env.production; the name of a project; or one file
        /// of a project, as PROJECT:FILE
        left: String,
        /// What to compare it with, written in the same way
        right: String,
        /// Show the values too
        #[arg(long)]
        values: bool,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Store the env files of this project in the vault
    Push {
        /// File to store, relative to the project; all of them by default
        #[arg(short, long = "file", value_name = "FILE")]
        files: Vec<String>,
        /// Fail if a key is assigned more than once, instead of taking the last value
        #[arg(long)]
        strict: bool,
        /// Store the files even if the vault has newer values
        #[arg(long)]
        force: bool,
        /// Do not ask before removing variables from the vault
        #[arg(short, long)]
        yes: bool,
    },
    /// Write the env files of this project from the vault
    Pull {
        /// File to write, relative to the project; all of them by default
        #[arg(short, long = "file", value_name = "FILE")]
        files: Vec<String>,
        /// Overwrite files that were edited
        #[arg(long)]
        force: bool,
    },
    /// Look for the values of this project in its git repository, history included
    Leaks {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Run a program with the variables of this project, without writing them to disk
    Run {
        /// File to take variables from, relative to the project; later ones win.
        /// By default, .env and then .env.local
        #[arg(short, long = "file", value_name = "FILE")]
        files: Vec<String>,
        /// Program and its arguments
        #[arg(last = true, required = true, value_name = "COMMAND")]
        command: Vec<OsString>,
    },
    /// Show when a variable changed, and restore a previous value
    History {
        /// Name of the variable
        key: String,
        /// File of the variable; .env.local and then .env by default
        #[arg(short, long, value_name = "FILE")]
        file: Option<String>,
        /// Show the values too
        #[arg(long, conflicts_with = "restore")]
        values: bool,
        /// Give the variable the value with this number, and bring it back if it was deleted
        #[arg(long, value_name = "NUMBER")]
        restore: Option<usize>,
        /// Print the result as JSON
        #[arg(long, conflicts_with = "restore")]
        json: bool,
    },
    /// Save an encrypted backup, which opens with the same password and recovery key
    ///
    /// With --format, saves the variables of this project instead, without encryption, for programs
    /// that cannot be started with `kryv run`.
    Export {
        /// New file to create, such as backup.kryv; `-` writes the variables to another program
        target: PathBuf,
        /// Save the variables of this project in this format, NOT encrypted
        #[arg(long)]
        format: Option<ExportFormat>,
        /// File to take variables from, as in `kryv run`
        #[arg(short, long = "file", value_name = "FILE", requires = "format")]
        files: Vec<String>,
    },
    /// Print a script that completes the commands in a shell
    Completions {
        /// Shell to write it for
        shell: Shell,
    },
    /// Restore a backup
    Import {
        /// File made with `kryv export`
        backup: PathBuf,
        /// Replace the current vault, keeping a copy of it
        #[arg(long)]
        replace: bool,
        /// Use the recovery key instead of the password
        #[arg(long)]
        recovery: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ExportFormat {
    /// Lines for `docker run --env-file`
    Docker,
    /// A JSON object
    Json,
    /// `export` lines for a POSIX shell
    Shell,
    /// `$env:` lines for PowerShell
    Powershell,
}

#[derive(Debug, Subcommand)]
pub enum PasswordCommand {
    /// Replace the master password; the recovery key stays the same
    Change {
        /// Use the recovery key instead of the current password
        #[arg(long)]
        recovery: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// Add this folder to the vault as a project
    Add {
        /// Name in the vault; the name of the folder by default
        #[arg(long)]
        name: Option<String>,
        /// Add it even if it looks like a project that is already in the vault
        #[arg(long)]
        new: bool,
    },
    /// List the projects in the vault
    List {
        /// List the deleted ones, which can be restored
        #[arg(long)]
        deleted: bool,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Link this folder to a project in the vault
    Link {
        /// Name of the project, or the start of its id
        project: String,
    },
    /// Delete a project from the vault, leaving its folder alone
    Remove {
        /// Name of the project, or the start of its id
        project: String,
        /// Do not ask for confirmation
        #[arg(short, long)]
        yes: bool,
    },
    /// Restore a deleted project with all its variables
    Restore {
        /// Name of the project, or the start of its id
        project: String,
    },
    /// Search the watched folders for projects
    Scan {
        /// Root folder to start watching
        #[arg(value_name = "FOLDER")]
        root: Option<PathBuf>,
        /// How many levels below the folder to search
        #[arg(long, default_value_t = 3, requires = "root",
              value_parser = clap::value_parser!(u32).range(0..=10))]
        depth: u32,
    },
}
