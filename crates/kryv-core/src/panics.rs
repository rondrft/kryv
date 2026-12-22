use std::io::{self, Write};
use std::panic;

/// Makes a panic say where it happened and nothing else. The usual message can hold data: slicing a
/// text at a bad position, for example, prints a part of the text.
pub fn hide_panic_messages() {
    panic::set_hook(Box::new(|info| {
        let mut errors = io::stderr();
        let _ = match info.location() {
            Some(at) => writeln!(
                errors,
                "kryv: internal error at {}:{}",
                at.file(),
                at.line()
            ),
            None => writeln!(errors, "kryv: internal error"),
        };
    }));
}
