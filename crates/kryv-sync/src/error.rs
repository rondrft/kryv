use crate::wire::Device;

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Failures of a request or of a sign-in. None of them carry secrets, nor text of the server.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The address is not one of a server.
    #[error("the address of the server is not valid; it has to start with https://")]
    BadServer,
    /// There is no answer: no network, or no server.
    #[error("the server cannot be reached")]
    Unreachable(#[source] std::io::Error),
    /// The answer does not make sense.
    #[error("the server gave an answer that does not make sense")]
    BadAnswer,
    /// The server failed.
    #[error("the server has a problem; try again later")]
    ServerFailed,
    /// Too many requests.
    #[error("the server asks to wait {0} seconds")]
    SlowDown(u64),
    /// The tokens are not valid any more.
    #[error("the session with the server has ended")]
    SessionEnded,
    /// The user removed this device from the account.
    #[error("this computer was removed from the account")]
    Revoked,
    /// It has to be asked right after signing in.
    #[error("sign in again to do this")]
    SignInAgain,
    /// The user did not finish the sign-in in the browser.
    #[error("the sign-in was not completed")]
    NotSignedIn,
    /// Whoever asked for the sign-in does not want it any more.
    #[error("the sign-in was cancelled")]
    Cancelled,
    /// The plan has no room for another device.
    #[error("the plan allows {most} devices, and they are all in use")]
    TooManyDevices {
        /// How many there can be.
        most: u32,
        /// The ones that there are.
        devices: Vec<Device>,
    },
    /// The plan has no room for more projects.
    #[error("the plan allows {0} synchronized projects")]
    TooManyProjects(u32),
    /// The plan has no room for more data.
    #[error("the account has no space left on the server")]
    Full,
    /// It would leave the user without a safe way to sign in.
    #[error("the account would be left without enough ways to sign in")]
    LastWayIn,
    /// Another device was faster.
    #[error("another device changed the same thing at the same time")]
    Conflict,
    /// The vault key of the account is another one.
    #[error("another device changed the vault key of the account")]
    Rotated,
    /// There is no such thing.
    #[error("the server does not have it")]
    NotFound,
    /// The server does not accept the request, which is a defect of one of the two.
    #[error("the server refused the request")]
    Refused,
    /// The key of this device could not be used.
    #[error(transparent)]
    Crypto(#[from] kryv_crypto::Error),
}
