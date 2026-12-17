//! A menu's keys, and a dialog's list and its yes/no question, as plain logic.

/// What a key means in a menu. [`menu_keys`](crate::menu_keys) reads them from
/// the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Left,
    Right,
    /// Tab.
    Next,
    /// Shift+Tab.
    Previous,
    /// Enter.
    Confirm,
    /// Escape.
    Back,
    Delete,
}

/// What moved the focus of a menu. A game gives each its own cue, or one for
/// all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuMove {
    /// A key lit another row (or the other answer of a question).
    Step,
    /// The pointer moved onto another row.
    Hover,
    /// The settings screen showed another tab.
    Tab,
    /// Enter or a click picked a row, answered yes or asked a question.
    Confirm,
    /// Escape, or a no.
    Back,
}

/// One step from `at` among `count`, wrapping both ways; 0 when `count` is 0.
/// An `at` past the end counts as the last.
pub fn step(at: usize, count: usize, forward: bool) -> usize {
    if count == 0 {
        return 0;
    }
    let by = if forward { 1 } else { count - 1 };
    (at.min(count - 1) + by) % count
}

/// A yes/no question, shown in place of a dialog's title and hint. Its answers
/// run left to right in an [`AnswerOrder`].
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub text: String,
    pub hint: String,
    pub yes: String,
    pub no: String,
}

/// One row of a dialog's list.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogRow {
    pub name: String,
    pub detail: String,
    /// A disabled row is drawn dim and picks nothing.
    pub enabled: bool,
    /// Asked before the row is picked; its yes is the pick.
    pub confirm: Option<Question>,
    /// Asked on Delete; `None` cannot be deleted.
    pub delete: Option<Question>,
}

impl DialogRow {
    /// An enabled row with no detail and no questions.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            detail: String::new(),
            enabled: true,
            confirm: None,
            delete: None,
        }
    }
}

/// How a dialog's rows lie, and so which keys move the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogDirection {
    /// A list: Up and Down step round it; Left and Right do nothing.
    #[default]
    Column,
    /// A row of buttons, chosen by side: Left or Up the one before, Right or
    /// Down the one after, never wrapping round.
    Row,
}

/// How a question's answers stand. The left one is lit first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnswerOrder {
    /// Yes left: a second Enter says yes.
    #[default]
    YesFirst,
    /// No left, the safe answer: a second Enter changes nothing.
    NoFirst,
}

impl AnswerOrder {
    /// The two answers, true for yes.
    pub(crate) fn left_to_right(self) -> [bool; 2] {
        match self {
            Self::YesFirst => [true, false],
            Self::NoFirst => [false, true],
        }
    }
}

/// What a question was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A row's `confirm`, asked before it is picked.
    Pick,
    /// A row's `delete`.
    Delete,
}

/// What an input made of a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogChoice {
    /// A row was picked.
    Row(usize),
    /// A question was answered (a no too), and is closed.
    Answer { row: usize, asked: Asked, yes: bool },
    /// Escape or the back button, with no question waiting.
    Back,
}

/// A step asked of a dialog, by key or by pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogInput {
    Key(MenuKey),
    /// The pointer moved over a row.
    Hover(usize),
    /// The pointer moved over an answer button: yes or no. It lights that
    /// answer while a question waits, and does nothing else.
    HoverAnswer(bool),
    /// A row was clicked.
    Click(usize),
    /// An answer button was clicked: yes or no.
    Answer(bool),
    /// The delete button below the rows was clicked: it deletes the lit row.
    Delete,
    /// The delete button on a row was clicked: it lights that row and deletes it.
    DeleteRow(usize),
}

impl DialogInput {
    /// The pointer only passed over something.
    pub(crate) fn is_hover(self) -> bool {
        matches!(self, Self::Hover(_) | Self::HoverAnswer(_))
    }
}

/// A dialog's cursor and the question waiting, if any. The rows are the game's:
/// every call is given them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogState {
    lit: usize,
    asking: Option<(usize, Asked)>,
    /// The answer that is lit while asking.
    yes: bool,
    answers: AnswerOrder,
}

impl DialogState {
    /// The cursor on `row`, nothing asked.
    pub fn at(row: usize) -> Self {
        Self {
            lit: row,
            ..Self::default()
        }
    }

    /// The same state with the answers of its questions standing in `answers`.
    pub fn with_answers(self, answers: AnswerOrder) -> Self {
        Self { answers, ..self }
    }

    /// The row under the cursor.
    pub fn lit(&self) -> usize {
        self.lit
    }

    /// The row a question waits for, and what it is for.
    pub fn asking(&self) -> Option<(usize, Asked)> {
        self.asking
    }

    /// Whether the yes answer is the lit one.
    pub fn yes_lit(&self) -> bool {
        self.yes
    }

    /// The question waiting.
    pub fn question<'a>(&self, rows: &'a [DialogRow]) -> Option<&'a Question> {
        let (row, asked) = self.asking?;
        let row = rows.get(row)?;
        match asked {
            Asked::Pick => row.confirm.as_ref(),
            Asked::Delete => row.delete.as_ref(),
        }
    }

    /// Keeps the cursor on `rows` after they changed, and drops a question that
    /// is gone, with its row or from it. True if anything changed.
    pub fn fit(&mut self, rows: &[DialogRow]) -> bool {
        let before = *self;
        self.lit = self.lit.min(rows.len().saturating_sub(1));
        if self.asking.is_some() && self.question(rows).is_none() {
            self.asking = None;
        }
        *self != before
    }

    /// Applies one input to the dialog; what it chose, if anything.
    pub fn input(
        &mut self,
        rows: &[DialogRow],
        direction: DialogDirection,
        input: DialogInput,
    ) -> Option<DialogChoice> {
        if self.asking.is_some() {
            return self.answer(input);
        }
        match input {
            DialogInput::Key(MenuKey::Up) => self.go(rows.len(), direction, false),
            DialogInput::Key(MenuKey::Down) => self.go(rows.len(), direction, true),
            DialogInput::Key(MenuKey::Left) if direction == DialogDirection::Row => {
                self.go(rows.len(), direction, false);
            }
            DialogInput::Key(MenuKey::Right) if direction == DialogDirection::Row => {
                self.go(rows.len(), direction, true);
            }
            DialogInput::Key(MenuKey::Confirm) => return self.pick(rows),
            DialogInput::Key(MenuKey::Back) => return Some(DialogChoice::Back),
            DialogInput::Key(MenuKey::Delete) | DialogInput::Delete => self.ask_delete(rows),
            DialogInput::Hover(row) => {
                if row < rows.len() {
                    self.lit = row;
                }
            }
            DialogInput::Click(row) => {
                self.lit = row.min(rows.len().saturating_sub(1));
                return self.pick(rows);
            }
            DialogInput::DeleteRow(row) => {
                if row < rows.len() {
                    self.lit = row;
                    self.ask_delete(rows);
                }
            }
            // A column has no sides; Tab and the answer buttons are not a list's.
            DialogInput::Key(
                MenuKey::Left | MenuKey::Right | MenuKey::Next | MenuKey::Previous,
            )
            | DialogInput::Answer(_)
            | DialogInput::HoverAnswer(_) => {}
        }
        None
    }

    /// What `input` moved, given the state it started from and what it chose.
    /// Nothing when the lit row, the lit answer and the question stayed: a step
    /// that ran into the end of a row of buttons moves nothing.
    pub fn moved(
        &self,
        before: &DialogState,
        input: DialogInput,
        choice: Option<DialogChoice>,
    ) -> Option<MenuMove> {
        match choice {
            Some(DialogChoice::Back | DialogChoice::Answer { yes: false, .. }) => {
                return Some(MenuMove::Back);
            }
            Some(_) => return Some(MenuMove::Confirm),
            None => {}
        }
        if self.asking.is_some() && self.asking != before.asking {
            Some(MenuMove::Confirm)
        } else if (self.lit, self.yes) != (before.lit, before.yes) {
            Some(if input.is_hover() {
                MenuMove::Hover
            } else {
                MenuMove::Step
            })
        } else {
            None
        }
    }

    /// An input while a question waits. Keep the row and the pending answer
    /// until the question closes: only an answer ends it.
    fn answer(&mut self, input: DialogInput) -> Option<DialogChoice> {
        let (row, asked) = self.asking?;
        let [left, right] = self.answers.left_to_right();
        let yes = match input {
            // By side, not a toggle: a second Right must not come back round to
            // the left answer.
            DialogInput::Key(MenuKey::Left) => {
                self.yes = left;
                return None;
            }
            DialogInput::Key(MenuKey::Right) => {
                self.yes = right;
                return None;
            }
            DialogInput::Key(MenuKey::Confirm) => self.yes,
            DialogInput::Key(MenuKey::Back) | DialogInput::Click(_) => false,
            DialogInput::Answer(yes) => yes,
            DialogInput::HoverAnswer(yes) => {
                self.yes = yes;
                return None;
            }
            _ => return None,
        };
        self.asking = None;
        Some(DialogChoice::Answer { row, asked, yes })
    }

    /// One step of the cursor, `forward` or back.
    fn go(&mut self, count: usize, direction: DialogDirection, forward: bool) {
        let last = count.saturating_sub(1);
        self.lit = match (direction, forward) {
            (DialogDirection::Column, _) => step(self.lit, count, forward),
            (DialogDirection::Row, false) => self.lit.min(last).saturating_sub(1),
            (DialogDirection::Row, true) => (self.lit + 1).min(last),
        };
    }

    /// Enter or a click on the lit row: nothing on a disabled one or none, a
    /// question first on a row that has one, else the pick.
    fn pick(&mut self, rows: &[DialogRow]) -> Option<DialogChoice> {
        let row = rows.get(self.lit).filter(|row| row.enabled)?;
        if row.confirm.is_some() {
            self.ask(Asked::Pick);
            return None;
        }
        Some(DialogChoice::Row(self.lit))
    }

    pub(crate) fn can_delete(&self, rows: &[DialogRow]) -> bool {
        self.asking.is_none() && rows.get(self.lit).is_some_and(|row| row.delete.is_some())
    }

    fn ask_delete(&mut self, rows: &[DialogRow]) {
        if self.can_delete(rows) {
            self.ask(Asked::Delete);
        }
    }

    fn ask(&mut self, asked: Asked) {
        self.asking = Some((self.lit, asked));
        [self.yes, _] = self.answers.left_to_right();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_wraps_both_ways_and_survives_an_empty_list() {
        assert_eq!(step(0, 4, false), 3);
        assert_eq!(step(3, 4, true), 0);
        assert_eq!(step(1, 4, true), 2);
        assert_eq!(step(0, 0, true), 0);
        // A list that shrank under the cursor steps from its new end.
        assert_eq!(step(5, 3, false), 1);
    }

    #[test]
    fn step_matches_the_screens_old_wrap() {
        for count in 1..=5 {
            for at in 0..count {
                for forward in [true, false] {
                    let by = if forward { 1 } else { count - 1 };
                    assert_eq!(step(at, count, forward), (at + by) % count);
                }
            }
        }
    }

    use DialogChoice::{Answer, Back, Row};
    use DialogDirection::Column;

    fn question() -> Question {
        Question {
            text: "sure?".into(),
            hint: "really".into(),
            yes: "yes".into(),
            no: "no".into(),
        }
    }

    /// A row with neither question.
    fn plain(name: &str) -> DialogRow {
        DialogRow::new(name)
    }

    /// A row asked before it is picked and asked on Delete.
    fn asking(name: &str) -> DialogRow {
        DialogRow {
            confirm: Some(question()),
            delete: Some(question()),
            ..plain(name)
        }
    }

    fn plain_rows(count: usize) -> Vec<DialogRow> {
        (0..count).map(|at| plain(&format!("row {at}"))).collect()
    }

    fn feed(
        state: &mut DialogState,
        rows: &[DialogRow],
        direction: DialogDirection,
        input: DialogInput,
    ) -> Option<DialogChoice> {
        state.input(rows, direction, input)
    }

    /// A key in a column.
    fn key(state: &mut DialogState, rows: &[DialogRow], key: MenuKey) -> Option<DialogChoice> {
        feed(state, rows, Column, DialogInput::Key(key))
    }

    #[test]
    fn up_and_down_wrap_round_the_list() {
        let rows = plain_rows(6);
        let mut state = DialogState::default();
        assert_eq!(key(&mut state, &rows, MenuKey::Up), None);
        assert_eq!(state.lit(), 5);
        key(&mut state, &rows, MenuKey::Down);
        assert_eq!(state.lit(), 0);
    }

    #[test]
    fn left_and_right_choose_the_answer() {
        let rows = [asking("a")];
        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Confirm);
        assert!(state.yes_lit());
        // Twice: No stays lit.
        key(&mut state, &rows, MenuKey::Right);
        key(&mut state, &rows, MenuKey::Right);
        assert!(!state.yes_lit());
        let no = Answer {
            row: 0,
            asked: Asked::Pick,
            yes: false,
        };
        assert_eq!(key(&mut state, &rows, MenuKey::Confirm), Some(no));
        assert_eq!(state.asking(), None);
        // Asked again, it starts on Yes again.
        key(&mut state, &rows, MenuKey::Confirm);
        assert_eq!(state.asking(), Some((0, Asked::Pick)));
        assert!(state.yes_lit());
        key(&mut state, &rows, MenuKey::Right);
        assert!(!state.yes_lit());
        key(&mut state, &rows, MenuKey::Left);
        assert!(state.yes_lit());
        let yes = Answer {
            row: 0,
            asked: Asked::Pick,
            yes: true,
        };
        assert_eq!(key(&mut state, &rows, MenuKey::Confirm), Some(yes));
    }

    /// What `input` would choose in `state`, which stays as it is.
    fn answered_by(
        mut state: DialogState,
        rows: &[DialogRow],
        input: DialogInput,
    ) -> Option<DialogChoice> {
        feed(&mut state, rows, Column, input)
    }

    #[test]
    fn with_no_first_a_second_enter_says_no_and_the_sides_are_swapped() {
        let rows = [asking("a")];
        for (opener, asked) in [
            (MenuKey::Confirm, Asked::Pick),
            (MenuKey::Delete, Asked::Delete),
        ] {
            let mut state = DialogState::default().with_answers(AnswerOrder::NoFirst);
            let [yes, no] = [true, false].map(|yes| Some(Answer { row: 0, asked, yes }));
            key(&mut state, &rows, opener);
            assert!(!state.yes_lit(), "no is lit first");
            let enter = DialogInput::Key(MenuKey::Confirm);
            assert_eq!(answered_by(state, &rows, enter), no);

            // Twice each: a side, not a toggle.
            for (side, lit) in [(MenuKey::Right, true), (MenuKey::Left, false)] {
                key(&mut state, &rows, side);
                key(&mut state, &rows, side);
                assert_eq!(state.yes_lit(), lit, "{side:?}");
            }
            key(&mut state, &rows, MenuKey::Right);
            assert_eq!(answered_by(state, &rows, enter), yes);
            let escape = DialogInput::Key(MenuKey::Back);
            assert_eq!(answered_by(state, &rows, escape), no);
            for (clicked, answer) in [(true, yes), (false, no)] {
                let click = DialogInput::Answer(clicked);
                assert_eq!(answered_by(state, &rows, click), answer);
            }
            feed(&mut state, &rows, Column, DialogInput::HoverAnswer(false));
            assert!(!state.yes_lit(), "the pointer lights the answer it is on");

            // Asked again, it starts on no again.
            key(&mut state, &rows, MenuKey::Right);
            key(&mut state, &rows, MenuKey::Back);
            key(&mut state, &rows, opener);
            assert!(!state.yes_lit());
        }
    }

    #[test]
    fn a_rows_delete_button_asks_for_its_row_whatever_is_lit() {
        let mut rows = vec![asking("a"), plain("b"), asking("damaged")];
        rows[2].enabled = false;
        for (row, asked) in [
            (0, Some((0, Asked::Delete))),
            (1, None),
            (2, Some((2, Asked::Delete))),
            (3, None),
        ] {
            let mut state = DialogState::at(1);
            let chosen = feed(&mut state, &rows, Column, DialogInput::DeleteRow(row));
            assert_eq!((chosen, state.asking()), (None, asked), "row {row}");
        }

        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Confirm);
        let waiting = state;
        feed(&mut state, &rows, Column, DialogInput::DeleteRow(2));
        assert_eq!(state, waiting, "a question holds its row");
    }

    #[test]
    fn a_question_holds_its_row_target_and_answer() {
        for (opener, asked) in [
            (MenuKey::Confirm, Asked::Pick),
            (MenuKey::Delete, Asked::Delete),
        ] {
            let rows = [asking("a"), asking("b"), asking("c")];
            let mut state = DialogState::default();
            key(&mut state, &rows, MenuKey::Down);
            assert_eq!(key(&mut state, &rows, opener), None);
            assert_eq!(state.asking(), Some((1, asked)));
            assert!(state.yes_lit());
            key(&mut state, &rows, MenuKey::Right);

            let held = state;
            for held_key in [MenuKey::Up, MenuKey::Down, MenuKey::Delete] {
                assert_eq!(key(&mut state, &rows, held_key), None);
                assert_eq!(state, held, "{held_key:?}");
            }
            assert_eq!(feed(&mut state, &rows, Column, DialogInput::Hover(2)), None);
            assert_eq!(state, held, "a hover");

            let no = Answer {
                row: 1,
                asked,
                yes: false,
            };
            assert_eq!(key(&mut state, &rows, MenuKey::Back), Some(no));
            assert_eq!(state.asking(), None);
            key(&mut state, &rows, MenuKey::Down);
            assert_eq!(state.lit(), 2);
        }
    }

    #[test]
    fn the_yes_button_says_yes_whichever_answer_is_lit() {
        let rows = [asking("a")];
        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Confirm);
        key(&mut state, &rows, MenuKey::Right);
        let yes = Answer {
            row: 0,
            asked: Asked::Pick,
            yes: true,
        };
        let answer = feed(&mut state, &rows, Column, DialogInput::Answer(true));
        assert_eq!(answer, Some(yes));
        assert_eq!(state.asking(), None);
    }

    #[test]
    fn clicking_a_row_while_asked_says_no_and_then_picks() {
        let rows = [asking("a"), plain("b")];
        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Confirm);
        let no = Answer {
            row: 0,
            asked: Asked::Pick,
            yes: false,
        };
        let clicked = feed(&mut state, &rows, Column, DialogInput::Click(1));
        assert_eq!(clicked, Some(no));
        assert_eq!(state.lit(), 0, "the click only answered");
        // With no question, a click picks the row.
        let clicked = feed(&mut state, &rows, Column, DialogInput::Click(1));
        assert_eq!(clicked, Some(Row(1)));
        assert_eq!(state.lit(), 1);
    }

    #[test]
    fn a_row_with_a_question_asks_before_it_is_picked() {
        let rows = [asking("a")];
        let mut state = DialogState::default();
        assert_eq!(key(&mut state, &rows, MenuKey::Confirm), None);
        assert_eq!(state.asking(), Some((0, Asked::Pick)));
        assert_eq!(state.question(&rows), Some(&question()));
        let yes = Answer {
            row: 0,
            asked: Asked::Pick,
            yes: true,
        };
        assert_eq!(key(&mut state, &rows, MenuKey::Confirm), Some(yes));
        assert_eq!(state.question(&rows), None);
    }

    #[test]
    fn the_column_wraps_and_enter_picks() {
        let rows = plain_rows(5);
        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Up);
        assert_eq!(state.lit(), 4);
        key(&mut state, &rows, MenuKey::Down);
        assert_eq!(state.lit(), 0);
        assert_eq!(key(&mut state, &rows, MenuKey::Confirm), Some(Row(0)));
    }

    fn feed_asking(state: &mut DialogState, rows: &[DialogRow], input: DialogInput) {
        feed(state, rows, Column, input);
    }

    #[test]
    fn the_pointer_over_an_answer_lights_it_and_says_hover_only_when_it_moved() {
        let rows = [asking("a")];
        let mut state = DialogState::default();
        feed_asking(&mut state, &rows, DialogInput::Key(MenuKey::Confirm));
        assert!(state.yes_lit(), "asked: yes first");
        let moved = |state: &mut DialogState, yes| {
            let before = *state;
            let input = DialogInput::HoverAnswer(yes);
            let choice = feed(state, &rows, Column, input);
            assert_eq!(choice, None, "a hover answers nothing");
            state.moved(&before, input, choice)
        };
        assert_eq!(moved(&mut state, true), None, "yes is lit already");
        assert_eq!(moved(&mut state, false), Some(MenuMove::Hover));
        assert!(!state.yes_lit());
        assert_eq!(moved(&mut state, false), None, "the same answer again");
        assert_eq!(moved(&mut state, true), Some(MenuMove::Hover));
        assert_eq!(state.asking(), Some((0, Asked::Pick)), "still asking");
    }

    #[test]
    fn the_pointer_over_an_answer_while_nothing_is_asked_does_nothing() {
        let rows = plain_rows(2);
        let mut state = DialogState::default();
        let before = state;
        let input = DialogInput::HoverAnswer(false);
        assert_eq!(feed(&mut state, &rows, Column, input), None);
        assert_eq!(state, before);
        assert_eq!(state.moved(&before, input, None), None);
    }

    #[test]
    fn a_row_hovered_while_a_question_waits_lights_nothing() {
        let rows = [asking("a"), plain("b")];
        let mut state = DialogState::default();
        feed_asking(&mut state, &rows, DialogInput::Key(MenuKey::Confirm));
        let before = state;
        let input = DialogInput::Hover(1);
        assert_eq!(feed(&mut state, &rows, Column, input), None);
        assert_eq!(state, before);
        assert_eq!(state.moved(&before, input, None), None);
    }

    #[test]
    fn a_row_of_buttons_is_chosen_by_side() {
        let rows = plain_rows(2);
        let mut state = DialogState::default();
        for (code, lit) in [
            (MenuKey::Right, 1),
            (MenuKey::Left, 0),
            (MenuKey::Down, 1),
            (MenuKey::Right, 1),
            (MenuKey::Up, 0),
        ] {
            feed(
                &mut state,
                &rows,
                DialogDirection::Row,
                DialogInput::Key(code),
            );
            assert_eq!(state.lit(), lit, "{code:?}");
        }
        let picked = feed(
            &mut state,
            &rows,
            DialogDirection::Row,
            DialogInput::Key(MenuKey::Confirm),
        );
        assert_eq!(picked, Some(Row(state.lit())));
    }

    #[test]
    fn a_disabled_row_picks_nothing_but_may_be_deleted() {
        let disabled = DialogRow {
            enabled: false,
            delete: Some(question()),
            ..plain("a")
        };
        let rows = [plain("first"), disabled];
        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Down);
        assert_eq!(state.lit(), 1);
        assert_eq!(key(&mut state, &rows, MenuKey::Confirm), None);
        assert_eq!(feed(&mut state, &rows, Column, DialogInput::Click(1)), None);
        assert_eq!(state, DialogState::at(1));
        key(&mut state, &rows, MenuKey::Delete);
        assert_eq!(state.asking(), Some((1, Asked::Delete)));
    }

    #[test]
    fn delete_asks_only_on_a_row_that_may_be_deleted() {
        let rows = [plain("a")];
        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Delete);
        assert_eq!(state.asking(), None);
        feed(&mut state, &rows, Column, DialogInput::Delete);
        assert_eq!(state.asking(), None);

        let rows = [asking("a")];
        feed(&mut state, &rows, Column, DialogInput::Delete);
        assert_eq!(state.asking(), Some((0, Asked::Delete)));
    }

    #[test]
    fn hover_lights_only_a_row_that_exists_and_never_while_asked() {
        let rows = [asking("a"), plain("b")];
        let mut state = DialogState::default();
        feed(&mut state, &rows, Column, DialogInput::Hover(1));
        assert_eq!(state.lit(), 1);
        feed(&mut state, &rows, Column, DialogInput::Hover(2));
        assert_eq!(state.lit(), 1, "past the end");
        feed(&mut state, &rows, Column, DialogInput::Hover(0));
        key(&mut state, &rows, MenuKey::Confirm);
        feed(&mut state, &rows, Column, DialogInput::Hover(1));
        assert_eq!(state.lit(), 0, "while asked");
    }

    #[test]
    fn a_click_past_the_end_picks_the_last() {
        let rows = plain_rows(3);
        let mut state = DialogState::default();
        let picked = feed(&mut state, &rows, Column, DialogInput::Click(9));
        assert_eq!(picked, Some(Row(2)));
        assert_eq!(state.lit(), 2);

        let mut state = DialogState::default();
        assert_eq!(feed(&mut state, &[], Column, DialogInput::Click(4)), None);
        assert_eq!(state.lit(), 0);
    }

    #[test]
    fn back_says_no_while_asked_and_goes_back_otherwise() {
        let rows = [asking("a")];
        let mut state = DialogState::default();
        assert_eq!(key(&mut state, &rows, MenuKey::Back), Some(Back));
        key(&mut state, &rows, MenuKey::Confirm);
        let no = Answer {
            row: 0,
            asked: Asked::Pick,
            yes: false,
        };
        assert_eq!(key(&mut state, &rows, MenuKey::Back), Some(no));
        assert_eq!(key(&mut state, &rows, MenuKey::Back), Some(Back));
    }

    #[test]
    fn tab_and_a_stray_answer_do_nothing() {
        let rows = [asking("a"), plain("b")];
        let mut state = DialogState::at(1);
        let before = state;
        for input in [
            DialogInput::Key(MenuKey::Next),
            DialogInput::Key(MenuKey::Previous),
            DialogInput::Answer(true),
            DialogInput::Answer(false),
        ] {
            assert_eq!(feed(&mut state, &rows, Column, input), None);
            assert_eq!(state, before, "{input:?}");
        }
        // Nor does Tab answer a question.
        let mut state = DialogState::default();
        key(&mut state, &rows, MenuKey::Confirm);
        let asked = state;
        assert_eq!(key(&mut state, &rows, MenuKey::Next), None);
        assert_eq!(state, asked);
    }

    #[test]
    fn fit_keeps_the_cursor_on_a_shorter_list_and_drops_a_question_whose_row_went() {
        let rows = [asking("a"), asking("b"), asking("c")];
        let mut state = DialogState::at(2);
        assert!(!state.fit(&rows), "nothing to fit");
        key(&mut state, &rows, MenuKey::Delete);
        assert!(state.fit(&rows[..2]));
        assert_eq!(state.lit(), 1);
        assert_eq!(state.asking(), None);
        assert!(!state.fit(&rows[..2]));
        assert!(state.fit(&[]));
        assert_eq!(state.lit(), 0);
    }

    #[test]
    fn fit_drops_a_question_the_row_no_longer_has() {
        let mut rows = [asking("a"), asking("b")];
        let mut state = DialogState::at(1);
        key(&mut state, &rows, MenuKey::Confirm);
        assert_eq!(state.asking(), Some((1, Asked::Pick)));
        // The row is still there; the question of Enter is not (Delete's stays).
        rows[1].confirm = None;
        assert!(state.fit(&rows));
        assert_eq!(state.asking(), None);
        assert_eq!(state.lit(), 1);
    }

    #[test]
    fn left_and_right_do_nothing_in_a_column() {
        let rows = plain_rows(3);
        let mut state = DialogState::at(1);
        for code in [MenuKey::Left, MenuKey::Right] {
            assert_eq!(key(&mut state, &rows, code), None);
            assert_eq!(state.lit(), 1, "{code:?}");
        }
    }

    /// What an input moved: the state before it, the input, then `moved`.
    fn moved_by(
        state: &mut DialogState,
        rows: &[DialogRow],
        direction: DialogDirection,
        input: DialogInput,
    ) -> Option<MenuMove> {
        let before = *state;
        let choice = state.input(rows, direction, input);
        state.moved(&before, input, choice)
    }

    fn key_moved(state: &mut DialogState, rows: &[DialogRow], code: MenuKey) -> Option<MenuMove> {
        moved_by(state, rows, Column, DialogInput::Key(code))
    }

    #[test]
    fn a_key_that_lit_another_row_steps_and_one_that_did_not_says_nothing() {
        let rows = plain_rows(3);
        let mut state = DialogState::default();
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Down),
            Some(MenuMove::Step)
        );
        // A column wraps, and a wrap moves.
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Up),
            Some(MenuMove::Step)
        );
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Up),
            Some(MenuMove::Step)
        );
        assert_eq!(state.lit(), 2);
        // Nothing to move on in a column: its sides, Tab, a lone row.
        for code in [
            MenuKey::Left,
            MenuKey::Right,
            MenuKey::Next,
            MenuKey::Previous,
        ] {
            assert_eq!(key_moved(&mut state, &rows, code), None, "{code:?}");
        }
        let one = plain_rows(1);
        let mut state = DialogState::default();
        assert_eq!(key_moved(&mut state, &one, MenuKey::Down), None);
    }

    #[test]
    fn a_row_of_buttons_stops_at_its_ends_without_a_move() {
        let rows = plain_rows(2);
        let mut state = DialogState::default();
        let mut go = |code| {
            moved_by(
                &mut state,
                &rows,
                DialogDirection::Row,
                DialogInput::Key(code),
            )
        };
        assert_eq!(go(MenuKey::Left), None);
        assert_eq!(go(MenuKey::Right), Some(MenuMove::Step));
        assert_eq!(go(MenuKey::Right), None);
        assert_eq!(go(MenuKey::Left), Some(MenuMove::Step));
    }

    #[test]
    fn a_pointer_that_lit_another_row_hovers_and_one_on_the_lit_row_does_not() {
        let rows = plain_rows(3);
        let mut state = DialogState::default();
        let hover =
            |state: &mut DialogState, row| moved_by(state, &rows, Column, DialogInput::Hover(row));
        assert_eq!(hover(&mut state, 2), Some(MenuMove::Hover));
        assert_eq!(hover(&mut state, 2), None);
        // A row that is not there lights nothing.
        assert_eq!(hover(&mut state, 9), None);
    }

    #[test]
    fn enter_and_a_click_that_did_something_confirm_and_escape_goes_back() {
        let rows = [
            plain("a"),
            DialogRow {
                enabled: false,
                ..plain("b")
            },
        ];
        let mut state = DialogState::default();
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Confirm),
            Some(MenuMove::Confirm)
        );
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Back),
            Some(MenuMove::Back)
        );
        let click =
            |state: &mut DialogState, row| moved_by(state, &rows, Column, DialogInput::Click(row));
        assert_eq!(click(&mut state, 0), Some(MenuMove::Confirm));
        // A disabled row picks nothing: the click only lit it.
        assert_eq!(click(&mut state, 1), Some(MenuMove::Step));
        assert_eq!(click(&mut state, 1), None);
        assert_eq!(key_moved(&mut state, &rows, MenuKey::Confirm), None);
    }

    #[test]
    fn a_question_confirms_when_asked_steps_between_answers_and_goes_back_on_a_no() {
        let rows = [asking("a")];
        let mut state = DialogState::default();
        // Delete asks too.
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Delete),
            Some(MenuMove::Confirm)
        );
        // Yes is lit first: Left stays, Right goes to no, Right stays.
        assert_eq!(key_moved(&mut state, &rows, MenuKey::Left), None);
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Right),
            Some(MenuMove::Step)
        );
        assert_eq!(key_moved(&mut state, &rows, MenuKey::Right), None);
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Confirm),
            Some(MenuMove::Back)
        );
        // Again: yes is lit, and Enter confirms.
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Confirm),
            Some(MenuMove::Confirm)
        );
        assert_eq!(
            key_moved(&mut state, &rows, MenuKey::Confirm),
            Some(MenuMove::Confirm)
        );
        // The buttons: yes confirms, no goes back.
        key_moved(&mut state, &rows, MenuKey::Confirm);
        let answer =
            |state: &mut DialogState, yes| moved_by(state, &rows, Column, DialogInput::Answer(yes));
        assert_eq!(answer(&mut state, true), Some(MenuMove::Confirm));
        key_moved(&mut state, &rows, MenuKey::Confirm);
        assert_eq!(answer(&mut state, false), Some(MenuMove::Back));
    }
}
