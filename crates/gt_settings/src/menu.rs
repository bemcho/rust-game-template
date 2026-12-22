//! The settings screen's behaviour: tabs, rows, staged edits and what they ask the game to do.
//! The screen draws `rows()`, feeds `input` and carries out the effects.

use crate::bindings::BindingTable;
use crate::condition::ConditionBook;
use crate::dialog::{MenuMove, step};
use crate::help::{Offered, RowId, fixed_values};
use crate::presets::{AUTO, KeyValue, Presets};
use crate::values::{DisplayMode, DisplaySettings, PixelSize, Values, entry_value, switch_text};

const VOLUME_STEP: f32 = 0.05;
/// In the order of the enum, which indexes it.
pub(crate) const MODES: [DisplayMode; 3] = [
    DisplayMode::Windowed,
    DisplayMode::Borderless,
    DisplayMode::Fullscreen,
];

/// One option for a game's Settings row.
#[derive(Clone, Debug)]
pub struct GameChoice {
    /// The stable value written to the settings file.
    pub value: String,
    /// The text shown to the player.
    pub label: String,
}

/// A choice row supplied by the game for the Game or the Graphics tab.
#[derive(Clone, Debug)]
pub struct GameRow {
    /// The settings key, without the `game.` prefix.
    pub key: String,
    /// The text shown beside the choice.
    pub label: String,
    /// The options, in the order the arrows cycle through them.
    pub choices: Vec<GameChoice>,
    /// The stored value to show when the saved choice is missing or unknown.
    pub default: String,
}

impl GameRow {
    fn offers(&self, value: &str) -> bool {
        self.choices.iter().any(|one| one.value == value)
    }

    /// The index of the choice with `value`, or of the default's.
    fn choice_of(&self, value: Option<&str>) -> usize {
        let at = |wanted: &str| self.choices.iter().position(|one| one.value == wanted);
        value
            .and_then(at)
            .or_else(|| at(&self.default))
            .expect("a registered row has a default choice")
    }
}

/// The value `row` shows for `value`: itself if the row offers it, else the
/// default. Without a row there is only the value.
pub(crate) fn shown_value(row: Option<&GameRow>, value: &str) -> String {
    match row {
        Some(row) => row.choices[row.choice_of(Some(value))].value.clone(),
        None => value.to_owned(),
    }
}

/// One line for each value of a preset that no row can show.
pub(crate) fn preset_problems<'a>(
    preset_values: &Presets,
    labels: &[String],
    row_for: impl Fn(&str) -> Option<&'a GameRow>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (preset, label) in labels.iter().enumerate() {
        for (key, value) in preset_values.governed(preset) {
            let wrong = match row_for(key) {
                None => "for which there is no row",
                Some(row) if row.offers(value) => continue,
                Some(_) => "which is not one of its row's choices; the default shows",
            };
            problems.push(format!(
                "settings: graphics preset {label} sets game.{key} = {value}, {wrong}"
            ));
        }
    }
    problems
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Display,
    Audio,
    Graphics,
    Controls,
    Game,
    Custom(usize),
}

impl Tab {
    /// Built-in tabs in display order, followed by custom tabs at runtime.
    pub(crate) const ALL: [Tab; 5] = [
        Tab::Display,
        Tab::Audio,
        Tab::Graphics,
        Tab::Controls,
        Tab::Game,
    ];
}

/// What the player looks at: the shown tab and the selected row.
pub(crate) type Focus = (Tab, usize);

/// What moved the focus between two inputs: a tab, else a row; nothing if
/// neither changed.
pub(crate) fn moved(before: Focus, after: Focus) -> Option<MenuMove> {
    if before.0 != after.0 {
        Some(MenuMove::Tab)
    } else if before.1 != after.1 {
        Some(MenuMove::Step)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum MenuInput {
    Up,
    Down,
    Left,
    Right,
    NextTab,
    PrevTab,
    Enter,
    Delete,
    Back,
    /// A click on a row: selects it and acts as Enter.
    Row(usize),
    /// Selects a row and does nothing else, as a click beside its value does.
    Select(usize),
    /// A click on a tab.
    Tab(Tab),
}

/// What the screen has to do after an input.
#[derive(Debug, PartialEq)]
pub(crate) enum Effect<A, K> {
    SetVolume {
        channel: String,
        value: f32,
    },
    SetDisplay(DisplaySettings),
    SetReduceMotion(bool),
    SetPreset(usize),
    SetGameValue {
        key: String,
        value: String,
    },
    Rebind(A, K),
    SetBindings(Vec<(A, K)>),
    /// Read the next press and hand it to `captured`.
    StartCapture,
    Keep,
    Revert,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowKind {
    Header,
    Value,
    Number,
    GameChoice,
    Action,
    Button,
    PrimaryButton,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub label: String,
    pub value: String,
    pub kind: RowKind,
    /// Why the row has no effect now. Such a row is grey and cannot be changed.
    pub blocked: Option<String>,
}

/// The sizes offered in each mode that has a choice.
#[derive(Default)]
pub(crate) struct DisplayChoices {
    pub fullscreen: Vec<PixelSize>,
    pub windowed: Vec<PixelSize>,
}

/// The choice lists available when opening the screen.
pub(crate) struct MenuChoices<'a> {
    pub channels: &'a [(String, String)],
    pub presets: &'a [String],
    pub preset_values: &'a Presets,
    pub display: DisplayChoices,
    pub game_rows: &'a [GameRow],
    pub graphics_rows: &'a [GameRow],
    pub game_tab_count: usize,
    pub reduce_motion_row: bool,
    /// When the game's rows have an effect.
    pub conditions: &'a ConditionBook,
}

/// The texts of the rows and the note.
pub(crate) struct MenuTexts {
    pub mode: String,
    pub resolution: String,
    pub vsync: String,
    pub reduce_motion: String,
    pub master: String,
    pub preset: String,
    pub reset_all: String,
    pub apply: String,
    pub back: String,
    pub keep: String,
    pub revert: String,
    /// The resolution of a borderless window.
    pub monitor: String,
    pub on: String,
    pub off: String,
    pub windowed: String,
    pub borderless: String,
    pub fullscreen: String,
    /// `{label}` stands for the action that got the other key.
    pub swapped: String,
}

impl Default for MenuTexts {
    fn default() -> Self {
        Self {
            mode: "Mode".into(),
            resolution: "Resolution".into(),
            vsync: "VSync".into(),
            reduce_motion: "Reduce motion".into(),
            master: "Master".into(),
            preset: "Preset".into(),
            reset_all: "Reset all".into(),
            apply: "Apply".into(),
            back: "Back".into(),
            keep: "Keep".into(),
            revert: "Revert".into(),
            monitor: "Monitor".into(),
            on: "on".into(),
            off: "off".into(),
            windowed: "windowed".into(),
            borderless: "borderless".into(),
            fullscreen: "fullscreen".into(),
            swapped: "Swapped with {label}".into(),
        }
    }
}

/// What a row stands for, from which its text and what it does follow.
#[derive(Clone)]
enum Item {
    Mode,
    Resolution,
    VSync,
    ReduceMotion,
    /// An index into the channels.
    Volume(usize),
    Preset,
    GameChoice(usize),
    Header(String),
    /// An index into the binding table's actions.
    Action(usize),
    ResetAll,
    Apply,
    Back,
    Keep,
    Revert,
}

/// The values the screen edits.
#[derive(Clone)]
struct Draft<A, K> {
    display: DisplaySettings,
    reduce_motion: bool,
    /// In the order of the channels.
    volumes: Vec<f32>,
    preset: usize,
    /// The player's own choice for each game row, by its index.
    game_choices: Vec<usize>,
    /// What a change to a governed row took over from its preset. It stands
    /// over the player's own choices until the Preset row moves.
    taken_over: Vec<KeyValue>,
    table: BindingTable<A, K>,
}

pub(crate) struct Menu<A, K> {
    /// Name and label, master first.
    channels: Vec<(String, String)>,
    presets: Vec<String>,
    preset_values: Presets,
    choices: DisplayChoices,
    /// The game's rows and the tab each stands on.
    game_rows: Vec<(Tab, GameRow)>,
    game_tab_count: usize,
    reduce_motion_row: bool,
    /// Only those the offered rows can meet.
    conditions: ConditionBook,
    key_text: fn(&K) -> String,
    texts: MenuTexts,
    /// What the screen shows.
    staged: Draft<A, K>,
    /// What the game has: as opened, or as last applied.
    applied: Draft<A, K>,
    tab: Tab,
    row: usize,
    /// The action waiting for its new key.
    capturing: Option<A>,
    /// While a display change waits to be kept: the selected one of Keep and Revert.
    confirm: Option<usize>,
    /// The display to show again if the applied one is not kept.
    unkept: Option<DisplaySettings>,
    note: Option<String>,
    row_revision: usize,
    #[cfg(test)]
    row_builds: std::sync::atomic::AtomicUsize,
}

impl<A: Copy + Eq, K: Copy + Eq> Menu<A, K> {
    pub(crate) fn open(
        values: &Values,
        table: &BindingTable<A, K>,
        choices: MenuChoices<'_>,
        key_text: fn(&K) -> String,
        texts: MenuTexts,
    ) -> Self {
        let mut channels = choices.channels.to_vec();
        if let Some((_, label)) = channels.first_mut() {
            label.clone_from(&texts.master);
        }
        let game = choices.game_rows.iter().map(|row| (Tab::Game, row.clone()));
        let graphics = choices.graphics_rows.iter();
        let graphics = graphics.map(|row| (Tab::Graphics, row.clone()));
        let game_rows: Vec<_> = game.chain(graphics).collect();
        let draft = Draft {
            display: values.display,
            reduce_motion: values.reduce_motion.unwrap_or(false),
            volumes: channels
                .iter()
                .map(|(name, _)| values.volume(name).unwrap_or(1.0))
                .collect(),
            preset: values.preset,
            game_choices: game_rows
                .iter()
                .map(|(_, row)| row.choice_of(values.game_value(&row.key)))
                .collect(),
            taken_over: Vec::new(),
            table: table.clone(),
        };
        let mut menu = Self {
            channels,
            presets: choices.presets.to_vec(),
            preset_values: choices.preset_values.clone(),
            choices: choices.display,
            game_rows,
            game_tab_count: choices.game_tab_count,
            reduce_motion_row: choices.reduce_motion_row,
            conditions: ConditionBook::default(),
            key_text,
            texts,
            staged: draft.clone(),
            applied: draft,
            tab: Tab::Display,
            row: 0,
            capturing: None,
            confirm: None,
            unkept: None,
            note: None,
            row_revision: 0,
            #[cfg(test)]
            row_builds: Default::default(),
        };
        menu.conditions = choices.conditions.applicable(&menu.offered());
        menu
    }

    pub(crate) fn tab(&self) -> Tab {
        self.tab
    }

    pub(crate) fn focus(&self) -> Focus {
        (self.tab, self.selected())
    }

    /// Whether the shown tab's rows scroll: the lists that can outgrow the window.
    pub(crate) fn scrolls_rows(&self) -> bool {
        match self.tab {
            Tab::Controls | Tab::Game => true,
            Tab::Graphics => self.has_rows(Tab::Graphics),
            Tab::Display | Tab::Audio | Tab::Custom(_) => false,
        }
    }

    fn has_rows(&self, tab: Tab) -> bool {
        self.game_rows.iter().any(|(on, _)| *on == tab)
    }

    /// The items of the game's rows that stand on `tab`.
    fn game_items(&self, tab: Tab) -> impl Iterator<Item = Item> + '_ {
        let rows = self.game_rows.iter().enumerate();
        rows.filter(move |(_, (on, _))| *on == tab)
            .map(|(index, _)| Item::GameChoice(index))
    }

    /// Controls needs a declared action, and Game needs a registered row.
    pub(crate) fn tabs(&self) -> Vec<Tab> {
        Tab::ALL
            .into_iter()
            .filter(|tab| match tab {
                Tab::Controls => !self.staged.table.defs().is_empty(),
                Tab::Game => self.has_rows(Tab::Game),
                _ => true,
            })
            .chain((0..self.game_tab_count).map(Tab::Custom))
            .collect()
    }

    /// An index into `rows()`.
    pub(crate) fn selected(&self) -> usize {
        self.confirm.unwrap_or(self.row)
    }

    pub(crate) fn row_revision(&self) -> usize {
        self.row_revision
    }

    fn rows_changed(&mut self) {
        self.row_revision = self.row_revision.wrapping_add(1);
    }

    /// The tab's rows, or Keep and Revert while a display change waits.
    pub(crate) fn rows(&self) -> Vec<Row> {
        #[cfg(test)]
        self.row_builds
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.items().iter().map(|item| self.draw(item)).collect()
    }

    #[cfg(test)]
    pub(crate) fn row_builds(&self) -> usize {
        self.row_builds.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What the last input has to tell the player.
    pub(crate) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub(crate) fn input(&mut self, input: MenuInput) -> Vec<Effect<A, K>> {
        if self.capturing.is_some() {
            return Vec::new();
        }
        self.note = None;
        if self.confirm.is_some() {
            return self.confirm_input(input);
        }
        match input {
            MenuInput::Up => self.move_selection(false),
            MenuInput::Down => self.move_selection(true),
            MenuInput::Left => return self.change(false),
            MenuInput::Right => return self.change(true),
            MenuInput::NextTab => self.step_tab(true),
            MenuInput::PrevTab => self.step_tab(false),
            MenuInput::Tab(tab) => self.show(tab),
            MenuInput::Enter => return self.enter(),
            MenuInput::Delete => self.reset_selected(),
            MenuInput::Back => return self.back(),
            MenuInput::Row(row) => return self.click(row),
            MenuInput::Select(row) => {
                self.select_row(row);
            }
        }
        Vec::new()
    }

    /// An activation can edit the draft without returning an effect.
    pub(crate) fn activate(&mut self, input: MenuInput) -> (Vec<Effect<A, K>>, bool) {
        let revision = self.row_revision;
        let reduce_motion = self.staged.reduce_motion;
        let effects = self.input(input);
        // The reduce-motion toggle has no activation cue.
        (
            effects,
            revision != self.row_revision && reduce_motion == self.staged.reduce_motion,
        )
    }

    /// The press the capture read, or `None` if it was cancelled.
    pub(crate) fn captured(&mut self, key: Option<K>) -> Vec<Effect<A, K>> {
        if let (Some(action), Some(key)) = (self.capturing.take(), key) {
            self.bind(action, key);
        }
        Vec::new()
    }

    /// The menu was opened on a display nobody has kept yet: `previous` is
    /// what to show if nobody does.
    pub(crate) fn not_kept(&mut self, previous: DisplaySettings) {
        self.unkept = Some(previous);
    }

    /// Whether a display change is waiting to be kept. Safe to call every frame.
    /// When the wait ends without Keep, the screen shows the old display again.
    /// The choice starts on Revert, so two quick Enters after Apply keep
    /// nothing the player may not see.
    pub(crate) fn confirming(&mut self, on: bool) {
        if on {
            self.confirm.get_or_insert(1);
        } else if self.confirm.take().is_some()
            && let Some(display) = self.unkept.take()
        {
            self.staged.display = display;
            self.applied.display = display;
        }
    }

    /// Which setting the row at `index` is; headers and buttons are none.
    pub(crate) fn row_id(&self, index: usize) -> Option<RowId> {
        self.id_of(self.items().get(index)?)
    }

    /// The stored value and the shown text of the choice on the row at
    /// `index`, for a row with choices.
    pub(crate) fn shown_choice_at(&self, index: usize) -> Option<(String, String)> {
        let item = self.items().into_iter().nth(index)?;
        let value = self.stored_value(&item)?;
        Some((value, self.draw(&item).value))
    }

    /// Why the row at `index` cannot be changed now, if it cannot.
    pub(crate) fn blocked_at(&self, index: usize) -> Option<String> {
        let item = self.items().into_iter().nth(index)?;
        self.blocked(&item).map(str::to_owned)
    }

    /// The reason of an unmet condition, judged by what the other row shows,
    /// applied or not.
    fn blocked(&self, item: &Item) -> Option<&str> {
        let Item::GameChoice(index) = item else {
            return None;
        };
        let condition = self.conditions.get(&self.game_rows[*index].1.key)?;
        let shown = self.stored_value(&self.item_of(&condition.row)?)?;
        (!condition.values.contains(&shown)).then_some(condition.reason.as_str())
    }

    /// The item of the setting `row`, on whichever tab it stands.
    fn item_of(&self, row: &RowId) -> Option<Item> {
        let tabs = self.tabs().into_iter();
        let mut items = tabs.flat_map(|tab| self.tab_items(tab));
        items.find(|item| self.id_of(item).as_ref() == Some(row))
    }

    /// Every setting on every tab, with the values it can store.
    pub(crate) fn offered(&self) -> Vec<Offered> {
        let tabs = self.tabs().into_iter();
        let items = tabs.flat_map(|tab| self.tab_items(tab));
        items
            .filter_map(|item| {
                let row = self.id_of(&item)?;
                let values = self.values_of(&item, &row);
                Some(Offered { row, values })
            })
            .collect()
    }

    fn id_of(&self, item: &Item) -> Option<RowId> {
        match item {
            Item::Mode => Some(RowId::Mode),
            Item::Resolution => Some(RowId::Resolution),
            Item::VSync => Some(RowId::VSync),
            Item::ReduceMotion => Some(RowId::ReduceMotion),
            Item::Volume(0) => Some(RowId::Master),
            Item::Volume(channel) => Some(RowId::Volume(self.channels[*channel].0.clone())),
            Item::Preset => Some(RowId::Preset),
            Item::GameChoice(index) => Some(RowId::GameRow(self.game_rows[*index].1.key.clone())),
            Item::Action(index) => {
                let def = &self.staged.table.defs()[*index];
                Some(RowId::Action(def.name.clone()))
            }
            Item::Header(_)
            | Item::ResetAll
            | Item::Apply
            | Item::Back
            | Item::Keep
            | Item::Revert => None,
        }
    }

    fn stored_value(&self, item: &Item) -> Option<String> {
        match item {
            Item::Mode => Some(self.staged.display.mode.to_string()),
            Item::VSync => Some(switch_text(self.staged.display.vsync)),
            Item::ReduceMotion => Some(switch_text(self.staged.reduce_motion)),
            Item::Preset => Some(self.stored_preset(self.staged.preset)),
            Item::GameChoice(index) => {
                let (_, row) = &self.game_rows[*index];
                Some(row.choices[self.shown_choice(*index)].value.clone())
            }
            _ => None,
        }
    }

    fn values_of(&self, item: &Item, row: &RowId) -> Vec<String> {
        match item {
            Item::Preset => (0..self.presets.len())
                .map(|preset| self.stored_preset(preset))
                .collect(),
            Item::GameChoice(index) => {
                let (_, game_row) = &self.game_rows[*index];
                let choices = game_row.choices.iter();
                choices.map(|choice| choice.value.clone()).collect()
            }
            _ => fixed_values(row).unwrap_or_default(),
        }
    }

    /// The preset's label as the file holds it: the screen may name Auto anew.
    fn stored_preset(&self, preset: usize) -> String {
        match preset {
            0 => AUTO.to_owned(),
            _ => self.presets[preset].clone(),
        }
    }

    fn items(&self) -> Vec<Item> {
        if self.confirm.is_some() {
            return vec![Item::Keep, Item::Revert];
        }
        self.tab_items(self.tab)
    }

    fn tab_items(&self, tab: Tab) -> Vec<Item> {
        let mut items = match tab {
            Tab::Display => vec![Item::Mode, Item::Resolution, Item::VSync],
            Tab::Audio => (0..self.channels.len()).map(Item::Volume).collect(),
            Tab::Graphics => std::iter::once(Item::Preset)
                .chain(self.game_items(Tab::Graphics))
                .collect(),
            Tab::Controls => self.control_items(),
            Tab::Game => self.game_items(Tab::Game).collect(),
            Tab::Custom(_) => Vec::new(),
        };
        if tab == Tab::Display && self.reduce_motion_row {
            items.push(Item::ReduceMotion);
        }
        items.extend([Item::Apply, Item::Back]);
        items
    }

    /// The actions under their group's header, then Reset all. The unnamed
    /// group has no header, so it comes first.
    fn control_items(&self) -> Vec<Item> {
        let defs = self.staged.table.defs();
        let mut groups = vec![""];
        for def in defs {
            if !groups.contains(&def.group.as_str()) {
                groups.push(&def.group);
            }
        }
        let mut items = Vec::new();
        for group in groups {
            if !group.is_empty() {
                items.push(Item::Header(group.to_owned()));
            }
            let in_group = (0..defs.len()).filter(|&i| defs[i].group == group);
            items.extend(in_group.map(Item::Action));
        }
        items.push(Item::ResetAll);
        items
    }

    fn draw(&self, item: &Item) -> Row {
        use RowKind::{Action, Button, Header, Number, PrimaryButton, Value};
        let texts = &self.texts;
        let display = self.staged.display;
        let (label, value, kind) = match item {
            Item::Mode => (&texts.mode, self.mode_text().clone(), Value),
            Item::Resolution if display.mode == DisplayMode::Borderless => {
                (&texts.resolution, texts.monitor.clone(), Value)
            }
            Item::Resolution => (&texts.resolution, display.size.to_string(), Number),
            Item::VSync => {
                let switch = if display.vsync { &texts.on } else { &texts.off };
                (&texts.vsync, switch.clone(), Value)
            }
            Item::ReduceMotion => {
                let switch = if self.staged.reduce_motion {
                    &texts.on
                } else {
                    &texts.off
                };
                (&texts.reduce_motion, switch.clone(), Value)
            }
            Item::Volume(channel) => {
                let percent = format!("{:.0}%", self.staged.volumes[*channel] * 100.0);
                (&self.channels[*channel].1, percent, Number)
            }
            Item::Preset => {
                let preset = self.presets[self.staged.preset].clone();
                (&texts.preset, preset, Value)
            }
            Item::GameChoice(index) => {
                let (_, row) = &self.game_rows[*index];
                let choice = &row.choices[self.shown_choice(*index)];
                (&row.label, choice.label.clone(), RowKind::GameChoice)
            }
            Item::Header(group) => (group, String::new(), Header),
            Item::Action(index) => {
                let def = &self.staged.table.defs()[*index];
                let key = self.staged.table.binding(def.action);
                let key = key.map(|key| (self.key_text)(&key)).unwrap_or_default();
                (&def.label, key, Action)
            }
            Item::ResetAll => (&texts.reset_all, String::new(), Button),
            Item::Apply => (&texts.apply, String::new(), PrimaryButton),
            Item::Back => (&texts.back, String::new(), Button),
            Item::Keep => (&texts.keep, String::new(), PrimaryButton),
            Item::Revert => (&texts.revert, String::new(), Button),
        };
        Row {
            label: label.clone(),
            value,
            kind,
            blocked: self.blocked(item).map(str::to_owned),
        }
    }

    fn mode_text(&self) -> &String {
        match self.staged.display.mode {
            DisplayMode::Windowed => &self.texts.windowed,
            DisplayMode::Borderless => &self.texts.borderless,
            DisplayMode::Fullscreen => &self.texts.fullscreen,
        }
    }

    fn selected_item(&self) -> Item {
        self.items().swap_remove(self.selected())
    }

    fn select(&mut self, row: usize) {
        match &mut self.confirm {
            Some(choice) => *choice = row,
            None => self.row = row,
        }
    }

    /// Up or down, wrapping and passing over headers.
    fn move_selection(&mut self, forward: bool) {
        let items = self.items();
        loop {
            self.row = step(self.row, items.len(), forward);
            if !matches!(items[self.row], Item::Header(_)) {
                break;
            }
        }
    }

    /// To the next or previous tab offered, wrapping.
    fn step_tab(&mut self, forward: bool) {
        let tabs = self.tabs();
        let current = tabs
            .iter()
            .position(|&tab| tab == self.tab)
            .expect("the active tab is offered");
        self.show(tabs[step(current, tabs.len(), forward)]);
    }

    /// A tab that is not offered is not shown.
    fn show(&mut self, tab: Tab) {
        if !self.tabs().contains(&tab) {
            return;
        }
        self.tab = tab;
        let items = self.items();
        let first = items
            .iter()
            .position(|item| !matches!(item, Item::Header(_)));
        self.row = first.unwrap_or(0);
    }

    fn click(&mut self, row: usize) -> Vec<Effect<A, K>> {
        if self.select_row(row) {
            self.enter()
        } else {
            Vec::new()
        }
    }

    /// Whether there is such a row to select; a header is none.
    fn select_row(&mut self, row: usize) -> bool {
        match self.items().get(row) {
            None | Some(Item::Header(_)) => false,
            Some(_) => {
                self.select(row);
                true
            }
        }
    }

    /// While confirming, only Keep and Revert can be chosen.
    fn confirm_input(&mut self, input: MenuInput) -> Vec<Effect<A, K>> {
        match input {
            // Keep is drawn above Revert, so Up and Down move between them too.
            MenuInput::Left | MenuInput::Up => self.select(0),
            MenuInput::Right | MenuInput::Down => self.select(1),
            MenuInput::Enter => return self.enter(),
            MenuInput::Row(row) => return self.click(row),
            MenuInput::Select(row) => {
                self.select_row(row);
            }
            MenuInput::Back => return vec![Effect::Revert],
            _ => {}
        }
        Vec::new()
    }

    fn enter(&mut self) -> Vec<Effect<A, K>> {
        match self.selected_item() {
            Item::Action(index) => {
                self.capturing = Some(self.staged.table.defs()[index].action);
                vec![Effect::StartCapture]
            }
            Item::ResetAll => {
                if self
                    .staged
                    .table
                    .defs()
                    .iter()
                    .any(|def| self.staged.table.binding(def.action) != Some(def.default))
                {
                    self.staged.table.reset(None);
                    self.rows_changed();
                }
                Vec::new()
            }
            Item::Apply => self.apply(),
            Item::Back => self.back(),
            Item::Keep => {
                self.unkept = None;
                vec![Effect::Keep]
            }
            Item::Revert => vec![Effect::Revert],
            // Values change with Left and Right.
            _ => Vec::new(),
        }
    }

    /// Left or right on a value. Only a volume takes effect at once.
    fn change(&mut self, forward: bool) -> Vec<Effect<A, K>> {
        let item = self.selected_item();
        if self.blocked(&item).is_some() {
            return Vec::new();
        }
        let changed = match item {
            Item::Mode => {
                let mode = &mut self.staged.display.mode;
                *mode = MODES[step(*mode as usize, MODES.len(), forward)];
                self.offer_size();
                true
            }
            Item::Resolution => {
                let old = self.staged.display.size;
                self.change_resolution(forward);
                old != self.staged.display.size
            }
            Item::VSync => {
                self.staged.display.vsync = !self.staged.display.vsync;
                true
            }
            Item::ReduceMotion => {
                self.staged.reduce_motion = !self.staged.reduce_motion;
                true
            }
            Item::Volume(channel) => return self.change_volume(channel, forward),
            Item::Preset => self.change_preset(forward),
            Item::GameChoice(index) => self.change_game_choice(index, forward),
            _ => false,
        };
        if changed {
            self.rows_changed();
        }
        Vec::new()
    }

    /// Whether the preset moved. Its rows show what it holds at once, so what
    /// was taken over from another preset is dropped.
    fn change_preset(&mut self, forward: bool) -> bool {
        let next = step(self.staged.preset, self.presets.len(), forward);
        let moved = std::mem::replace(&mut self.staged.preset, next) != next;
        if moved {
            self.staged.taken_over.clear();
        }
        moved
    }

    /// The choice a row shows: what the staged preset holds it at, else what
    /// was taken over, else the player's own.
    fn shown_choice(&self, index: usize) -> usize {
        let (_, row) = &self.game_rows[index];
        let held = self.preset_values.value(self.staged.preset, &row.key);
        held.or_else(|| entry_value(&self.staged.taken_over, &row.key))
            .map_or(self.staged.game_choices[index], |value| {
                row.choice_of(Some(value))
            })
    }

    /// Whether the row's choice changed. One the preset governs moves to Custom.
    fn change_game_choice(&mut self, index: usize, forward: bool) -> bool {
        let current = self.shown_choice(index);
        let next = step(current, self.game_rows[index].1.choices.len(), forward);
        if next == current {
            return false;
        }
        let (_, row) = &self.game_rows[index];
        let (key, value) = (row.key.clone(), row.choices[next].value.clone());
        if self.preset_values.value(self.staged.preset, &key).is_some() {
            self.take_over();
        }
        let mut taken = self.staged.taken_over.iter_mut();
        match taken.find(|(known, _)| *known == key) {
            Some(entry) => entry.1 = value,
            None => self.staged.game_choices[index] = next,
        }
        true
    }

    fn row_for(&self, key: &str) -> Option<&GameRow> {
        let mut rows = self.game_rows.iter().map(|(_, row)| row);
        rows.find(|row| row.key == key)
    }

    /// Keeps what the staged preset shows as the player's own, under Custom.
    fn take_over(&mut self) {
        let shown = |key: &str, value: &str| shown_value(self.row_for(key), value);
        let (custom, taken) = self.preset_values.take_over(self.staged.preset, shown);
        self.staged.preset = custom;
        self.staged.taken_over = taken;
    }

    /// The game values to store: all that was taken over, then each of the
    /// player's own that changed. A governed row is its preset's.
    fn values_to_store(&self) -> Vec<KeyValue> {
        let own = self.game_rows.iter().enumerate();
        let changed = own.filter_map(|(index, (_, row))| {
            let held = self.preset_values.value(self.staged.preset, &row.key);
            let taken = entry_value(&self.staged.taken_over, &row.key);
            let choice = self.staged.game_choices[index];
            let changed = choice != self.applied.game_choices[index];
            (held.is_none() && taken.is_none() && changed)
                .then(|| (row.key.clone(), row.choices[choice].value.clone()))
        });
        let taken = self.staged.taken_over.iter().cloned();
        taken.chain(changed).collect()
    }

    /// After an apply, makes the player's own choices what is stored: what was
    /// taken over went out, and a choice under a governed row did not.
    fn settle_game_choices(&mut self) {
        for (index, (_, row)) in self.game_rows.iter().enumerate() {
            if let Some(value) = entry_value(&self.staged.taken_over, &row.key) {
                self.staged.game_choices[index] = row.choice_of(Some(value));
            } else if self
                .preset_values
                .value(self.staged.preset, &row.key)
                .is_some()
            {
                self.staged.game_choices[index] = self.applied.game_choices[index];
            }
        }
        self.staged.taken_over.clear();
    }

    /// The sizes the staged mode offers; borderless has no choice.
    fn sizes(&self) -> &[PixelSize] {
        match self.staged.display.mode {
            DisplayMode::Fullscreen => self.choices.fullscreen.as_slice(),
            DisplayMode::Windowed => self.choices.windowed.as_slice(),
            DisplayMode::Borderless => &[],
        }
    }

    /// After a mode change: a size the new mode does not offer becomes the
    /// nearest one by area (the later in the list on a tie).
    fn offer_size(&mut self) {
        let current = self.staged.display.size;
        let area = |size: PixelSize| u64::from(size.width) * u64::from(size.height);
        let sizes = self.sizes();
        if sizes.contains(&current) {
            return;
        }
        let nearest = sizes
            .iter()
            .rev()
            .min_by_key(|&&size| area(size).abs_diff(area(current)));
        if let Some(&size) = nearest {
            self.staged.display.size = size;
        }
    }

    fn change_resolution(&mut self, forward: bool) {
        let sizes = self.sizes();
        let current = self.staged.display.size;
        let next = match sizes.iter().position(|&size| size == current) {
            Some(at) => step(at, sizes.len(), forward),
            None if forward => 0,
            None => sizes.len().saturating_sub(1),
        };
        if let Some(&size) = sizes.get(next) {
            self.staged.display.size = size;
        }
    }

    fn change_volume(&mut self, channel: usize, forward: bool) -> Vec<Effect<A, K>> {
        let step = if forward { VOLUME_STEP } else { -VOLUME_STEP };
        let old = self.staged.volumes[channel];
        // Whole hundredths, as the file holds them, so a step there and back is no change.
        let value = (((old + step) * 100.0).round() / 100.0).clamp(0.0, 1.0);
        if value == old {
            return Vec::new();
        }
        self.staged.volumes[channel] = value;
        self.rows_changed();
        vec![self.set_volume(channel, value)]
    }

    fn set_volume(&self, channel: usize, value: f32) -> Effect<A, K> {
        Effect::SetVolume {
            channel: self.channels[channel].0.clone(),
            value,
        }
    }

    /// Stages `key` for `action`, and says so if another action gave it up.
    fn bind(&mut self, action: A, key: K) {
        // A reserved key or invalid swap is refused, leaving bindings as they were.
        let old = self.staged.table.binding(action);
        let Ok(other) = self.staged.table.rebind(action, key) else {
            return;
        };
        if old != Some(key) {
            self.rows_changed();
        }
        if let Some(other) = other
            && let Some(def) = self.staged.table.defs().iter().find(|d| d.action == other)
        {
            self.note = Some(self.texts.swapped.replace("{label}", &def.label));
        }
    }

    fn reset_selected(&mut self) {
        if let Item::Action(index) = self.selected_item() {
            let def = &self.staged.table.defs()[index];
            self.bind(def.action, def.default);
        }
    }

    /// Sends what is staged and not yet live. Volumes already are.
    fn apply(&mut self) -> Vec<Effect<A, K>> {
        let mut effects = Vec::new();
        if self.staged.display != self.applied.display {
            self.unkept = Some(self.applied.display);
            effects.push(Effect::SetDisplay(self.staged.display));
        }
        if self.staged.reduce_motion != self.applied.reduce_motion {
            effects.push(Effect::SetReduceMotion(self.staged.reduce_motion));
        }
        if self.staged.preset != self.applied.preset {
            effects.push(Effect::SetPreset(self.staged.preset));
        }
        let values = self.values_to_store().into_iter();
        effects.extend(values.map(|(key, value)| Effect::SetGameValue { key, value }));
        let targets: Vec<_> = self
            .staged
            .table
            .bound()
            .zip(self.applied.table.bound())
            .filter_map(|((def, key), (_, old))| (key != old).then_some((def.action, key)))
            .collect();
        if !targets.is_empty() {
            // Preserve the usual single-rebind messages when they reproduce the
            // draft. With overlapping scopes this order may require an invalid
            // intermediate swap, even though the final draft is valid.
            let mut replay = self.applied.table.clone();
            let replayed = targets
                .iter()
                .all(|&(action, key)| replay.rebind(action, key).is_ok())
                && replay.bound().map(|(_, key)| key).eq(self
                    .staged
                    .table
                    .bound()
                    .map(|(_, key)| key));
            if replayed {
                effects.extend(
                    targets
                        .into_iter()
                        .map(|(action, key)| Effect::Rebind(action, key)),
                );
            } else {
                effects.push(Effect::SetBindings(targets));
            }
        }
        self.settle_game_choices();
        self.applied = self.staged.clone();
        effects
    }

    /// Drops what was not applied. The volumes heard live go back.
    fn back(&mut self) -> Vec<Effect<A, K>> {
        let volumes = self.staged.volumes.iter().zip(&self.applied.volumes);
        let mut effects: Vec<_> = volumes
            .enumerate()
            .filter(|(_, (staged, applied))| staged != applied)
            .map(|(channel, (_, &applied))| self.set_volume(channel, applied))
            .collect();
        effects.push(Effect::Close);
        effects
    }
}

#[cfg(test)]
mod tests;
