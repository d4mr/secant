//! Scripted byte streams against expected grids, and the encoders against
//! the sequences terminals send. Everything here is libghostty's behavior
//! seen through the binding: a wrong binding (a misread struct, a swapped
//! enum, a dirty row skipped) shows up as a wrong grid.

use secant_term::*;

fn term(cols: u16, rows: u16) -> (Terminal, RenderState, Grid) {
    (Terminal::new(cols, rows).unwrap(), RenderState::new().unwrap(), Grid::default())
}

fn feed(t: &mut Terminal, r: &mut RenderState, g: &mut Grid, bytes: &str) {
    t.write(bytes.as_bytes());
    r.update(t, g).unwrap();
}

#[test]
fn text_lands_in_the_grid_and_only_changed_rows_are_reread() {
    let (mut t, mut r, mut g) = term(20, 4);
    feed(&mut t, &mut r, &mut g, "hello\r\nworld");
    assert_eq!(g.text(), "hello\nworld");
    assert_eq!(g.rows.len(), 4);
    assert_eq!(g.cols, 20);
    assert_eq!(g.cursor.at, Some((5, 1)));
    // A write to one row re-reads that row (and the cursor's), not all.
    feed(&mut t, &mut r, &mut g, "!");
    assert_eq!(g.text(), "hello\nworld!");
    assert_eq!(g.changed, vec![1], "only the written row");
    // Nothing written: nothing re-read.
    assert!(!r.update(&t, &mut g).unwrap());
    assert!(g.changed.is_empty());
}

#[test]
fn sgr_colors_and_attributes() {
    let (mut t, mut r, mut g) = term(30, 2);
    let palette = t.palette();
    feed(&mut t, &mut r, &mut g, "\x1b[31mred\x1b[0m \x1b[1;3;4mbiu\x1b[0m \x1b[38;2;255;128;0;48;5;21mrgb\x1b[0m \x1b[7minv\x1b[9ms\x1b[0m");
    let row = &g.rows[0];
    assert_eq!(row.cells[0].fg, Some(palette[1]), "SGR 31 is palette 1");
    assert_eq!(row.cells[0].bg, None);
    assert_eq!(row.cells[3].fg, None, "reset to the default");
    let b = &row.cells[4];
    assert!(b.has(flags::BOLD) && b.has(flags::ITALIC));
    assert_eq!(b.underline, Underline::Single);
    let o = &row.cells[8];
    assert_eq!(o.fg, Some(Rgb::new(255, 128, 0)));
    assert_eq!(o.bg, Some(palette[21]));
    assert!(row.cells[12].has(flags::INVERSE));
    assert!(row.cells[15].has(flags::STRIKETHROUGH) && row.cells[15].has(flags::INVERSE));
    // Curly underline (SGR 4:3).
    feed(&mut t, &mut r, &mut g, "\r\n\x1b[4:3mc\x1b[0m");
    assert_eq!(g.rows[1].cells[0].underline, Underline::Curly);
}

#[test]
fn default_colors_come_from_the_host() {
    let (mut t, mut r, mut g) = term(10, 2);
    t.set_default_colors(Rgb::new(10, 20, 30), Rgb::new(240, 241, 242)).unwrap();
    feed(&mut t, &mut r, &mut g, "x");
    assert_eq!(g.foreground, Rgb::new(10, 20, 30));
    assert_eq!(g.background, Rgb::new(240, 241, 242));
    // A program asks for the background (OSC 11): the reply goes out.
    t.write(b"\x1b]11;?\x1b\\");
    let reply = String::from_utf8(t.take_output()).unwrap();
    assert!(reply.contains("rgb:f0f0/f1f1/f2f2"), "{reply:?}");
}

#[test]
fn wide_characters_take_two_cells() {
    let (mut t, mut r, mut g) = term(10, 3);
    feed(&mut t, &mut r, &mut g, "a日本b");
    let cells = &g.rows[0].cells;
    assert_eq!(cells[0].glyph, Glyph::Char('a'));
    assert_eq!((cells[1].glyph.clone(), cells[1].wide), (Glyph::Char('日'), Wide::Wide));
    assert_eq!(cells[2].wide, Wide::SpacerTail);
    assert_eq!((cells[3].glyph.clone(), cells[3].wide), (Glyph::Char('本'), Wide::Wide));
    assert_eq!(cells[5].glyph, Glyph::Char('b'));
    assert_eq!(g.cursor.at, Some((6, 0)));
    assert_eq!(g.text(), "a日本b");
    // A wide character that does not fit wraps whole.
    feed(&mut t, &mut r, &mut g, "\r\n123456789日");
    assert_eq!(g.rows[1].cells[9].wide, Wide::SpacerHead);
}

#[test]
fn grapheme_clusters_stay_in_one_cell() {
    let (mut t, mut r, mut g) = term(10, 2);
    // Grapheme clustering (mode 2027) on: ZWJ sequences form one cluster.
    feed(&mut t, &mut r, &mut g, "\x1b[?2027he\u{301}x\u{1f469}\u{200d}\u{1f4bb}y");
    let cells = &g.rows[0].cells;
    assert_eq!(cells[0].glyph, Glyph::Cluster("e\u{301}".into()));
    assert_eq!(cells[1].glyph, Glyph::Char('x'));
    assert_eq!(cells[2].glyph, Glyph::Cluster("\u{1f469}\u{200d}\u{1f4bb}".into()));
    assert_eq!(cells[2].wide, Wide::Wide);
    assert_eq!(cells[4].glyph, Glyph::Char('y'));
}

#[test]
fn alternate_screen_comes_and_goes() {
    let (mut t, mut r, mut g) = term(10, 3);
    feed(&mut t, &mut r, &mut g, "shell$ ls");
    assert_eq!(t.screen(), Screen::Primary);
    feed(&mut t, &mut r, &mut g, "\x1b[?1049h\x1b[Hfull");
    assert_eq!(t.screen(), Screen::Alternate);
    assert_eq!(g.text(), "full");
    feed(&mut t, &mut r, &mut g, "\x1b[?1049l");
    assert_eq!(t.screen(), Screen::Primary);
    assert_eq!(g.text(), "shell$ ls");
}

#[test]
fn resize_reflows_soft_wrapped_lines() {
    let (mut t, mut r, mut g) = term(10, 4);
    feed(&mut t, &mut r, &mut g, "abcdefghijKLMNO\r\nnext");
    assert_eq!(g.text(), "abcdefghij\nKLMNO\nnext");
    t.resize(20, 4, 8, 16).unwrap();
    r.update(&t, &mut g).unwrap();
    assert_eq!(g.cols, 20);
    assert_eq!(g.text(), "abcdefghijKLMNO\nnext", "the wrapped line joins again");
    t.resize(5, 4, 8, 16).unwrap();
    r.update(&t, &mut g).unwrap();
    assert_eq!(g.rows.iter().map(|r| r.cells.len()).max(), Some(5));
    assert!(t.text(None).contains("abcdefghijKLMNO"), "unwrapped text survives: {:?}", t.text(None));
}

#[test]
fn scrollback_and_the_viewport() {
    let (mut t, mut r, mut g) = term(10, 3);
    for i in 0..50 {
        t.write(format!("line {i}\r\n").as_bytes());
    }
    r.update(&t, &mut g).unwrap();
    assert!(t.scrollback_rows() >= 47, "{}", t.scrollback_rows());
    assert!(t.at_bottom());
    assert_eq!(g.rows[1].text(), "line 49");
    t.scroll(Scroll::Top);
    r.update(&t, &mut g).unwrap();
    assert!(!t.at_bottom());
    assert_eq!(g.rows[0].text(), "line 0");
    assert_eq!(g.cursor.at, None, "the cursor is below the viewport");
    let bar = t.scrollbar();
    assert_eq!((bar.offset, bar.len), (0, 3));
    t.scroll(Scroll::Delta(2));
    r.update(&t, &mut g).unwrap();
    assert_eq!(g.rows[0].text(), "line 2");
    t.scroll(Scroll::Bottom);
    r.update(&t, &mut g).unwrap();
    assert!(t.at_bottom());
}

#[test]
fn queries_are_answered_through_the_output() {
    let (mut t, _, _) = term(20, 5);
    t.write(b"abc\x1b[6n");
    assert_eq!(t.take_output(), b"\x1b[1;4R", "cursor position report");
    t.write(b"\x1b[c");
    assert!(t.take_output().starts_with(b"\x1b[?"), "device attributes");
    assert!(t.take_output().is_empty(), "drained");
}

#[test]
fn title_bell_and_modes() {
    let (mut t, _, _) = term(20, 5);
    t.write(b"\x1b]2;build: ok\x07");
    assert!(t.take_title_changed());
    assert!(!t.take_title_changed());
    assert_eq!(t.title(), "build: ok");
    t.write(b"\x07\x07");
    assert_eq!(t.take_bells(), 2);
    assert!(!t.mode(Mode::BRACKETED_PASTE));
    t.write(b"\x1b[?2004h");
    assert!(t.mode(Mode::BRACKETED_PASTE));
    assert!(!t.mouse_tracking());
    t.write(b"\x1b[?1000h\x1b[?1006h");
    assert!(t.mouse_tracking());
}

#[test]
fn hyperlinks_are_found_per_cell() {
    let (mut t, mut r, mut g) = term(30, 2);
    feed(&mut t, &mut r, &mut g, "see \x1b]8;;https://ghostty.org/docs\x1b\\docs\x1b]8;;\x1b\\ here");
    assert!(g.rows[0].cells[4].hyperlink && g.rows[0].cells[7].hyperlink);
    assert!(!g.rows[0].cells[3].hyperlink && !g.rows[0].cells[8].hyperlink);
    assert_eq!(t.hyperlink_at(5, 0).as_deref(), Some("https://ghostty.org/docs"));
    assert_eq!(t.hyperlink_at(1, 0), None);
    assert_eq!(t.hyperlink_at(200, 0), None, "out of bounds is no link");
}

#[test]
fn selection_is_drawn_and_copied() {
    let (mut t, mut r, mut g) = term(20, 3);
    feed(&mut t, &mut r, &mut g, "hello brave\r\nnew world");
    let word = t.select_word(7, 0).unwrap();
    assert_eq!(t.text(Some(&word)), "brave");
    let range = t.select_range((6, 0), (2, 1)).unwrap();
    t.set_selection(Some(range));
    r.update(&t, &mut g).unwrap();
    assert_eq!(g.rows[0].selection, Some((6, 19)));
    assert_eq!(g.rows[1].selection, Some((0, 2)));
    assert_eq!(t.text(t.selection().as_ref()), "brave\nnew");
    let line = t.select_line(0, 1).unwrap();
    assert_eq!(t.text(Some(&line)), "new world");
    t.set_selection(None);
    r.update(&t, &mut g).unwrap();
    assert_eq!(g.rows[0].selection, None);
    assert_eq!(t.text(t.select_all().as_ref()), "hello brave\nnew world");
}

#[test]
fn paste_follows_bracketed_mode_and_refuses_unsafe_text() {
    let (mut t, _, _) = term(20, 3);
    assert_eq!(t.paste("ls -la", false).unwrap(), Paste::Pasted);
    assert_eq!(t.take_output(), b"ls -la");
    assert_eq!(t.paste("rm -rf x\n", false).unwrap(), Paste::Unsafe, "a newline runs the command");
    assert!(t.take_output().is_empty());
    assert_eq!(t.paste("rm -rf x\n", true).unwrap(), Paste::Pasted);
    assert_eq!(t.take_output(), b"rm -rf x\r");
    t.write(b"\x1b[?2004h");
    assert_eq!(t.paste("a\nb", false).unwrap(), Paste::Pasted, "bracketed: safe");
    assert_eq!(t.take_output(), b"\x1b[200~a\nb\x1b[201~");
    assert_eq!(t.paste("", false).unwrap(), Paste::Nothing);
}

fn key(enc: &mut KeyEncoder, k: Key, mods: Mods) -> Vec<u8> {
    enc.encode(k, mods, Action::Press, None).unwrap()
}

#[test]
fn keys_encode_as_terminals_send_them() {
    let (mut t, _, _) = term(20, 3);
    let mut enc = KeyEncoder::new().unwrap();
    enc.sync(&t);
    assert_eq!(key(&mut enc, Key::Char('a'), Mods::NONE), b"a");
    assert_eq!(key(&mut enc, Key::Char('A'), Mods::NONE), b"A", "shifted character");
    assert_eq!(key(&mut enc, Key::Char('c'), Mods::CTRL), b"\x03");
    // On macOS ⌥ types characters unless the host says it is Alt.
    assert_eq!(key(&mut enc, Key::Char('x'), Mods::ALT), b"x");
    enc.set_option_as_alt(true);
    assert_eq!(key(&mut enc, Key::Char('x'), Mods::ALT), b"\x1bx");
    assert_eq!(key(&mut enc, Key::Enter, Mods::NONE), b"\r");
    assert_eq!(key(&mut enc, Key::Backspace, Mods::NONE), b"\x7f");
    assert_eq!(key(&mut enc, Key::Tab, Mods::SHIFT), b"\x1b[Z");
    assert_eq!(key(&mut enc, Key::Up, Mods::NONE), b"\x1b[A");
    assert_eq!(key(&mut enc, Key::Right, Mods::CTRL), b"\x1b[1;5C");
    assert_eq!(key(&mut enc, Key::F(1), Mods::NONE), b"\x1bOP");
    assert_eq!(key(&mut enc, Key::F(5), Mods::NONE), b"\x1b[15~");
    assert_eq!(key(&mut enc, Key::F(12), Mods::NONE), b"\x1b[24~");
    assert_eq!(key(&mut enc, Key::PageDown, Mods::NONE), b"\x1b[6~");
    assert_eq!(enc.encode(Key::Char('a'), Mods::NONE, Action::Release, None).unwrap(), b"", "legacy: no releases");
    // The program switches to application cursor keys: the encoder follows
    // once synced with the terminal.
    t.write(b"\x1b[?1h");
    enc.sync(&t);
    assert_eq!(key(&mut enc, Key::Up, Mods::NONE), b"\x1bOA");
    // The Kitty keyboard protocol (disambiguate): ctrl-c is CSI u.
    t.write(b"\x1b[>1u");
    assert_eq!(t.kitty_keyboard_flags(), 1);
    enc.sync(&t);
    assert_eq!(key(&mut enc, Key::Char('c'), Mods::CTRL), b"\x1b[99;5u");
    assert_eq!(key(&mut enc, Key::Escape, Mods::NONE), b"\x1b[27u");
    // Every printable US key maps to a physical key and back to its text.
    let mut enc = KeyEncoder::new().unwrap();
    for c in (' '..='~').filter(|c| !c.is_control()) {
        assert_eq!(key(&mut enc, Key::Char(c), Mods::NONE), c.to_string().as_bytes(), "{c:?}");
    }
    assert_eq!(enc.encode(Key::Char('é'), Mods::NONE, Action::Press, Some("é")).unwrap(), "é".as_bytes());
}

#[test]
fn mouse_reports_follow_the_program_mode() {
    let (mut t, _, _) = term(80, 24);
    let mut m = MouseEncoder::new().unwrap();
    m.set_geometry(Geometry { width: 800, height: 480, cell_width: 10, cell_height: 20, ..Default::default() });
    m.sync(&t);
    let press = |m: &mut MouseEncoder, x, y| m.encode(MouseAction::Press, Some(MouseButton::Left), Mods::NONE, x, y).unwrap();
    assert_eq!(press(&mut m, 25.0, 45.0), b"", "no tracking: nothing");
    t.write(b"\x1b[?1000h\x1b[?1006h");
    m.sync(&t);
    // Cell (2, 2) zero-based is (3, 3) on the wire.
    assert_eq!(press(&mut m, 25.0, 45.0), b"\x1b[<0;3;3M");
    assert_eq!(m.encode(MouseAction::Release, Some(MouseButton::Left), Mods::NONE, 25.0, 45.0).unwrap(), b"\x1b[<0;3;3m");
    assert_eq!(m.encode(MouseAction::Press, Some(MouseButton::WheelUp), Mods::NONE, 5.0, 5.0).unwrap(), b"\x1b[<64;1;1M");
    assert_eq!(m.encode(MouseAction::Press, Some(MouseButton::Left), Mods::CTRL, 5.0, 5.0).unwrap(), b"\x1b[<16;1;1M");
    assert_eq!(m.encode(MouseAction::Motion, None, Mods::NONE, 15.0, 5.0).unwrap(), b"", "normal mode: no motion");
    // Legacy X10 encoding once SGR is off: 32 + button, 32 + 1-based cell.
    t.write(b"\x1b[?1006l");
    m.sync(&t);
    assert_eq!(press(&mut m, 25.0, 45.0), [0x1b, b'[', b'M', 32, 32 + 3, 32 + 3]);
    // Any-event tracking reports motion.
    t.write(b"\x1b[?1003h\x1b[?1006h");
    m.sync(&t);
    assert_eq!(m.encode(MouseAction::Motion, None, Mods::NONE, 15.0, 5.0).unwrap(), b"\x1b[<35;2;1M");
}

#[test]
fn hostile_bytes_do_not_break_the_binding() {
    let (mut t, mut r, mut g) = term(13, 5);
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    for round in 0..300 {
        let mut bytes = Vec::new();
        for _ in 0..(seed % 200) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let pick = (seed % 7) as u8;
            bytes.push(match pick {
                0 => 0x1b,
                1 => b'[',
                2 => (seed >> 8) as u8,
                3 => b';',
                4 => b'0' + (seed >> 16) as u8 % 10,
                5 => 0xe6,
                _ => (seed >> 24) as u8 & 0x7f,
            });
        }
        t.write(&bytes);
        let _ = t.take_output();
        if round % 37 == 0 {
            t.resize(1 + (seed % 40) as u16, 1 + (seed % 9) as u16, 7, 15).unwrap();
        }
        r.update(&t, &mut g).unwrap();
        assert_eq!(g.rows.len(), t.rows() as usize);
        assert!(g.rows.iter().all(|row| row.cells.len() == t.cols() as usize));
        if let Some((x, y)) = g.cursor.at {
            assert!(x < t.cols() && y < t.rows());
        }
        let _ = t.hyperlink_at((seed % 50) as u16, (seed % 12) as u16);
        let _ = t.text(None);
    }
}

/// One shell command as a shell with integration reports it: prompt,
/// input, output and end, each an OSC 133 mark.
fn command(prompt: &str, cmd: &str, output: &str, status: i32) -> String {
    let url: String = cmd.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("\x1b]133;A\x07{prompt}\x1b]133;B\x07{cmd}\r\n\x1b]133;C;cmdline_url={url}\x07{output}\x1b]133;D;{status}\x07")
}

#[test]
fn prompt_marks_arrive_in_order_with_command_and_status() {
    let (mut t, mut r, mut g) = term(40, 10);
    feed(&mut t, &mut r, &mut g, &command("$ ", "echo hi there", "hi there\r\n", 0));
    feed(&mut t, &mut r, &mut g, &command("$ ", "false", "", 1));
    let events = t.take_prompt_events();
    let kinds: Vec<PromptKind> = events.iter().map(|e| e.kind).collect();
    let prompt = PromptKind::PromptStart { continuation: false, right: false };
    use PromptKind::*;
    assert_eq!(kinds, [prompt, InputStart, OutputStart, CommandEnd, prompt, InputStart, OutputStart, CommandEnd]);
    assert_eq!(events[2].command, "echo hi there", "the decoded command line");
    assert_eq!(events[3].exit_code, Some(0));
    assert_eq!(events[7].exit_code, Some(1));
    assert_eq!(events[0].exit_code, None);
    assert!(t.take_prompt_events().is_empty(), "taken once");
    // Marks sit where the cursor was: the prompt at (0,0), input after
    // "$ ", output on the next row, the end after the output line.
    let at = |i: usize| events[i].mark.as_ref().and_then(|m| m.screen_point());
    assert_eq!(at(0), Some((0, 0)));
    assert_eq!(at(1), Some((2, 0)));
    assert_eq!(at(2), Some((0, 1)));
    assert_eq!(at(3), Some((0, 2)));
    assert_eq!(at(4), Some((0, 2)), "the second prompt starts where the first command ended");
    assert_eq!(at(6), Some((0, 3)));
    // A continuation prompt reports itself as one.
    feed(&mut t, &mut r, &mut g, "\x1b]133;A;k=c\x07> ");
    assert_eq!(t.take_prompt_events()[0].kind, PromptStart { continuation: true, right: false });
}

#[test]
fn the_cursor_is_at_the_prompt_only_between_input_and_output() {
    let (mut t, mut r, mut g) = term(40, 5);
    assert!(!t.cursor_at_prompt(), "no integration");
    feed(&mut t, &mut r, &mut g, "\x1b]133;A\x07$ \x1b]133;B\x07");
    assert!(t.cursor_at_prompt());
    feed(&mut t, &mut r, &mut g, "ls\r\n\x1b]133;C\x07");
    assert!(!t.cursor_at_prompt(), "the command runs");
}

#[test]
fn marks_follow_their_rows_into_history() {
    let (mut t, mut r, mut g) = term(20, 4);
    feed(&mut t, &mut r, &mut g, &command("$ ", "seq", "", 0));
    let events = t.take_prompt_events();
    let output = events[2].mark.as_ref().unwrap();
    assert_eq!(output.screen_point(), Some((0, 1)));
    // Push 10 rows: the screen point stays put (the screen includes
    // history); the row's text stays readable through it.
    let lines: String = (0..10).map(|i| format!("line {i}\r\n")).collect();
    feed(&mut t, &mut r, &mut g, &lines);
    assert!(t.total_rows() >= 12, "history kept: {}", t.total_rows());
    // The cursor in the same coordinates: the row after "line 9" (row 10).
    assert_eq!(t.cursor_screen_point(), (0, 11));
    feed(&mut t, &mut r, &mut g, "ab");
    assert_eq!(t.cursor_screen_point(), (2, 11));
    let (_, y) = output.screen_point().unwrap();
    assert_eq!(y, 1);
    let mut row = Row::default();
    assert!(t.read_screen_row(y, &mut row));
    assert_eq!(row.text().trim_end(), "line 0");
    assert!(t.read_screen_row(0, &mut row));
    assert_eq!(row.text().trim_end(), "$ seq");
    assert!(!t.read_screen_row(t.total_rows(), &mut row), "past the end");
    // A mark whose row is pruned from history has no value.
    let (mut t, mut r, mut g) = term(20, 4);
    t.set_scrollback_lines(Some(0)).unwrap();
    feed(&mut t, &mut r, &mut g, &command("$ ", "seq", "", 0));
    let events = t.take_prompt_events();
    // History is pruned a page at a time; enough rows drop the first page.
    let many: String = (0..5000).map(|i| format!("{i}\r\n")).collect();
    feed(&mut t, &mut r, &mut g, &many);
    assert_eq!(events[0].mark.as_ref().unwrap().screen_point(), None, "pruned");
}

#[test]
fn history_rows_read_with_their_colors() {
    let (mut t, mut r, mut g) = term(20, 3);
    let palette = t.palette();
    feed(&mut t, &mut r, &mut g, "\x1b[31mred\x1b[0m \x1b[1;4mbu\x1b[0m \x1b[48;2;1;2;3mbg\x1b[0m\r\n");
    feed(&mut t, &mut r, &mut g, "\x1b[44m\x1b[K\x1b[0m\r\n界x\r\n\r\n\r\n");
    let mut row = Row::default();
    assert!(t.read_screen_row(0, &mut row));
    assert_eq!(row.text().trim_end(), "red bu bg");
    assert_eq!(row.cells[0].fg, Some(palette[1]));
    assert!(row.cells[4].has(flags::BOLD));
    assert_eq!(row.cells[4].underline, Underline::Single);
    assert_eq!(row.cells[3].fg, None);
    assert_eq!(row.cells[7].bg, Some(Rgb::new(1, 2, 3)));
    assert!(t.read_screen_row(1, &mut row));
    assert_eq!(row.cells[5].bg, Some(palette[4]), "an erased row keeps its background");
    assert!(t.read_screen_row(2, &mut row));
    assert_eq!(row.cells[0].glyph, Glyph::Char('界'));
    assert_eq!(row.cells[0].wide, Wide::Wide);
    assert_eq!(row.cells[1].wide, Wide::SpacerTail);
    assert_eq!(row.cells[2].glyph, Glyph::Char('x'));
}

#[test]
fn soft_wrapped_rows_say_so_on_both_paths() {
    let (mut t, mut r, mut g) = term(10, 3);
    feed(&mut t, &mut r, &mut g, "0123456789abcde\r\nshort");
    assert!(g.rows[0].wrapped, "the long line goes on");
    assert!(!g.rows[1].wrapped && !g.rows[2].wrapped);
    let mut row = Row::default();
    assert!(t.read_screen_row(0, &mut row) && row.wrapped);
    assert!(t.read_screen_row(1, &mut row) && !row.wrapped);
    // Pushed into history, still wrapped.
    feed(&mut t, &mut r, &mut g, "\r\n\r\n\r\n\r\n");
    assert!(t.read_screen_row(0, &mut row) && row.wrapped && row.text() == "0123456789");
}
