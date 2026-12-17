//! In-desktop terminal model, independent of hardware.
//!
//! The kernel owns keyboard IRQ delivery and the shell. This module owns the
//! scrollback, the line editor, shell-marker translation, and the local HTML
//! page that the shared renderer paints. It is host-testable without QEMU.

use crate::shell::{CLEAR, OPEN_PREFIX};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Maximum visible scrollback lines. Older lines are dropped first.
const MAX_LINES: usize = 64;
/// Maximum typed command length.
const MAX_INPUT: usize = 120;
/// Maximum recalled commands kept in the terminal.
const MAX_HISTORY: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct Terminal {
    lines: Vec<String>,
    input: String,
    history: Vec<String>,
    history_pos: usize,
}

impl Terminal {
    pub fn new() -> Self {
        Self::default()
    }

    /// Visible scrollback lines, oldest first.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Append a line, trimming the scrollback to its fixed bound.
    pub fn push_line(&mut self, line: &str) {
        self.lines.push(line.trim_end_matches('\r').to_string());
        if self.lines.len() > MAX_LINES {
            self.lines.remove(0);
        }
    }

    /// Insert one printable character; control characters are ignored.
    pub fn type_char(&mut self, c: char) {
        if !c.is_control() && self.input.chars().count() < MAX_INPUT {
            self.input.push(c);
        }
    }

    pub fn backspace(&mut self) {
        self.input.pop();
    }

    pub fn input(&self) -> &str {
        &self.input
    }

    /// Last non-empty scrollback line, used by status output and tests.
    pub fn tail(&self) -> Option<&str> {
        self.lines
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map(|line| line.as_str())
    }

    /// Replace the whole line, used by completion.
    pub fn set_input(&mut self, text: &str) {
        self.input.clear();
        for c in text.chars().take(MAX_INPUT) {
            if !c.is_control() {
                self.input.push(c);
            }
        }
        self.history_pos = self.history.len();
    }

    /// Ctrl+U: drop the current line without touching the scrollback.
    pub fn kill_line(&mut self) {
        self.input.clear();
        self.history_pos = self.history.len();
    }

    /// Recall the previous command. Repeats stop at the oldest entry.
    pub fn recall_up(&mut self) -> bool {
        if self.history.is_empty() {
            return false;
        }
        if self.history_pos > 0 {
            self.history_pos -= 1;
        }
        self.input = self.history[self.history_pos].clone();
        true
    }

    /// Recall the next command; past the newest entry the line becomes empty.
    pub fn recall_down(&mut self) -> bool {
        if self.history_pos + 1 >= self.history.len() {
            self.history_pos = self.history.len();
            self.input.clear();
            return false;
        }
        self.history_pos += 1;
        self.input = self.history[self.history_pos].clone();
        true
    }

    /// Echo the current line and return the trimmed command, if it is not empty.
    pub fn submit(&mut self, prompt: &str) -> Option<String> {
        let line = core::mem::take(&mut self.input);
        self.push_line(&format!("{}{}", prompt, line));
        let trimmed = line.trim().to_string();
        self.history_pos = self.history.len();
        if trimmed.is_empty() {
            None
        } else {
            if self.history.last().map(|last| last.as_str()) != Some(trimmed.as_str()) {
                self.history.push(trimmed.clone());
                if self.history.len() > MAX_HISTORY {
                    self.history.remove(0);
                }
            }
            self.history_pos = self.history.len();
            Some(trimmed)
        }
    }

    /// Apply shell output without leaking the shell's control markers.
    ///
    /// `CLEAR` empties the scrollback. `OPEN_PREFIX` becomes a readable line
    /// instead of an escape sequence that the renderer cannot display.
    pub fn finish(&mut self, output: &str) {
        if output == CLEAR {
            self.lines.clear();
            return;
        }
        if let Some(rest) = output.strip_prefix(OPEN_PREFIX) {
            let url = rest.trim();
            self.push_line(&format!(
                "open: {} (the Browser workspace shows built-in pages)",
                url
            ));
            return;
        }
        for line in output.replace('\r', "").replace(CLEAR, "").split('\n') {
            self.push_line(line);
        }
        while self
            .lines
            .last()
            .map(|line| line.trim().is_empty())
            .unwrap_or(false)
        {
            self.lines.pop();
        }
    }

    /// Render the terminal as the local document the kernel paints.
    pub fn page_html(&self, prompt: &str, cursor_visible: bool) -> String {
        let mut body = String::new();
        for line in &self.lines {
            body.push_str(&escape_html(line));
            body.push('\n');
        }
        // The page painter does not apply `pre` padding, so one blank line
        // keeps the first row off the cream title bar.
        body.insert(0, '\n');
        body.push_str(&escape_html(prompt));
        body.push_str(&escape_html(&self.input));
        body.push(if cursor_visible { '_' } else { ' ' });
        format!(
            "<html><head><title>Aurora Terminal</title><style>\
             body{{background:#0a100c;color:#dbe7d6;margin:0;padding:0;font-size:15px}}\
             pre{{background:#0a100c;color:#d5e7cf;padding:18px 20px;border:0;font-size:14px;margin:0}}\
             .dim{{color:#8ea08a;font-size:14px}}\
             </style></head><body><pre>{}</pre></body></html>",
            body
        )
    }
}

fn escape_html(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_a_line_and_echoes_it() {
        let mut t = Terminal::new();
        for c in "calz".chars() {
            t.type_char(c);
        }
        t.backspace();
        t.type_char('c');
        assert_eq!(t.submit("user$ "), Some("calc".to_string()));
        assert_eq!(t.lines, ["user$ calc"]);
        assert_eq!(t.submit("user$ "), None);
        assert_eq!(t.lines, ["user$ calc", "user$ "]);
    }

    #[test]
    fn scrollback_is_bounded() {
        let mut t = Terminal::new();
        for n in 0..MAX_LINES + 5 {
            t.push_line(&format!("line {n}"));
        }
        assert_eq!(t.lines.len(), MAX_LINES);
        assert_eq!(t.lines.first().unwrap(), "line 5");
        assert_eq!(t.lines.last().unwrap(), &format!("line {}", MAX_LINES + 4));
    }

    #[test]
    fn input_is_bounded_and_ignores_controls() {
        let mut t = Terminal::new();
        for _ in 0..MAX_INPUT + 20 {
            t.type_char('x');
        }
        t.type_char('\n');
        t.type_char('\u{1b}');
        assert_eq!(t.input.len(), MAX_INPUT);
        assert!(t.input.chars().all(|c| c == 'x'));
    }

    #[test]
    fn clear_marker_empties_scrollback() {
        let mut t = Terminal::new();
        t.push_line("old");
        t.finish(CLEAR);
        assert!(t.lines.is_empty());
        t.push_line("new");
        t.finish("one\r\ntwo\n\n");
        assert_eq!(t.lines, ["new", "one", "two"]);
    }

    #[test]
    fn open_marker_becomes_readable_text() {
        let mut t = Terminal::new();
        t.finish(&format!("{OPEN_PREFIX}about:home\n"));
        assert_eq!(t.lines.len(), 1);
        assert!(t.lines[0].starts_with("open: about:home"));
        assert!(!t.lines[0].contains('\u{1b}'));
    }

    #[test]
    fn page_escapes_document_markup() {
        let mut t = Terminal::new();
        t.push_line("<script>alert('x')</script> & \"quote\"");
        for c in "<b>".chars() {
            t.type_char(c);
        }
        let html = t.page_html("p$ ", true);
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("&amp;"));
        assert!(html.contains("&quot;quote&quot;"));
        assert!(html.contains("p$ &lt;b&gt;_"));
        assert!(!html.contains("<script>"));
    }

    #[test]
    fn history_recalls_old_commands_and_stops_at_the_edges() {
        let mut t = Terminal::new();
        for command in ["help", "calc 1", "ps"] {
            for c in command.chars() {
                t.type_char(c);
            }
            assert_eq!(t.submit("p$ "), Some(command.to_string()));
        }
        assert!(t.recall_up());
        assert_eq!(t.input(), "ps");
        assert!(t.recall_up());
        assert_eq!(t.input(), "calc 1");
        assert!(t.recall_up());
        assert_eq!(t.input(), "help");
        assert!(t.recall_up());
        assert_eq!(t.input(), "help");
        assert!(t.recall_down());
        assert_eq!(t.input(), "calc 1");
        assert!(t.recall_down());
        assert_eq!(t.input(), "ps");
        assert!(!t.recall_down());
        assert_eq!(t.input(), "");
        // A duplicate command is not stored twice in a row.
        t.history.clear();
        t.history_pos = 0;
        t.set_input("ps");
        t.submit("p$ ");
        t.set_input("ps");
        t.submit("p$ ");
        assert_eq!(t.history.len(), 1);
    }

    #[test]
    fn kill_line_and_set_input_are_bounded() {
        let mut t = Terminal::new();
        for c in "do not keep".chars() {
            t.type_char(c);
        }
        t.kill_line();
        assert_eq!(t.input(), "");
        let long: String = core::iter::repeat_n('x', MAX_INPUT + 10).collect();
        t.set_input(&long);
        assert_eq!(t.input().len(), MAX_INPUT);
    }

    #[test]
    fn cursor_can_blink_without_changing_text() {
        let t = Terminal::new();
        assert!(t.page_html("p$ ", true).contains("p$ _"));
        assert!(t.page_html("p$ ", false).contains("p$  "));
    }
}
