const DEFAULT_PORTS: [(&str, &str); 5] = [
    ("https", "443"),
    ("http", "80"),
    ("ssh", "22"),
    ("git+ssh", "22"),
    ("git", "9418"),
];

/// Reduces the URL of a git remote to `host/path`, so that every way of writing the same remote
/// gives the same text.
///
/// The host is lowercased; the path is not, because some servers tell them apart. Credentials,
/// default ports, the query and the `.git` suffix are dropped. Returns `None` for local paths
/// and anything else without a host.
pub fn normalize_remote(url: &str) -> Option<String> {
    let url = url.trim();
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (authority, path, default_port) = match url.split_once("://") {
        Some((scheme, rest)) => {
            let scheme = scheme.to_ascii_lowercase();
            let (_, port) = DEFAULT_PORTS.iter().find(|(name, _)| *name == scheme)?;
            let (authority, path) = rest.split_once('/')?;
            (authority, path, Some(*port))
        }
        None => {
            let (authority, path) = split_scp(url)?;
            (authority, path, None)
        }
    };
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match default_port {
        Some(port) => host
            .strip_suffix(port)
            .and_then(|host| host.strip_suffix(':'))
            .unwrap_or(host),
        None => host,
    };
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    // Also refuses the empty host. One more dot at the end is not a host, and dropping it each time would
    // give another text.
    if host.is_empty()
        || host.ends_with('.')
        || host.starts_with(':')
        || host.contains(['/', '\\', '?', '#'])
    {
        return None;
    }

    let path = path.split(['?', '#']).next()?;
    let mut segments: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
    let last = segments.pop()?;
    let last = last.strip_suffix(".git").unwrap_or(last);
    if !last.is_empty() {
        segments.push(last);
    }
    if segments.is_empty() || segments.iter().any(|part| matches!(*part, "." | "..")) {
        return None;
    }
    Some(format!("{host}/{}", segments.join("/")))
}

/// Splits the `user@host:path` form. A colon after a slash, or after a single letter, belongs to
/// a local path instead.
fn split_scp(url: &str) -> Option<(&str, &str)> {
    let colon = if let Some(bracket) = url.find("]:") {
        bracket + 1
    } else {
        url.find(':')?
    };
    let (authority, path) = (&url[..colon], &url[colon + 1..]);
    let is_drive = authority.len() == 1;
    (!is_drive && !authority.contains(['/', '\\'])).then_some((authority, path))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn equivalent_urls_share_one_form() {
        for url in [
            "git@github.com:acme/carrito.git",
            "github.com:acme/carrito",
            "https://github.com/acme/carrito",
            "https://github.com/acme/carrito.git",
            "https://github.com/acme/carrito/",
            "https://GitHub.com:443/acme/carrito.git",
            "https://user:fake-token@github.com/acme/carrito.git",
            "https://user%40mail:fake@github.com/acme//carrito?ref=x#y",
            "ssh://git@github.com/acme/carrito.git",
            "SSH://git@github.com:22/acme/carrito.git",
            "git+ssh://git@github.com/acme/carrito",
            "git://github.com:9418/acme/carrito.git",
            "  https://github.com/acme/carrito\n",
        ] {
            assert_eq!(
                normalize_remote(url).as_deref(),
                Some("github.com/acme/carrito"),
                "{url:?}"
            );
        }
    }

    #[test]
    fn distinct_repositories_stay_distinct() {
        for (url, expected) in [
            ("https://github.com/Acme/Carrito", "github.com/Acme/Carrito"),
            ("https://git.corp:8443/a/b", "git.corp:8443/a/b"),
            ("https://gitlab.com/a/b/c.git", "gitlab.com/a/b/c"),
            ("ssh://git@[::1]:2222/a/b", "[::1]:2222/a/b"),
            ("git@[::1]:a/b.git", "[::1]/a/b"),
            (
                "https://github.com/acme/x.github.io",
                "github.com/acme/x.github.io",
            ),
        ] {
            assert_eq!(normalize_remote(url).as_deref(), Some(expected), "{url}");
        }
    }

    #[test]
    fn remotes_without_a_host_have_no_form() {
        for url in [
            "",
            "/srv/git/carrito.git",
            "../carrito",
            "./a:b",
            r"C:\repos\carrito",
            "C:/repos/carrito",
            "file:///srv/git/carrito.git",
            "ext::sh -c touch% /tmp/x",
            "https://github.com",
            "https://github.com/",
            "https://github.com/.git",
            "https://github.com/a/../b",
            "https:///a/b",
            "https://user@/a/b",
            "git@github.com:",
            "https://../a/b",
            "https://.../a/b",
            "git@..:a/b",
            "..:a/b",
            "https://github.com../a/b",
        ] {
            assert_eq!(normalize_remote(url), None, "{url:?}");
        }
    }

    proptest! {
        #[test]
        fn arbitrary_text_never_panics_and_is_stable(url in any::<String>()) {
            if let Some(normal) = normalize_remote(&url) {
                let again = normalize_remote(&format!("https://{normal}"));
                prop_assert!(!normal.contains(char::is_whitespace));
                // A doubled suffix such as `x.git.git` loses one at a time, as in git itself.
                if !normal.ends_with(".git") {
                    prop_assert_eq!(again.as_deref(), Some(normal.as_str()));
                }
            }
        }

        #[test]
        fn every_spelling_agrees(
            host in "[a-zA-Z][a-zA-Z0-9-]{1,10}\\.[a-z]{2,3}",
            user in "[a-z]{1,8}",
            password in "[a-zA-Z0-9%:]{0,12}",
            path in "[a-zA-Z0-9_-]{1,8}(/[a-zA-Z0-9_.-]{0,6}[a-zA-Z0-9_-]){1,3}",
            suffix in prop_oneof![Just(""), Just(".git"), Just("/"), Just(".git/")],
        ) {
            let expected = Some(format!("{}/{path}", host.to_lowercase()));
            for url in [
                format!("https://{host}/{path}{suffix}"),
                format!("https://{user}:{password}@{host}/{path}{suffix}"),
                format!("ssh://{user}@{host}/{path}{suffix}"),
                format!("{user}@{host}:{path}{suffix}"),
            ] {
                prop_assert_eq!(&normalize_remote(&url), &expected, "{}", url);
            }
        }
    }
}
