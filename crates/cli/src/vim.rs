use std::io::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VimMode {
    Normal,
    Insert,
    Visual,
}

impl VimMode {
    pub fn label(&self) -> &'static str {
        match self {
            VimMode::Normal => "NORMAL",
            VimMode::Insert => "INSERT",
            VimMode::Visual => "VISUAL",
        }
    }
}

#[derive(Debug)]
pub struct VimState {
    pub mode: VimMode,
    pub visual_start: Option<usize>,
    pending_count: Option<usize>,
}

impl VimState {
    pub fn new() -> Self {
        Self {
            mode: VimMode::Insert,
            visual_start: None,
            pending_count: None,
        }
    }

    fn repeat_count(&mut self) -> usize {
        self.pending_count.take().unwrap_or(1)
    }

    /// Process a keystroke in normal mode. Returns a VimAction to apply.
    pub fn handle_normal(&mut self, ch: char) -> VimAction {
        if ch.is_ascii_digit() && !(ch == '0' && self.pending_count.is_none()) {
            let digit = ch as usize - '0' as usize;
            self.pending_count = Some(self.pending_count.unwrap_or(0) * 10 + digit);
            return VimAction::None;
        }

        match ch {
            'i' => {
                self.mode = VimMode::Insert;
                self.pending_count = None;
                VimAction::SwitchToInsert
            }
            'a' => {
                self.mode = VimMode::Insert;
                self.pending_count = None;
                VimAction::MoveRight(1).then_insert()
            }
            'A' => {
                self.mode = VimMode::Insert;
                self.pending_count = None;
                VimAction::MoveEnd.then_insert()
            }
            'I' => {
                self.mode = VimMode::Insert;
                self.pending_count = None;
                VimAction::MoveHome.then_insert()
            }
            'h' => {
                let n = self.repeat_count();
                VimAction::MoveLeft(n)
            }
            'l' => {
                let n = self.repeat_count();
                VimAction::MoveRight(n)
            }
            'w' => {
                let n = self.repeat_count();
                VimAction::MoveWordForward(n)
            }
            'b' => {
                let n = self.repeat_count();
                VimAction::MoveWordBackward(n)
            }
            '0' => {
                self.pending_count = None;
                VimAction::MoveHome
            }
            '$' => {
                self.pending_count = None;
                VimAction::MoveEnd
            }
            'x' => {
                let n = self.repeat_count();
                VimAction::DeleteChar(n)
            }
            'd' => {
                self.pending_count = None;
                VimAction::DeleteLine
            }
            'C' => {
                self.mode = VimMode::Insert;
                self.pending_count = None;
                VimAction::DeleteToEnd
            }
            'v' => {
                self.mode = VimMode::Visual;
                self.pending_count = None;
                VimAction::EnterVisual
            }
            _ => {
                self.pending_count = None;
                VimAction::None
            }
        }
    }

    pub fn handle_visual(&mut self, ch: char) -> VimAction {
        match ch {
            '\x1b' => {
                self.mode = VimMode::Normal;
                self.visual_start = None;
                VimAction::ExitVisual
            }
            'h' => VimAction::MoveLeft(1),
            'l' => VimAction::MoveRight(1),
            '0' => VimAction::MoveHome,
            '$' => VimAction::MoveEnd,
            'y' => {
                self.mode = VimMode::Normal;
                VimAction::YankSelection
            }
            'd' | 'x' => {
                self.mode = VimMode::Normal;
                VimAction::DeleteSelection
            }
            _ => VimAction::None,
        }
    }

    pub fn exit_to_normal(&mut self) {
        self.mode = VimMode::Normal;
        self.visual_start = None;
        self.pending_count = None;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VimAction {
    None,
    SwitchToInsert,
    MoveLeft(usize),
    MoveRight(usize),
    MoveHome,
    MoveEnd,
    MoveWordForward(usize),
    MoveWordBackward(usize),
    DeleteChar(usize),
    DeleteLine,
    DeleteToEnd,
    EnterVisual,
    ExitVisual,
    YankSelection,
    DeleteSelection,
    Compound(Box<VimAction>, Box<VimAction>),
}

impl VimAction {
    fn then_insert(self) -> VimAction {
        VimAction::Compound(Box::new(self), Box::new(VimAction::SwitchToInsert))
    }
}

pub fn apply_action(
    action: &VimAction,
    buf: &mut String,
    cursor_pos: &mut usize,
    yanked: &mut String,
) {
    match action {
        VimAction::None | VimAction::SwitchToInsert => {}
        VimAction::MoveLeft(n) => {
            *cursor_pos = cursor_pos.saturating_sub(*n);
        }
        VimAction::MoveRight(n) => {
            *cursor_pos = (*cursor_pos + n).min(buf.len().saturating_sub(1).max(0));
        }
        VimAction::MoveHome => {
            *cursor_pos = 0;
        }
        VimAction::MoveEnd => {
            *cursor_pos = buf.len().saturating_sub(1).max(0);
        }
        VimAction::MoveWordForward(n) => {
            for _ in 0..*n {
                let bytes = buf.as_bytes();
                let mut pos = *cursor_pos;
                while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
                    pos += 1;
                }
                while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                    pos += 1;
                }
                *cursor_pos = pos.min(buf.len().saturating_sub(1).max(0));
            }
        }
        VimAction::MoveWordBackward(n) => {
            for _ in 0..*n {
                let bytes = buf.as_bytes();
                let mut pos = cursor_pos.saturating_sub(1);
                while pos > 0 && bytes[pos].is_ascii_whitespace() {
                    pos -= 1;
                }
                while pos > 0 && !bytes[pos - 1].is_ascii_whitespace() {
                    pos -= 1;
                }
                *cursor_pos = pos;
            }
        }
        VimAction::DeleteChar(n) => {
            for _ in 0..*n {
                if *cursor_pos < buf.len() {
                    buf.remove(*cursor_pos);
                }
            }
            if *cursor_pos >= buf.len() && !buf.is_empty() {
                *cursor_pos = buf.len() - 1;
            }
        }
        VimAction::DeleteLine => {
            buf.clear();
            *cursor_pos = 0;
        }
        VimAction::DeleteToEnd => {
            buf.truncate(*cursor_pos);
            if *cursor_pos > 0 {
                *cursor_pos = buf.len();
            }
        }
        VimAction::EnterVisual | VimAction::ExitVisual => {}
        VimAction::YankSelection | VimAction::DeleteSelection => {
            // handled externally with visual_start
            let _ = yanked;
        }
        VimAction::Compound(first, second) => {
            apply_action(first, buf, cursor_pos, yanked);
            apply_action(second, buf, cursor_pos, yanked);
        }
    }
}

pub fn print_mode_indicator(mode: VimMode, stdout: &mut impl Write) -> io::Result<()> {
    let label = mode.label();
    let color = match mode {
        VimMode::Normal => "\x1b[34m",
        VimMode::Insert => "\x1b[32m",
        VimMode::Visual => "\x1b[35m",
    };
    write!(stdout, " {color}[{label}]\x1b[0m")?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_mode_by_default() {
        let state = VimState::new();
        assert_eq!(state.mode, VimMode::Insert);
    }

    #[test]
    fn normal_mode_motions() {
        let mut state = VimState::new();
        state.exit_to_normal();
        assert_eq!(state.mode, VimMode::Normal);

        assert_eq!(state.handle_normal('h'), VimAction::MoveLeft(1));
        assert_eq!(state.handle_normal('l'), VimAction::MoveRight(1));
        assert_eq!(state.handle_normal('0'), VimAction::MoveHome);
        assert_eq!(state.handle_normal('$'), VimAction::MoveEnd);
        assert_eq!(state.handle_normal('w'), VimAction::MoveWordForward(1));
        assert_eq!(state.handle_normal('b'), VimAction::MoveWordBackward(1));
    }

    #[test]
    fn repeat_count() {
        let mut state = VimState::new();
        state.exit_to_normal();

        assert_eq!(state.handle_normal('3'), VimAction::None);
        assert_eq!(state.handle_normal('l'), VimAction::MoveRight(3));
    }

    #[test]
    fn insert_transitions() {
        let mut state = VimState::new();
        state.exit_to_normal();

        let action = state.handle_normal('i');
        assert_eq!(action, VimAction::SwitchToInsert);
        assert_eq!(state.mode, VimMode::Insert);
    }

    #[test]
    fn visual_mode() {
        let mut state = VimState::new();
        state.exit_to_normal();

        let action = state.handle_normal('v');
        assert_eq!(action, VimAction::EnterVisual);
        assert_eq!(state.mode, VimMode::Visual);

        let exit = state.handle_visual('\x1b');
        assert_eq!(exit, VimAction::ExitVisual);
        assert_eq!(state.mode, VimMode::Normal);
    }

    #[test]
    fn apply_move_left() {
        let mut buf = "hello".to_string();
        let mut cursor = 3usize;
        let mut yank = String::new();

        apply_action(&VimAction::MoveLeft(2), &mut buf, &mut cursor, &mut yank);
        assert_eq!(cursor, 1);
    }

    #[test]
    fn apply_delete_char() {
        let mut buf = "hello".to_string();
        let mut cursor = 1usize;
        let mut yank = String::new();

        apply_action(&VimAction::DeleteChar(1), &mut buf, &mut cursor, &mut yank);
        assert_eq!(buf, "hllo");
    }

    #[test]
    fn apply_delete_line() {
        let mut buf = "hello world".to_string();
        let mut cursor = 5usize;
        let mut yank = String::new();

        apply_action(&VimAction::DeleteLine, &mut buf, &mut cursor, &mut yank);
        assert!(buf.is_empty());
        assert_eq!(cursor, 0);
    }

    #[test]
    fn apply_word_forward() {
        let mut buf = "hello world test".to_string();
        let mut cursor = 0usize;
        let mut yank = String::new();

        apply_action(&VimAction::MoveWordForward(1), &mut buf, &mut cursor, &mut yank);
        assert_eq!(cursor, 6);
    }

    #[test]
    fn mode_labels() {
        assert_eq!(VimMode::Normal.label(), "NORMAL");
        assert_eq!(VimMode::Insert.label(), "INSERT");
        assert_eq!(VimMode::Visual.label(), "VISUAL");
    }
}
