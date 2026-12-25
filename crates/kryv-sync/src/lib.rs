//! Protocol of a synchronization server: signing in through the browser, and signed requests.
//!
//! The server is not trusted. This crate checks the form of what it answers, and never sees what is
//! synchronized: whoever has the keys decides whether to believe the contents. Nothing here runs
//! until the user signs in.

#![forbid(unsafe_code)]

mod client;
mod error;
mod login;
mod server;
mod transport;
mod wire;

pub use client::{Client, Tokens};
pub use error::{Error, Result};
#[cfg(fuzzing)]
pub use login::fuzz_callback;
pub use login::{Cancel, Login, Provider, SignedIn};
pub use server::Server;
pub use transport::{HttpTransport, Request, Response, Transport};
#[cfg(fuzzing)]
pub use wire::fuzz_answer;
pub use wire::{
    AccountInfo, Change, Commit, Committed, Device, Head, Limits, Link, NewKeys, Page, Passkey,
    Push, Record, StoredKeys, Usage,
};
