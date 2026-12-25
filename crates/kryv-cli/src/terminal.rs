use std::io::{self, IsTerminal, Write};

use kryv_core::display_text;
use kryv_platform::Output;
use secrecy::SecretString;
use zeroize::Zeroizing;

use crate::layout::wrap;

/// How commands talk to the user.
pub trait Terminal {
    /// Prints a result, broken into lines that fit.
    fn print(&mut self, text: &str);
    /// Prints a result that somebody may copy, such as a value, without breaking its lines.
    fn verbatim(&mut self, text: &str) {
        self.print(text);
    }
    /// Prints a notice or an error, apart from the results.
    fn warn(&mut self, text: &str);
    /// Writes data for another program, exactly as it is.
    fn data(&mut self, text: &str) -> io::Result<()>;
    /// Columns of the screen, if there is one.
    fn width(&self) -> Option<usize> {
        None
    }
    /// Whether a person sees what is printed.
    fn is_screen(&self) -> bool;
    /// Asks for a secret without showing it.
    fn secret(&mut self, prompt: &str) -> io::Result<SecretString>;
    /// Opens a web page for the user.
    fn browse(&mut self, url: &str) -> io::Result<()>;
    /// Asks a yes or no question. Returns `None` if there is nobody to answer.
    fn confirm(&mut self, question: &str) -> io::Result<Option<bool>>;
}

/// The real console.
#[derive(Debug, Clone, Copy)]
pub struct Console;

impl Terminal for Console {
    fn print(&mut self, text: &str) {
        // Fails when the reader is gone, as in `kryv project list | head`.
        let _ = writeln!(io::stdout(), "{}", fitted(text, self.width()));
    }

    fn verbatim(&mut self, text: &str) {
        let _ = writeln!(io::stdout(), "{}", printable(text));
    }

    fn warn(&mut self, text: &str) {
        let width = columns(&io::stderr(), Output::Error);
        let _ = writeln!(io::stderr(), "{}", fitted(text, width));
    }

    fn width(&self) -> Option<usize> {
        columns(&io::stdout(), Output::Standard)
    }

    fn data(&mut self, text: &str) -> io::Result<()> {
        let mut output = io::stdout().lock();
        output.write_all(text.as_bytes())?;
        output.flush()
    }

    fn is_screen(&self) -> bool {
        io::stdout().is_terminal()
    }

    fn secret(&mut self, prompt: &str) -> io::Result<SecretString> {
        // Reads the console even if the input is redirected, so a script cannot pipe it in.
        let text = Zeroizing::new(rpassword::prompt_password(prompt)?);
        Ok(SecretString::from(text.as_str()))
    }

    fn browse(&mut self, url: &str) -> io::Result<()> {
        kryv_platform::open_in_browser(url)
    }

    fn confirm(&mut self, question: &str) -> io::Result<Option<bool>> {
        if !io::stdin().is_terminal() {
            return Ok(None);
        }
        let question = fitted(
            &format!("{question} [y/N]"),
            columns(&io::stderr(), Output::Error),
        );
        write!(io::stderr(), "{question} ")?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        let answer = answer.trim().to_ascii_lowercase();
        Ok(Some(matches!(answer.as_str(), "y" | "yes")))
    }
}

/// Columns that a line can take, only if the output is a screen. Another program gets every line
/// whole.
fn columns(stream: &impl IsTerminal, output: Output) -> Option<usize> {
    if !stream.is_terminal() {
        return None;
    }
    // In the last column, the classic console would add an empty line.
    kryv_platform::terminal_width(output)?.checked_sub(1)
}

fn fitted(text: &str, width: Option<usize>) -> String {
    let text = printable(text);
    match width {
        Some(width) => wrap(&text, width),
        None => text,
    }
}

/// The commands clean the names that they show. This is for whatever they may have missed.
fn printable(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(display_text).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::printable;

    #[test]
    fn control_characters_are_replaced() {
        assert_eq!(printable("a\x1b[2Jb\r\nc"), "a\u{fffd}[2Jb\u{fffd}\nc");
        assert_eq!(printable("a\u{202e}b"), "a\u{fffd}b");
    }
}
