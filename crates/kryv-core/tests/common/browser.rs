//! The browser of the user, for a local server with a simulated provider.

use std::io::{Read, Write};
use std::net::TcpStream;

/// Goes through a whole sign-in as `user`, which is a numeric id and a name.
pub fn sign_in(url: &str, user: &str) {
    let answer = finish(url, user, "yes");
    assert!(answer.contains("Go back to Kryv"), "{answer}");
}

pub fn finish(url: &str, user: &str, choice: &str) -> String {
    let server = url[..url.find("/v1/").unwrap()].to_owned();
    let start = get(url, "");
    let cookie = header(&start, "Set-Cookie").expect("no cookie");
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let provider = header(&start, "Location").expect("no provider");
    let back = header(&get(&format!("{provider}&user={user}"), ""), "Location").unwrap();
    let confirm = header(&get(&back, &cookie), "Location").expect("refused");
    let page = get(&format!("{server}{confirm}"), &cookie);
    let token = page.split("name=\"token\" value=\"").nth(1).unwrap();
    let token = token.split('"').next().unwrap();
    let body = format!("token={token}&answer={choice}");
    let done = request("POST", &format!("{server}/v1/auth/confirm"), &cookie, &body);
    get(&header(&done, "Location").expect("not confirmed"), "")
}

fn get(url: &str, cookie: &str) -> String {
    request("GET", url, cookie, "")
}

fn header(answer: &str, name: &str) -> Option<String> {
    let head = answer.split("\r\n\r\n").next().unwrap();
    let mut lines = head.lines().filter_map(|line| line.split_once(": "));
    let found = lines.find(|(found, _)| found.eq_ignore_ascii_case(name));
    found.map(|(_, value)| value.to_owned())
}

fn request(method: &str, url: &str, cookie: &str, body: &str) -> String {
    let rest = url.strip_prefix("http://").expect("not a local address");
    let (host, path) = rest.split_once('/').unwrap();
    // Windows takes two seconds to try the other address of `localhost`, where nobody listens.
    let mut stream = TcpStream::connect(host.replace("localhost", "127.0.0.1")).unwrap();
    write!(
        stream,
        "{method} /{path} HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie}\r\nConnection: close\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).into_owned()
}
