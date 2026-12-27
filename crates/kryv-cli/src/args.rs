use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args as ClapArgs, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

pub const EXIT_CODES: &str = "\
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
  9    the server cannot be reached, or has a problem
  125  `kryv run` failed before starting the program; otherwise it returns the program's code";

/// Encrypted vault for the .env files of your projects.
#[derive(Debug, Parser)]
#[command(name = "kryv", version)]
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
        /// Print a report for a bug report instead, without names, values or folders
        #[arg(long, conflicts_with = "json")]
        report: bool,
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
    /// Keep the vault in an account of a server, encrypted, or bring it to this computer
    Login(LoginOptions),
    /// Take this computer out of the account, leaving the projects here
    Logout,
    /// Exchange changes with the other computers of the account
    Sync {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// See the computers of the account, and remove them
    Devices {
        #[command(subcommand)]
        command: Option<DevicesCommand>,
    },
    /// See the account and its plan, and choose what is synchronized
    Account {
        #[command(subcommand)]
        command: Option<AccountCommand>,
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

#[derive(Debug, Subcommand)]
pub enum SignInCommand {
    /// List the ways to sign in
    List,
    /// Add a passkey, which your browser creates
    AddPasskey {
        /// Name to tell it apart, such as the place where it is
        name: String,
        /// How to prove who you are, if the server asks
        #[arg(long = "with", value_enum, default_value_t = Method::Github)]
        method: Method,
    },
    /// Remove a passkey
    RemovePasskey {
        /// Name of the passkey, or the start of its id
        passkey: String,
        /// How to prove who you are, if the server asks
        #[arg(long = "with", value_enum, default_value_t = Method::Github)]
        method: Method,
    },
    /// Create recovery codes, which replace the previous ones; they do not open the vault
    RecoveryCodes {
        /// How to prove who you are, if the server asks
        #[arg(long = "with", value_enum, default_value_t = Method::Github)]
        method: Method,
    },
    /// Stop signing in with GitHub; it needs two passkeys, or one and a recovery code
    DisconnectGithub {
        /// How to prove who you are, if the server asks
        #[arg(long = "with", value_enum, default_value_t = Method::Passkey)]
        method: Method,
    },
}

#[derive(Debug, ClapArgs)]
pub struct LoginOptions {
    /// Address of the server; KRYV_SERVER or the one of the last time by default
    #[arg(long, value_name = "URL")]
    pub server: Option<String>,
    /// How to prove who you are
    #[arg(long = "with", value_enum, default_value_t = Method::Github)]
    pub method: Method,
    /// Name to show for this computer
    #[arg(long)]
    pub name: Option<String>,
    /// Open the vault of the account with the recovery key, and choose another password
    #[arg(long)]
    pub recovery_key: bool,
    /// Put aside the vault of this computer if the account has another one
    #[arg(long)]
    pub replace_vault: bool,
    /// The account has no Secret Key, or it will not have one: only a very strong password protects it
    #[arg(long)]
    pub no_secret_key: bool,
    /// Save the Secret Key, if a new one is created, to this file, NOT encrypted
    #[arg(long, value_name = "FILE")]
    pub kit: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Method {
    /// Your GitHub account
    Github,
    /// A passkey that you added to the account
    Passkey,
    /// One of the codes for emergencies
    RecoveryCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Side {
    /// The value of this computer
    Mine,
    /// The value of the other computer
    Theirs,
}

#[derive(Debug, Subcommand)]
pub enum DevicesCommand {
    /// List them
    List {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove another computer, which loses access at once
    Remove {
        /// Name of the computer, or the start of its id
        device: String,
        /// Do not ask for confirmation
        #[arg(short, long)]
        yes: bool,
        /// How to prove who you are, if the server asks
        #[arg(long = "with", value_enum, default_value_t = Method::Github)]
        method: Method,
    },
}

#[derive(Debug, Subcommand)]
pub enum AccountCommand {
    /// See and change how you sign in to the account
    SignIn {
        #[command(subcommand)]
        command: Option<SignInCommand>,
    },
    /// Show the account, its plan and what is synchronized
    Show {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Create another Secret Key, and use the password of this computer for the account
    SecretKey {
        /// Stop using one, which needs a very strong password
        #[arg(long, conflicts_with = "kit")]
        off: bool,
        /// Save it to this file, NOT encrypted
        #[arg(long, value_name = "FILE")]
        kit: Option<PathBuf>,
    },
    /// Change the key that encrypts everything, so a computer that was removed reads nothing new. Also
    /// continues a change that was cut, and accepts the one that another computer made
    NewKey {
        /// Forget a change that has not reached the server
        #[arg(long, conflicts_with_all = ["kit", "no_secret_key", "recovery_key"])]
        cancel: bool,
        /// Accept a key without a Secret Key, if you know that the account has none
        #[arg(long)]
        no_secret_key: bool,
        /// Accept a key with its recovery key, if you lost its Secret Key. Asks for a new password
        #[arg(long, conflicts_with = "no_secret_key")]
        recovery_key: bool,
        /// Save the new Secret Key to this file, NOT encrypted
        #[arg(long, value_name = "FILE")]
        kit: Option<PathBuf>,
        /// How to prove who you are, if the server asks
        #[arg(long = "with", value_enum, default_value_t = Method::Github)]
        method: Method,
    },
    /// Synchronize a project that was excluded
    Include {
        /// Name of the project, or the start of its id
        project: String,
    },
    /// Keep a project only in the computers that have it, and remove it from the server
    Exclude {
        /// Name of the project, or the start of its id
        project: String,
    },
    /// List the variables that changed in two computers at the same time
    Conflicts {
        /// Show the values too
        #[arg(long)]
        values: bool,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Choose a value for one of those variables; the other one stays in its history
    Resolve {
        /// Start of the id that `kryv account conflicts` shows
        variable: String,
        /// Which value to use
        #[arg(long, value_enum)]
        keep: Side,
    },
    /// Delete the account and everything that the server has, leaving the projects here
    Delete {
        /// Do not ask for confirmation
        #[arg(short, long)]
        yes: bool,
        /// How to prove who you are, if the server asks
        #[arg(long = "with", value_enum, default_value_t = Method::Github)]
        method: Method,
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
