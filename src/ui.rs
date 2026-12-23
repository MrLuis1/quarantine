//! Terminal output and prompts.
//!
//! Progress and diagnostics go to stderr; command results (such as `list`) go to stdout so they
//! can be piped. Colors are used only when stderr is a terminal and `NO_COLOR` is unset.

use std::io::{self, BufRead, IsTerminal, Write};

/// Questions quarantine may ask the user. Injected so commands can be tested without a terminal.
pub trait Prompt {
    /// Asks a yes/no question; anything but `y`/`yes` is "no".
    ///
    /// # Errors
    ///
    /// When there is no terminal to ask on, or reading fails.
    fn confirm(&self, question: &str) -> io::Result<bool>;

    /// Reads a secret without echoing it.
    ///
    /// # Errors
    ///
    /// When there is no terminal to ask on, or reading fails.
    fn password(&self, prompt: &str) -> io::Result<String>;
}

/// Prompts on the controlling terminal; refuses when stdin is not a terminal.
#[derive(Debug, Default, Clone, Copy)]
pub struct TerminalPrompt;

impl Prompt for TerminalPrompt {
    fn confirm(&self, question: &str) -> io::Result<bool> {
        if !io::stdin().is_terminal() {
            return Err(io::Error::other(
                "no terminal to confirm on; pass --yes to proceed",
            ));
        }
        let mut err = io::stderr().lock();
        write!(err, "{question} [y/N] ")?;
        err.flush()?;
        drop(err);
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer)?;
        Ok(matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "y" | "yes"
        ))
    }

    fn password(&self, prompt: &str) -> io::Result<String> {
        if !io::stdin().is_terminal() {
            return Err(io::Error::other(
                "no terminal to read the password from; use --password-stdin",
            ));
        }
        rpassword::prompt_password(prompt)
    }
}

/// Styled progress messages on stderr.
#[derive(Debug, Clone, Copy)]
pub struct Ui {
    color: bool,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    /// Detects whether colors should be used.
    #[must_use]
    pub fn new() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        Self {
            color: io::stderr().is_terminal() && !no_color,
        }
    }

    /// A step that is starting: `→ message`.
    pub fn step(self, message: &str) {
        self.line("→", "36", message);
    }

    /// A step that finished well: `✓ message`.
    pub fn ok(self, message: &str) {
        self.line("✓", "32", message);
    }

    /// Something the user should notice: `! message`.
    pub fn warn(self, message: &str) {
        self.line("!", "33", message);
    }

    /// A failure: `✗ message`.
    pub fn error(self, message: &str) {
        self.line("✗", "31", message);
    }

    fn line(self, mark: &str, ansi: &str, message: &str) {
        let mut err = io::stderr().lock();
        // Output errors on stderr cannot be reported anywhere better; ignore them.
        let _ = if self.color {
            writeln!(err, "\x1b[{ansi};1m{mark}\x1b[0m {message}")
        } else {
            writeln!(err, "{mark} {message}")
        };
    }
}
