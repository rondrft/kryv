use std::fmt;
use std::str::FromStr;

/// Three numbers, and a stage if it is a preview, such as `1.2.3-beta.1`. `ui/scripts/version.mjs` accepts
/// the same ones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u32, u32, u32, Stage);

/// In the order in which they come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Stage {
    Alpha(u32),
    Beta(u32),
    Candidate(u32),
    #[default]
    Final,
}

impl Version {
    /// Whether it comes before the final version with the same numbers.
    pub fn is_preview(self) -> bool {
        self.3 != Stage::Final
    }
}

fn number(text: Option<&str>) -> Result<u32, ()> {
    let text = text.ok_or(())?;
    let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
    // One version has one way to write it.
    if !is_number || text.len() > 9 || (text.len() > 1 && text.starts_with('0')) {
        return Err(());
    }
    text.parse().map_err(drop)
}

impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (numbers, stage) = match text.split_once('-') {
            None => (text, Stage::Final),
            Some((numbers, stage)) => {
                let (name, count) = stage.split_once('.').ok_or(())?;
                let count = number(Some(count))?;
                let stage = match name {
                    "alpha" => Stage::Alpha(count),
                    "beta" => Stage::Beta(count),
                    "rc" => Stage::Candidate(count),
                    _ => return Err(()),
                };
                (numbers, stage)
            }
        };
        let mut parts = numbers.split('.');
        let version = Self(
            number(parts.next())?,
            number(parts.next())?,
            number(parts.next())?,
            stage,
        );
        match parts.next() {
            Some(_) => Err(()),
            None => Ok(version),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)?;
        match self.3 {
            Stage::Alpha(count) => write!(f, "-alpha.{count}"),
            Stage::Beta(count) => write!(f, "-beta.{count}"),
            Stage::Candidate(count) => write!(f, "-rc.{count}"),
            Stage::Final => Ok(()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_in_the_order_in_which_they_are_released() {
        let order = [
            "0.9.9",
            "0.10.0-alpha.2",
            "0.10.0-beta.1",
            "0.10.0-beta.2",
            "0.10.0-beta.10",
            "0.10.0-rc.1",
            "0.10.0",
            "0.10.1-beta.1",
            "0.99.99",
            "1.0.0",
        ];
        for pair in order.windows(2) {
            let [earlier, later] = [pair[0], pair[1]].map(|it| it.parse::<Version>().unwrap());
            assert!(earlier < later, "{earlier} {later}");
        }
        for text in order {
            let version = text.parse::<Version>().unwrap();
            assert_eq!(version.to_string(), text);
            assert_eq!(version.is_preview(), text.contains('-'));
        }
    }

    #[test]
    fn nothing_else_is_a_version() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.03",
            "1.2.-3",
            "1.2.3-",
            "1.2.3-rc",
            "1.2.3-rc.",
            "1.2.3-rc.01",
            "1.2.3-rc.1.2",
            "1.2.3-rc.-1",
            "1.2.3-beta.1-rc.1",
            "1.2.3-Beta.1",
            "1.2.3-other.1",
            "1.2.3+build",
            "+1.2.3",
            "1.2.9999999999",
        ] {
            assert!(text.parse::<Version>().is_err(), "{text}");
        }
    }
}
