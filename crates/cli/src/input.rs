use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::terminal;
use std::io::{self, Write};

pub struct LineEditor {
    prompt: String,
    history: Vec<String>,
}

impl LineEditor {
    pub fn new(prompt: impl Into<String>) -> Self {
        Self {
            prompt: prompt.into(),
            history: Vec::new(),
        }
    }

    #[allow(dead_code)]
    pub fn read_line(&self) -> Result<Option<String>, Box<dyn std::error::Error>> {
        if !terminal::is_raw_mode_enabled().unwrap_or(false) && atty::is(atty::Stream::Stdin) {
            return self.read_line_raw();
        }
        self.read_line_cooked()
    }

    pub fn read_line_with_history(&mut self) -> Result<Option<String>, Box<dyn std::error::Error>> {
        let result = if !terminal::is_raw_mode_enabled().unwrap_or(false) && atty::is(atty::Stream::Stdin) {
            self.read_line_raw_with_history()?
        } else {
            self.read_line_cooked()?
        };

        if let Some(ref line) = result {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('/') {
                self.history.push(trimmed.to_string());
            }
        }

        Ok(result)
    }

    fn read_line_cooked(&self) -> Result<Option<String>, Box<dyn std::error::Error>> {
        print!("{}", self.prompt);
        io::stdout().flush()?;
        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(line)),
            Err(e) => Err(e.into()),
        }
    }

    #[allow(dead_code)]
    fn read_line_raw(&self) -> Result<Option<String>, Box<dyn std::error::Error>> {
        let mut buf = String::new();
        let mut cursor_pos = 0usize;
        print!("{}", self.prompt);
        io::stdout().flush()?;

        terminal::enable_raw_mode()?;
        let result = self.raw_event_loop(&mut buf, &mut cursor_pos, None);
        terminal::disable_raw_mode()?;

        match result {
            Ok(true) => {
                println!();
                Ok(Some(buf))
            }
            Ok(false) => {
                println!();
                if buf.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(buf))
                }
            }
            Err(e) => Err(e),
        }
    }

    fn read_line_raw_with_history(&self) -> Result<Option<String>, Box<dyn std::error::Error>> {
        let mut buf = String::new();
        let mut cursor_pos = 0usize;
        print!("{}", self.prompt);
        io::stdout().flush()?;

        terminal::enable_raw_mode()?;
        let result = self.raw_event_loop(&mut buf, &mut cursor_pos, Some(&self.history));
        terminal::disable_raw_mode()?;

        match result {
            Ok(true) => {
                println!();
                Ok(Some(buf))
            }
            Ok(false) => {
                println!();
                if buf.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(buf))
                }
            }
            Err(e) => Err(e),
        }
    }

    fn raw_event_loop(
        &self,
        buf: &mut String,
        cursor_pos: &mut usize,
        history: Option<&Vec<String>>,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let mut stdout = io::stdout();
        let mut history_idx: Option<usize> = None;
        let mut saved_input = String::new();

        loop {
            if let Event::Key(key) = event::read()? {
                match key {
                    // Shift+Enter or Ctrl+J: insert newline
                    KeyEvent {
                        code: KeyCode::Enter,
                        modifiers: KeyModifiers::SHIFT,
                        ..
                    }
                    | KeyEvent {
                        code: KeyCode::Char('j'),
                        modifiers: KeyModifiers::CONTROL,
                        ..
                    } => {
                        buf.push('\n');
                        *cursor_pos = buf.len();
                        write!(stdout, "\r\n  ")?;
                        stdout.flush()?;
                    }

                    // Enter: submit
                    KeyEvent {
                        code: KeyCode::Enter,
                        ..
                    } => return Ok(true),

                    // Ctrl+D: EOF
                    KeyEvent {
                        code: KeyCode::Char('d'),
                        modifiers: KeyModifiers::CONTROL,
                        ..
                    } => return Ok(false),

                    // Ctrl+C: cancel
                    KeyEvent {
                        code: KeyCode::Char('c'),
                        modifiers: KeyModifiers::CONTROL,
                        ..
                    } => {
                        buf.clear();
                        *cursor_pos = 0;
                        return Ok(true);
                    }

                    // Escape: clear current line
                    KeyEvent {
                        code: KeyCode::Esc, ..
                    } => {
                        self.clear_display(&mut stdout, buf)?;
                        buf.clear();
                        *cursor_pos = 0;
                    }

                    // Ctrl+U: clear to beginning
                    KeyEvent {
                        code: KeyCode::Char('u'),
                        modifiers: KeyModifiers::CONTROL,
                        ..
                    } => {
                        self.clear_display(&mut stdout, buf)?;
                        buf.clear();
                        *cursor_pos = 0;
                    }

                    // Left arrow: move cursor left
                    KeyEvent {
                        code: KeyCode::Left,
                        ..
                    } => {
                        if *cursor_pos > 0 {
                            *cursor_pos -= 1;
                            write!(stdout, "\x1b[D")?;
                            stdout.flush()?;
                        }
                    }

                    // Right arrow: move cursor right
                    KeyEvent {
                        code: KeyCode::Right,
                        ..
                    } => {
                        if *cursor_pos < buf.len() {
                            *cursor_pos += 1;
                            write!(stdout, "\x1b[C")?;
                            stdout.flush()?;
                        }
                    }

                    // Home / Ctrl+A: beginning of line
                    KeyEvent {
                        code: KeyCode::Home,
                        ..
                    }
                    | KeyEvent {
                        code: KeyCode::Char('a'),
                        modifiers: KeyModifiers::CONTROL,
                        ..
                    } => {
                        if *cursor_pos > 0 {
                            write!(stdout, "\x1b[{}D", *cursor_pos)?;
                            stdout.flush()?;
                            *cursor_pos = 0;
                        }
                    }

                    // End / Ctrl+E: end of line
                    KeyEvent {
                        code: KeyCode::End, ..
                    }
                    | KeyEvent {
                        code: KeyCode::Char('e'),
                        modifiers: KeyModifiers::CONTROL,
                        ..
                    } => {
                        let remaining = buf.len() - *cursor_pos;
                        if remaining > 0 {
                            write!(stdout, "\x1b[{}C", remaining)?;
                            stdout.flush()?;
                            *cursor_pos = buf.len();
                        }
                    }

                    // Up arrow: history prev
                    KeyEvent {
                        code: KeyCode::Up, ..
                    } => {
                        if let Some(hist) = history {
                            if !hist.is_empty() {
                                let new_idx = match history_idx {
                                    None => {
                                        saved_input = buf.clone();
                                        hist.len() - 1
                                    }
                                    Some(i) if i > 0 => i - 1,
                                    Some(i) => i,
                                };
                                history_idx = Some(new_idx);
                                self.replace_line(&mut stdout, buf, cursor_pos, &hist[new_idx])?;
                            }
                        }
                    }

                    // Down arrow: history next
                    KeyEvent {
                        code: KeyCode::Down,
                        ..
                    } => {
                        if let Some(hist) = history {
                            if let Some(i) = history_idx {
                                if i + 1 < hist.len() {
                                    history_idx = Some(i + 1);
                                    self.replace_line(&mut stdout, buf, cursor_pos, &hist[i + 1])?;
                                } else {
                                    history_idx = None;
                                    let saved = saved_input.clone();
                                    self.replace_line(&mut stdout, buf, cursor_pos, &saved)?;
                                }
                            }
                        }
                    }

                    // Backspace
                    KeyEvent {
                        code: KeyCode::Backspace,
                        ..
                    } => {
                        if *cursor_pos > 0 {
                            buf.remove(*cursor_pos - 1);
                            *cursor_pos -= 1;
                            self.redraw_from_cursor(&mut stdout, buf, *cursor_pos)?;
                        }
                    }

                    // Delete
                    KeyEvent {
                        code: KeyCode::Delete,
                        ..
                    } => {
                        if *cursor_pos < buf.len() {
                            buf.remove(*cursor_pos);
                            self.redraw_from_cursor(&mut stdout, buf, *cursor_pos)?;
                        }
                    }

                    // Regular character
                    KeyEvent {
                        code: KeyCode::Char(c),
                        modifiers,
                        ..
                    } if !modifiers.contains(KeyModifiers::CONTROL) => {
                        buf.insert(*cursor_pos, c);
                        *cursor_pos += 1;
                        if *cursor_pos == buf.len() {
                            write!(stdout, "{c}")?;
                            stdout.flush()?;
                        } else {
                            self.redraw_from_cursor(&mut stdout, buf, *cursor_pos)?;
                        }
                    }

                    _ => {}
                }
            }
        }
    }

    fn clear_display(&self, stdout: &mut impl Write, buf: &str) -> io::Result<()> {
        let len = buf.len();
        if len > 0 {
            write!(stdout, "\r{}{}\r{}", self.prompt, " ".repeat(len), self.prompt)?;
            stdout.flush()?;
        }
        Ok(())
    }

    fn replace_line(
        &self,
        stdout: &mut impl Write,
        buf: &mut String,
        cursor_pos: &mut usize,
        new_content: &str,
    ) -> io::Result<()> {
        let old_len = buf.len();
        buf.clear();
        buf.push_str(new_content);
        *cursor_pos = buf.len();
        let clear_len = old_len.max(buf.len());
        write!(
            stdout,
            "\r{}{}\r{}{}",
            self.prompt,
            " ".repeat(clear_len),
            self.prompt,
            buf
        )?;
        stdout.flush()
    }

    fn redraw_from_cursor(
        &self,
        stdout: &mut impl Write,
        buf: &str,
        cursor_pos: usize,
    ) -> io::Result<()> {
        write!(stdout, "\r{}{}\x1b[K", self.prompt, buf)?;
        let back = buf.len() - cursor_pos;
        if back > 0 {
            write!(stdout, "\x1b[{}D", back)?;
        }
        stdout.flush()
    }
}
