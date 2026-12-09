//! The player's pins on the map, a one-line note each, and the note being
//! typed. They are the player's, not the map's knowledge: a pin may sit on
//! unsurveyed ground and reveals nothing. A game saves them as lines under a
//! key of its own ([`Pins::to_lines`], [`Pins::from_lines`]).

use crate::area::distance;

/// How many pins the map holds.
pub const PIN_CAP: usize = 64;
/// The longest note, in characters.
pub const NOTE_CHARS: usize = 40;

/// One pin: where, in the world's metres (x, z), and what the player wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub at: [f32; 2],
    pub note: String,
}

/// The player's pins, at most [`PIN_CAP`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins(Vec<Pin>);

/// A note as it is kept: no control characters, trimmed, at most
/// [`NOTE_CHARS`] long.
pub fn clean_note(note: &str) -> String {
    let kept: String = note.chars().filter(|c| !c.is_control()).collect();
    kept.trim().chars().take(NOTE_CHARS).collect()
}

impl Pins {
    pub fn pins(&self) -> &[Pin] {
        &self.0
    }

    pub fn is_full(&self) -> bool {
        self.0.len() >= PIN_CAP
    }

    /// Adds a pin; none past the cap, and none at a point that is not finite.
    pub fn place(&mut self, at: [f32; 2], note: &str) -> bool {
        if self.is_full() || !at.iter().all(|v| v.is_finite()) {
            return false;
        }
        self.0.push(Pin {
            at,
            note: clean_note(note),
        });
        true
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.0.len() {
            self.0.remove(index);
        }
    }

    pub fn move_to(&mut self, index: usize, at: [f32; 2]) {
        if let Some(pin) = self.0.get_mut(index)
            && at.iter().all(|v| v.is_finite())
        {
            pin.at = at;
        }
    }

    /// The pin nearest `at` within `reach` metres; of equals, the first.
    pub fn nearest(&self, at: [f32; 2], reach: f32) -> Option<usize> {
        self.0
            .iter()
            .enumerate()
            .map(|(index, pin)| (index, distance(pin.at, at)))
            .filter(|&(_, distance)| distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }

    /// The pins as a save keeps them, a line each: `<key> <x> <z> <note>`.
    pub fn to_lines(&self, key: &str) -> String {
        let mut lines = String::new();
        for pin in &self.0 {
            lines.push_str(&format!(
                "{key} {} {} {}\n",
                pin.at[0],
                pin.at[1],
                escape(&pin.note)
            ));
        }
        lines
    }

    /// Reads the lines under `key` back; a damaged one is dropped, the rest
    /// kept up to the cap.
    pub fn from_lines(key: &str, lines: &[&str]) -> Self {
        let mut pins = Self::default();
        for line in lines {
            let mut words = line.splitn(4, ' ');
            let (Some(word), Some(x), Some(z)) = (words.next(), words.next(), words.next()) else {
                continue;
            };
            if word != key {
                continue;
            }
            let (Ok(x), Ok(z)) = (x.parse::<f32>(), z.parse::<f32>()) else {
                continue;
            };
            pins.place([x, z], &unescape(words.next().unwrap_or_default()));
        }
        pins
    }
}

/// A note on one line with no surprise for the format: a backslash, a newline
/// and a carriage return are written as `\\`, `\n` and `\r`.
fn escape(note: &str) -> String {
    let mut out = String::with_capacity(note.len());
    for c in note.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// One key of the note being typed, as the game reads it from its keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKey<'a> {
    /// Places the pin with the note as typed and ends the note.
    Keep,
    /// Ends the note without a pin.
    Drop,
    /// Takes the last character.
    Erase,
    /// Types its printable characters.
    Text(&'a str),
}

/// A pin being placed: where, and the note typed so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    at: [f32; 2],
    note: String,
}

impl Draft {
    /// A draft at a world point, with an empty note.
    pub fn new(at: [f32; 2]) -> Draft {
        Draft {
            at,
            note: String::new(),
        }
    }

    pub fn at(&self) -> [f32; 2] {
        self.at
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    /// Feeds the keys, in order, to the note. `Keep` places the pin and `Drop`
    /// ends the note, and neither reads any further. Returns true while the
    /// note stays open.
    pub fn edit<'a>(
        &mut self,
        keys: impl IntoIterator<Item = NoteKey<'a>>,
        pins: &mut Pins,
    ) -> bool {
        for key in keys {
            match key {
                NoteKey::Keep => {
                    pins.place(self.at, &self.note);
                    return false;
                }
                NoteKey::Drop => return false,
                NoteKey::Erase => {
                    self.note.pop();
                }
                NoteKey::Text(text) => self.type_in(text),
            }
        }
        true
    }

    /// Types into the note: printable characters only, up to the longest note.
    fn type_in(&mut self, text: &str) {
        for c in text.chars().filter(|c| !c.is_control()) {
            if self.note.chars().count() < NOTE_CHARS {
                self.note.push(c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_round_trip_through_their_lines_with_odd_notes() {
        let mut pins = Pins::default();
        pins.place([-512.5, 80.25], "camp by the \\ well");
        pins.place([30.0, -7.0], "");
        pins.place([1.0, 2.0], "  two  spaces ");
        let text = pins.to_lines("mark");
        assert_eq!(text.lines().count(), 3, "one line each: {text:?}");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(Pins::from_lines("mark", &lines), pins);
    }

    #[test]
    fn a_newline_or_a_space_cannot_break_the_format() {
        // Control characters never get into a note; a backslash that would
        // read as an escape is itself escaped.
        assert_eq!(clean_note("a\nb\r\tc"), "abc");
        let mut pins = Pins::default();
        pins.place([0.0, 0.0], "x\\ny");
        let line = pins.to_lines("mark");
        assert_eq!(line.lines().count(), 1);
        assert_eq!(unescape(escape("a\nb\r\\c").as_str()), "a\nb\r\\c");
        let lines: Vec<&str> = line.lines().collect();
        assert_eq!(Pins::from_lines("mark", &lines).pins()[0].note, "x\\ny");
    }

    #[test]
    fn notes_are_cut_and_pins_capped() {
        let mut pins = Pins::default();
        pins.place([0.0, 0.0], &"n".repeat(100));
        assert_eq!(pins.pins()[0].note.chars().count(), NOTE_CHARS);
        for i in 1..PIN_CAP + 10 {
            let placed = pins.place([i as f32; 2], "p");
            assert_eq!(placed, i < PIN_CAP, "pin {i}");
        }
        assert_eq!(pins.pins().len(), PIN_CAP);
        // A save with too many reads up to the cap.
        let text = format!("{}mark 1 1 extra\n", pins.to_lines("mark"));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(Pins::from_lines("mark", &lines).pins().len(), PIN_CAP);
    }

    #[test]
    fn damaged_pin_lines_are_dropped_alone() {
        let lines = [
            "mark 1 2 fine",
            "mark x 2 bad",
            "mark 5",
            "mark nan 1 no",
            "mark 3 4",
        ];
        let pins = Pins::from_lines("mark", &lines);
        assert_eq!(pins.pins().len(), 2, "only the two sound lines");
        assert_eq!(pins.pins()[0].note, "fine");
    }

    #[test]
    fn pins_are_found_moved_and_removed() {
        let mut pins = Pins::default();
        pins.place([0.0, 0.0], "a");
        pins.place([100.0, 0.0], "b");
        assert_eq!(pins.nearest([90.0, 5.0], 20.0), Some(1));
        assert_eq!(pins.nearest([50.0, 0.0], 20.0), None);
        pins.move_to(1, [5.0, 5.0]);
        assert_eq!(pins.nearest([6.0, 5.0], 3.0), Some(1));
        pins.remove(0);
        assert_eq!(pins.pins().len(), 1);
        assert_eq!(pins.pins()[0].note, "b");
    }

    #[test]
    fn pins_write_todays_lines() {
        // Review Focus 6: the save text of the game the pins came from, byte for byte.
        let mut pins = Pins::default();
        pins.place([-512.5, 80.25], "camp by the \\ well");
        pins.place([30.0, -7.0], "");
        assert_eq!(
            pins.to_lines("mark"),
            "mark -512.5 80.25 camp by the \\\\ well\nmark 30 -7 \n"
        );
    }

    #[test]
    fn another_key_reads_only_its_own_lines() {
        let mut pins = Pins::default();
        pins.place([1.0, 2.0], "here");
        let text = pins.to_lines("pin");
        assert!(text.starts_with("pin "), "{text:?}");
        let lines: Vec<&str> = text.lines().collect();
        assert!(Pins::from_lines("mark", &lines).pins().is_empty());
        assert_eq!(Pins::from_lines("pin", &lines), pins);
    }

    #[test]
    fn a_draft_types_printable_text_up_to_the_note_length() {
        let mut pins = Pins::default();
        let mut draft = Draft::new([0.0, 0.0]);
        assert!(draft.edit([NoteKey::Text("a\tb\nc")], &mut pins));
        assert_eq!(draft.note(), "abc");
        let mut long = Draft::new([0.0, 0.0]);
        assert!(long.edit((0..50).map(|_| NoteKey::Text("n")), &mut pins));
        assert_eq!(long.note().chars().count(), NOTE_CHARS);
        assert!(draft.edit([NoteKey::Erase], &mut pins));
        assert_eq!(draft.note(), "ab");
        let mut empty = Draft::new([0.0, 0.0]);
        assert!(empty.edit([NoteKey::Erase], &mut pins));
        assert_eq!(empty.note(), "");
        assert!(pins.pins().is_empty());
    }

    #[test]
    fn keep_places_the_pin_and_reads_no_further() {
        let mut pins = Pins::default();
        let mut draft = Draft::new([1.0, 2.0]);
        let open = draft.edit(
            [NoteKey::Text("a"), NoteKey::Keep, NoteKey::Text("b")],
            &mut pins,
        );
        assert!(!open);
        assert_eq!(
            pins.pins(),
            [Pin {
                at: [1.0, 2.0],
                note: "a".into()
            }]
        );
        assert_eq!(draft.note(), "a");
    }

    #[test]
    fn drop_ends_the_note_without_a_pin() {
        let mut pins = Pins::default();
        let mut draft = Draft::new([1.0, 2.0]);
        assert!(!draft.edit([NoteKey::Text("a"), NoteKey::Drop], &mut pins));
        assert!(pins.pins().is_empty());
    }

    #[test]
    fn keep_at_the_cap_places_nothing() {
        let mut pins = Pins::default();
        for i in 0..PIN_CAP {
            pins.place([i as f32, 0.0], "p");
        }
        let mut draft = Draft::new([-1.0, -1.0]);
        assert!(!draft.edit([NoteKey::Keep], &mut pins));
        assert_eq!(pins.pins().len(), PIN_CAP);
    }
}
