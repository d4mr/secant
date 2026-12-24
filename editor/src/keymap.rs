//! macOS key bindings: key presses to [`Command`]s.
//!
//! | Keys | Command |
//! |---|---|
//! | arrows, shift-arrows | move, select |
//! | alt-left/right | by word |
//! | cmd-left/right, home/end, ctrl-a/e | line start (first non-blank, then column 0) / end |
//! | cmd-up/down | document start / end |
//! | ctrl-b/f/p/n, ctrl-d/h, ctrl-k/y/t | emacs motions, delete, kill, yank, transpose |
//! | alt-up/down, shift-alt-up/down | move line, duplicate line |
//! | cmd-alt-up/down | add a caret above / below |
//! | cmd-d, cmd-shift-l, shift-alt-i | add next occurrence, all occurrences, split into lines |
//! | tab, shift-tab, cmd-], cmd-[ | indent, outdent |
//! | enter, cmd-enter, cmd-shift-enter | newline (auto-indent), line below, line above |
//! | backspace, alt-backspace, cmd-backspace, delete, alt-delete | delete back, word, to line start, forward, word forward |
//! | cmd-z, cmd-shift-z | undo, redo |
//! | cmd-a, cmd-l | select all, select line |
//! | cmd-c, cmd-x, cmd-v | copy, cut, paste |
//! | cmd-/ | toggle comment |
//! | cmd-alt-[, cmd-alt-], cmd-k cmd-j | fold, unfold, unfold all |
//! | cmd-shift-k | delete line |
//! | cmd-g, cmd-shift-g | next, previous match |
//! | ctrl-m | jump to matching bracket |
//! | escape | single caret, then clear the search |
//!
//! Printable characters without cmd or ctrl insert themselves.

use secant::{Key, KeyPress};

use crate::editor::{Command, Motion};

/// The command for a key press, if it is an editor key.
pub fn command_for(press: KeyPress) -> Option<Command> {
    let m = press.modifiers;
    let (shift, alt, cmd, ctrl) = (m.shift, m.alt, m.cmd, m.ctrl);
    let mv = |motion: Motion| Some(if shift { Command::Select(motion) } else { Command::Move(motion) });
    let key = match press.key {
        Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
        k => k,
    };
    match key {
        Key::Left if cmd => mv(Motion::LineStart),
        Key::Right if cmd => mv(Motion::LineEnd),
        Key::Up if cmd && alt => Some(Command::AddCursorAbove),
        Key::Down if cmd && alt => Some(Command::AddCursorBelow),
        Key::Up if cmd => mv(Motion::DocStart),
        Key::Down if cmd => mv(Motion::DocEnd),
        Key::Left if alt => mv(Motion::WordLeft),
        Key::Right if alt => mv(Motion::WordRight),
        Key::Up if alt && shift => Some(Command::DuplicateLineUp),
        Key::Down if alt && shift => Some(Command::DuplicateLineDown),
        Key::Up if alt => Some(Command::MoveLineUp),
        Key::Down if alt => Some(Command::MoveLineDown),
        Key::Left => mv(Motion::Left),
        Key::Right => mv(Motion::Right),
        Key::Up => mv(Motion::Up),
        Key::Down => mv(Motion::Down),
        Key::Home => mv(if cmd { Motion::DocStart } else { Motion::LineStart }),
        Key::End => mv(if cmd { Motion::DocEnd } else { Motion::LineEnd }),
        Key::PageUp => mv(Motion::PageUp),
        Key::PageDown => mv(Motion::PageDown),
        Key::Backspace if cmd => Some(Command::DeleteToLineStart),
        Key::Backspace if alt => Some(Command::DeleteWordLeft),
        Key::Backspace => Some(Command::Backspace),
        Key::Delete if alt => Some(Command::DeleteWordRight),
        Key::Delete => Some(Command::Delete),
        Key::Enter if cmd && shift => Some(Command::NewlineAbove),
        Key::Enter if cmd => Some(Command::NewlineBelow),
        Key::Enter => Some(Command::Newline),
        Key::Tab if shift => Some(Command::Outdent),
        Key::Tab if !cmd && !ctrl && !alt => Some(Command::Tab),
        Key::Escape => Some(Command::Escape),
        Key::Char(c) if ctrl && !cmd => match c {
            'a' => mv(Motion::LineStart),
            'e' => mv(Motion::LineEnd),
            'b' => mv(Motion::Left),
            'f' => mv(Motion::Right),
            'p' => mv(Motion::Up),
            'n' => mv(Motion::Down),
            'd' => Some(Command::Delete),
            'h' => Some(Command::Backspace),
            'k' => Some(Command::KillToLineEnd),
            'y' => Some(Command::Yank),
            't' => Some(Command::Transpose),
            'm' => Some(Command::JumpToBracket),
            _ => None,
        },
        Key::Char(c) if cmd => match (c, shift, alt) {
            ('z', false, _) => Some(Command::Undo),
            ('z', true, _) => Some(Command::Redo),
            ('a', _, _) => Some(Command::SelectAll),
            ('l', false, _) => Some(Command::SelectLine),
            ('l', true, _) => Some(Command::SelectAllOccurrences),
            ('c', _, _) => Some(Command::Copy),
            ('x', _, _) => Some(Command::Cut),
            ('v', _, _) => Some(Command::Paste),
            ('d', _, _) => Some(Command::AddNextOccurrence),
            ('/', _, _) => Some(Command::ToggleComment),
            ('[', _, true) => Some(Command::Fold),
            (']', _, true) => Some(Command::Unfold),
            (']', _, false) => Some(Command::Indent),
            ('[', _, false) => Some(Command::Outdent),
            ('k', true, _) => Some(Command::DeleteLine),
            ('j', _, _) => Some(Command::UnfoldAll),
            ('g', false, _) => Some(Command::FindNext),
            ('g', true, _) => Some(Command::FindPrevious),
            _ => None,
        },
        Key::Char('i') if alt && shift => Some(Command::SplitSelectionIntoLines),
        Key::Char(_) => match press.key {
            // Printable text: the char as the host sent it (case kept).
            Key::Char(c) if !c.is_control() => Some(Command::Insert(c.to_string())),
            _ => None,
        },
        _ => None,
    }
}

/// Run the command bound to a key on an editor. Returns whether the key
/// was an editor key (unbound keys belong to the host).
pub fn handle_key(editor: &mut crate::Editor, press: KeyPress) -> bool {
    match command_for(press) {
        Some(command) => {
            editor.run(command);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secant::Modifiers;

    fn press(key: Key, modifiers: Modifiers) -> KeyPress {
        KeyPress::new(key, modifiers)
    }

    #[test]
    fn bindings() {
        assert_eq!(command_for(press(Key::Left, Modifiers::ALT | Modifiers::SHIFT)), Some(Command::Select(Motion::WordLeft)));
        assert_eq!(command_for(press(Key::Char('Z'), Modifiers::CMD | Modifiers::SHIFT)), Some(Command::Redo));
        assert_eq!(command_for(press(Key::Char('k'), Modifiers::CTRL)), Some(Command::KillToLineEnd));
        assert_eq!(command_for(press(Key::Char('A'), Modifiers::SHIFT)), Some(Command::Insert("A".into())));
        assert_eq!(command_for(press(Key::Down, Modifiers::CMD | Modifiers::ALT)), Some(Command::AddCursorBelow));
        assert_eq!(command_for(press(Key::Char('q'), Modifiers::CMD)), None, "unbound keys go back to the host");
    }
}
