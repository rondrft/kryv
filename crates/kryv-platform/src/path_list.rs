//! The text of a `PATH` variable, in the units that Windows keeps, which may not be valid Unicode.

use std::env;

const SEPARATOR: u16 = b';' as u16;

/// Whether an entry names the folder, however it is written.
pub fn contains(text: &[u16], folder: &[u16]) -> bool {
    let wanted = normalized(folder);
    text.split(|unit| *unit == SEPARATOR)
        .any(|entry| normalized(entry) == wanted)
}

/// Adds a folder at the end, unless an entry already names it. Returns whether it was added. Refuses
/// a folder that is empty or has characters that Windows would split or expand, with nothing.
pub fn insert(text: &mut Vec<u16>, folder: &[u16]) -> Option<bool> {
    let is_special = |unit: &u16| b";%\"\0".map(u16::from).contains(unit);
    if folder.is_empty() || folder.iter().any(is_special) {
        return None;
    }
    if contains(text, folder) {
        return Some(false);
    }
    match text.last() {
        None => text.extend(folder),
        // Keeps the separator last, so that removing the entry leaves the text as it was.
        Some(&SEPARATOR) => {
            text.extend(folder);
            text.push(SEPARATOR);
        }
        Some(_) => {
            text.push(SEPARATOR);
            text.extend(folder);
        }
    }
    Some(true)
}

/// Removes the last entry written exactly like this. Returns whether there was one.
pub fn remove(text: &mut Vec<u16>, entry: &[u16]) -> bool {
    if entry.is_empty() {
        return false;
    }
    let mut found = None;
    let mut start = 0;
    for part in text.split(|unit| *unit == SEPARATOR) {
        if part == entry {
            found = Some(start..start + part.len());
        }
        start += part.len() + 1;
    }
    let Some(mut range) = found else {
        return false;
    };
    // One separator goes with it.
    if range.end < text.len() {
        range.end += 1;
    } else if range.start > 0 {
        range.start -= 1;
    }
    text.drain(range);
    true
}

/// The folder that an entry names, to compare it with another one.
fn normalized(entry: &[u16]) -> String {
    let text = String::from_utf16_lossy(entry)
        .replace('"', "")
        .replace('/', "\\");
    expanded(text.trim()).trim_end_matches('\\').to_lowercase()
}

/// Replaces `%NAME%` like Windows does, which leaves unknown names as they are.
fn expanded(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        result.push_str(before);
        let value = after.split_once('%').and_then(|(name, tail)| {
            // Asking for a name with these characters is an error or a panic.
            let is_name = !name.is_empty() && !name.contains(['=', '\0']);
            let value = is_name.then(|| env::var(name).ok())??;
            Some((value, tail))
        });
        match value {
            Some((value, tail)) => {
                result.push_str(&value);
                rest = tail;
            }
            None => {
                result.push('%');
                rest = after;
            }
        }
    }
    result + rest
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn folders_that_windows_would_change_are_refused() {
        for folder in ["", r"C:\a;b", r"C:\%TEMP%", "C:\\\"a\"", "C:\\a\0"] {
            let mut text = wide(r"C:\one");
            assert_eq!(insert(&mut text, &wide(folder)), None, "{folder:?}");
            assert_eq!(text, wide(r"C:\one"));
        }
    }

    proptest! {
        #[test]
        fn removing_what_was_added_leaves_the_text_as_it_was(
            text in prop_oneof![
                prop::collection::vec(any::<u16>(), 0..40),
                "[a-c;%\"\\\\/ ]{0,40}".prop_map(|text| text.encode_utf16().collect()),
            ],
            folder in "[a-c]:(\\\\[a-c]{1,2}){1,2}",
        ) {
            let folder = wide(&folder);
            let mut changed = text.clone();
            if insert(&mut changed, &folder).unwrap() {
                prop_assert!(contains(&changed, &folder));
                prop_assert!(changed.starts_with(&text));
                prop_assert_eq!(insert(&mut changed, &folder), Some(false));
                prop_assert!(remove(&mut changed, &folder));
            }
            prop_assert_eq!(changed, text);
        }

        #[test]
        fn removing_an_entry_keeps_the_others(
            entries in prop::collection::vec("[a-b]{0,2}", 1..8),
            at in any::<prop::sample::Index>(),
        ) {
            let entry = at.get(&entries).clone();
            let mut text = wide(&entries.join(";"));
            let was_removed = remove(&mut text, &wide(&entry));
            prop_assert_eq!(was_removed, !entry.is_empty());
            let mut expected = entries.clone();
            if was_removed {
                let last = expected.iter().rposition(|it| *it == entry).unwrap();
                expected.remove(last);
            }
            prop_assert_eq!(text, wide(&expected.join(";")));
        }
    }
}
