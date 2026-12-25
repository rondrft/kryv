use std::fmt;
use std::str::FromStr;

/// Three numbers. Releases have nothing after them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u32, u32, u32);

impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let number = |text: Option<&str>| {
            let text = text.ok_or(())?;
            let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
            // One version has one way to write it.
            if !is_number || (text.len() > 1 && text.starts_with('0')) {
                return Err(());
            }
            text.parse().map_err(drop)
        };
        let mut parts = text.split('.');
        let version = Self(
            number(parts.next())?,
            number(parts.next())?,
            number(parts.next())?,
        );
        match parts.next() {
            Some(_) => Err(()),
            None => Ok(version),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        let version = |text: &str| text.parse::<Version>().unwrap();
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert_eq!(version("1.2.3").to_string(), "1.2.3");
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.03",
            "1.2.-3",
            "1.2.3-rc",
            "+1.2.3",
            "1.2.99999999999",
        ] {
            assert!(text.parse::<Version>().is_err(), "{text}");
        }
    }
}
