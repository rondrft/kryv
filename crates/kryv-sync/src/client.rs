use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kryv_crypto::{DeviceKey, sha256};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;

use crate::wire::{
    self, Codes, Devices, Failure, Id, NewName, PageToOpen, Passkeys, PutKeys, Session, Start,
    Started, Version, encode,
};
use crate::{
    AccountInfo, Commit, Committed, Device, Error, Head, Page, Passkey, Push, Request, Response,
    Result, Server, StoredKeys, Transport,
};

/// Everything but a page of changes is small.
const SMALL: usize = 256 * 1024;
/// A page can end with a link of the largest size after being almost full.
const LARGE: usize = 24 * 1024 * 1024;

/// What a device presents, besides its signature.
#[derive(Debug, Clone)]
pub struct Tokens {
    /// For every request.
    pub access: SecretString,
    /// When it stops working, in Unix milliseconds by the clock of this computer.
    pub access_until: i64,
    /// To replace both.
    pub refresh: SecretString,
}

impl Tokens {
    pub(crate) fn new(session: Session) -> Self {
        Self {
            access: session.access,
            access_until: now_ms() + i64::from(session.seconds) * 1000,
            refresh: session.refresh,
        }
    }
}

/// Signs and sends the requests of a device.
pub struct Client {
    server: Server,
    transport: Arc<dyn Transport>,
    key: DeviceKey,
    tokens: Tokens,
    /// What to add to the clock of this computer, in milliseconds.
    skew: AtomicI64,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

impl Client {
    /// Does not send anything.
    pub fn new(
        server: Server,
        transport: Arc<dyn Transport>,
        key: DeviceKey,
        tokens: Tokens,
    ) -> Self {
        Self {
            server,
            transport,
            key,
            tokens,
            skew: AtomicI64::new(0),
        }
    }

    /// Changes the tokens, which another program may have renewed.
    pub fn set_tokens(&mut self, tokens: Tokens) {
        self.tokens = tokens;
    }

    /// Returns the key of this device, to protect it before storing it.
    pub fn key(&self) -> &DeviceKey {
        &self.key
    }

    /// Returns the current tokens.
    pub fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    /// Replaces the tokens. Store them before using them: the old ones stop working as soon as the
    /// new ones are used.
    pub fn renew(&mut self) -> Result<Tokens> {
        let answer = self.call(
            "POST",
            "/v1/auth/renew",
            Vec::new(),
            SMALL,
            &self.tokens.refresh,
        )?;
        let session: Session = wire::read(&answer)?;
        self.tokens = Tokens::new(session);
        Ok(self.tokens.clone())
    }

    /// Ends the session and removes this device from the account.
    pub fn sign_out(&self) -> Result<()> {
        self.send("DELETE", "/v1/auth/session", Vec::new())
    }

    /// Returns the account.
    pub fn account(&self) -> Result<AccountInfo> {
        self.get("/v1/account", SMALL)
    }

    /// Deletes the account and everything in it. Needs a recent sign-in.
    pub fn delete_account(&self) -> Result<()> {
        self.send("DELETE", "/v1/account", Vec::new())
    }

    /// Returns the devices of the account, oldest first.
    pub fn devices(&self) -> Result<Vec<Device>> {
        Ok(self.get::<Devices>("/v1/devices", SMALL)?.devices)
    }

    /// Removes a device from the account, at once. Needs a recent sign-in.
    pub fn revoke(&self, device: &[u8; 16]) -> Result<()> {
        let path = format!("/v1/devices/{}", Id(*device));
        self.send("DELETE", &path, Vec::new())
    }

    /// Returns the passkeys of the account.
    pub fn passkeys(&self) -> Result<Vec<Passkey>> {
        Ok(self.get::<Passkeys>("/v1/passkeys", SMALL)?.passkeys)
    }

    /// Returns the page where the browser creates a passkey. Needs a recent sign-in.
    pub fn add_passkey(&self, name: &str) -> Result<String> {
        let body = json(&NewName { name })?;
        let answer = self.call("POST", "/v1/passkeys", body, SMALL, &self.tokens.access)?;
        let page: PageToOpen = wire::read(&answer)?;
        // The browser opens it, so it can only be the page of this server that does this.
        let start = format!("{}/v1/passkeys/add#", self.server);
        let is_token = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
        let ticket = page.url.strip_prefix(&start);
        match ticket.is_some_and(|it| it.len() <= 100 && it.bytes().all(is_token)) {
            true => Ok(page.url),
            false => Err(Error::BadAnswer),
        }
    }

    /// Removes a passkey. Needs a recent sign-in.
    pub fn remove_passkey(&self, passkey: &[u8; 16]) -> Result<()> {
        let path = format!("/v1/passkeys/{}", Id(*passkey));
        self.send("DELETE", &path, Vec::new())
    }

    /// Creates recovery codes, which replace the previous ones. Needs a recent sign-in.
    pub fn create_recovery_codes(&self) -> Result<Vec<SecretString>> {
        let path = "/v1/recovery-codes";
        let answer = self.call("POST", path, Vec::new(), SMALL, &self.tokens.access)?;
        Ok(wire::read::<Codes>(&answer)?.codes)
    }

    /// Stops signing in with GitHub. Needs a recent sign-in.
    pub fn disconnect_github(&self) -> Result<()> {
        self.send("DELETE", "/v1/providers/github", Vec::new())
    }

    /// Returns the wrapped keys, if there are any.
    pub fn keys(&self) -> Result<Option<StoredKeys>> {
        match self.get::<StoredKeys>("/v1/keys", SMALL) {
            Err(Error::NotFound) => Ok(None),
            Ok(keys) if keys.version == 0 || keys.generation == 0 => Err(Error::BadAnswer),
            result => result.map(Some),
        }
    }

    /// Replaces the wrapped keys if their version is still `base` and they are of the vault key that the
    /// account uses, and returns the new version.
    pub fn put_keys(&self, base: u64, generation: u64, contents: &[u8]) -> Result<u64> {
        let body = json(&PutKeys {
            base,
            generation,
            contents,
        })?;
        let answer = self.call("PUT", "/v1/keys", body, SMALL, &self.tokens.access)?;
        let version = wire::read::<Version>(&answer)?.version;
        if version <= base {
            return Err(Error::BadAnswer);
        }
        Ok(version)
    }

    /// Sends a group of changes, which has to be on top of the last one.
    pub fn push(&self, push: &Push) -> Result<Head> {
        self.post("/v1/sync/push", push)
    }

    /// Returns what comes after a link.
    pub fn pull(&self, generation: u64, after: u64) -> Result<Page> {
        let path = format!("/v1/sync/pull?generation={generation}&after={after}");
        self.get(&path, LARGE)
    }

    /// Starts changing the vault key, and returns the id of the change. What an earlier one had sent is
    /// forgotten. Needs a recent sign-in.
    pub fn start_rotation(&self, generation: u64) -> Result<[u8; 16]> {
        let started: Started = self.post("/v1/sync/rotation", &Start { generation })?;
        match started.generation == generation.saturating_add(1) {
            true => Ok(started.rotation),
            false => Err(Error::BadAnswer),
        }
    }

    /// Sends a group under the new key, which nobody sees until the change ends.
    pub fn push_rotation(&self, rotation: &[u8; 16], push: &Push) -> Result<Head> {
        self.post(
            &format!("/v1/sync/rotation/{}/push", encode(rotation)),
            push,
        )
    }

    /// Changes everything at once.
    pub fn commit_rotation(&self, commit: &Commit) -> Result<Committed> {
        self.post("/v1/sync/rotation/commit", commit)
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: &impl serde::Serialize) -> Result<T> {
        wire::read(&self.call("POST", path, json(body)?, SMALL, &self.tokens.access)?)
    }

    fn get<T: DeserializeOwned>(&self, path: &str, most: usize) -> Result<T> {
        wire::read(&self.call("GET", path, Vec::new(), most, &self.tokens.access)?)
    }

    fn send(&self, method: &'static str, path: &str, body: Vec<u8>) -> Result<()> {
        self.call(method, path, body, SMALL, &self.tokens.access)
            .map(drop)
    }

    fn call(
        &self,
        method: &'static str,
        path: &str,
        body: Vec<u8>,
        most: usize,
        token: &SecretString,
    ) -> Result<Vec<u8>> {
        let answer = self.attempt(method, path, body.clone(), most, token)?;
        if answer.status != 401 {
            return finish(answer);
        }
        let failure = Failure::read(&answer.body);
        let Some(now) = failure.now.filter(|_| failure.error == "clock") else {
            return Err(failure.into_error(401));
        };
        // The clock of this computer is wrong. A signature is only good for this server, so
        // believing the time that it says gives it nothing.
        self.skew
            .store(now.saturating_sub(now_ms()), Ordering::Relaxed);
        finish(self.attempt(method, path, body, most, token)?)
    }

    fn attempt(
        &self,
        method: &'static str,
        path: &str,
        body: Vec<u8>,
        most: usize,
        token: &SecretString,
    ) -> Result<Response> {
        let time = now_ms().saturating_add(self.skew.load(Ordering::Relaxed));
        let time = time.clamp(0, 9_999_999_999_999);
        let time = format!("{time:013}");
        let nonce = encode(&kryv_crypto::random_bytes::<16>()?);
        let token = token.expose_secret();
        let message = [
            "kryv/v1/request",
            self.server.as_str(),
            method,
            path,
            &hex(&sha256(&[&body])),
            &time,
            &nonce,
            &hex(&sha256(&[token.as_bytes()])),
        ]
        .join("\n");
        let mut headers = vec![
            ("Authorization", format!("Bearer {token}")),
            ("Kryv-Time", time),
            ("Kryv-Nonce", nonce),
            ("Kryv-Signature", encode(&self.key.sign(message.as_bytes()))),
        ];
        if !body.is_empty() {
            headers.push(("Content-Type", "application/json".into()));
        }
        self.transport.send(&Request {
            method,
            url: format!("{}{path}", self.server),
            headers,
            body,
            most,
        })
    }
}

pub(crate) fn finish(answer: Response) -> Result<Vec<u8>> {
    match answer.status {
        200 | 201 | 204 => Ok(answer.body),
        status => Err(Failure::read(&answer.body).into_error(status)),
    }
}

pub(crate) fn json(value: &impl serde::Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| Error::Refused)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn now_ms() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    i64::try_from(elapsed.unwrap_or_default().as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct Fixed(&'static str);

    impl Transport for Fixed {
        fn send(&self, _: &Request) -> Result<Response> {
            Ok(Response {
                status: 200,
                body: self.0.into(),
            })
        }
    }

    fn client(answer: &'static str) -> Client {
        let tokens = Tokens {
            access: "fake".into(),
            access_until: 0,
            refresh: "fake".into(),
        };
        let server = "https://sync.example".parse().unwrap();
        let key = DeviceKey::generate().unwrap();
        Client::new(server, Arc::new(Fixed(answer)), key, tokens)
    }

    #[test]
    fn the_browser_only_opens_the_page_for_passkeys_of_this_server() {
        let good = client(r#"{"url":"https://sync.example/v1/passkeys/add#aA0-_"}"#);
        assert!(good.add_passkey("Fake key").is_ok());
        for bad in [
            r#"{"url":"https://other.example/v1/passkeys/add#aA0"}"#,
            r#"{"url":"https://sync.example.other.example/v1/passkeys/add#aA0"}"#,
            r#"{"url":"https://sync.example/v1/other#aA0"}"#,
            r#"{"url":"https://sync.example/v1/passkeys/add#a&calc"}"#,
            r#"{"url":"file:///c:/windows/system32/calc.exe"}"#,
        ] {
            let result = client(bad).add_passkey("Fake key");
            assert!(matches!(result, Err(Error::BadAnswer)), "{bad}");
        }
    }

    #[test]
    fn recovery_codes_cannot_disguise_other_text() {
        let good = client(r#"{"codes":["FAKE-CODE-0000"]}"#);
        assert_eq!(good.create_recovery_codes().unwrap().len(), 1);
        for bad in [
            r#"{"codes":[]}"#,
            r#"{"codes":["short"]}"#,
            r#"{"codes":["FAKE-CODE-0000\u001b[2J"]}"#,
            r#"{"codes":["go to other.example now"]}"#,
        ] {
            let result = client(bad).create_recovery_codes();
            assert!(matches!(result, Err(Error::BadAnswer)), "{bad}");
        }
    }
}
