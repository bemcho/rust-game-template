//! The settings screen's behaviour: tabs, rows, staged edits and what they ask the game to do.
//! The screen draws `rows()`, feeds `input` and carries out the effects.

use crate::bindings::BindingTable;
use crate::values::{DisplayMode, DisplaySettings, PixelSize, Values};

const VOLUME_STEP: f32 = 0.05;
/// In the order of the enum, which indexes it.
const MODES: [DisplayMode; 3] = [
    DisplayMode::Windowed,
    DisplayMode::Borderless,
    DisplayMode::Fullscreen,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Display,
    Audio,
    Graphics,
    Controls,
}

impl Tab {
    /// In the order of the enum, which indexes it.
    pub(crate) const ALL: [Tab; 4] = [Tab::Display, Tab::Audio, Tab::Graphics, Tab::Controls];

    fn step(self, forward: bool) -> Tab {
        Self::ALL[wrap(self as usize, Self::ALL.len(), forward)]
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
    SetPreset(usize),
    Rebind(A, K),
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
    Action,
    Button,
}

#[derive(Debug)]
pub(crate) struct Row {
    pub label: String,
    pub value: String,
    pub kind: RowKind,
}

/// The sizes offered in each mode that has a choice.
pub(crate) struct DisplayChoices {
    pub fullscreen: Vec<PixelSize>,
    pub windowed: Vec<PixelSize>,
}

/// The texts of the rows and the note.
pub(crate) struct MenuTexts {
    pub mode: String,
    pub resolution: String,
    pub vsync: String,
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
    /// An index into the channels.
    Volume(usize),
    Preset,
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
    /// In the order of the channels.
    volumes: Vec<f32>,
    preset: usize,
    table: BindingTable<A, K>,
}

pub(crate) struct Menu<A, K> {
    /// Name and label, master first.
    channels: Vec<(String, String)>,
    presets: Vec<String>,
    choices: DisplayChoices,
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
}

impl<A: Copy + Eq, K: Copy + Eq> Menu<A, K> {
    pub(crate) fn open(
        values: &Values,
        channel_labels: &[(String, String)],
        presets: &[String],
        table: &BindingTable<A, K>,
        choices: DisplayChoices,
        key_text: fn(&K) -> String,
        texts: MenuTexts,
    ) -> Self {
        let mut channels = channel_labels.to_vec();
        if let Some((_, label)) = channels.first_mut() {
            label.clone_from(&texts.master);
        }
        let draft = Draft {
            display: values.display,
            volumes: channels
                .iter()
                .map(|(name, _)| values.volume(name).unwrap_or(1.0))
                .collect(),
            preset: values.preset,
            table: table.clone(),
        };
        Self {
            channels,
            presets: presets.to_vec(),
            choices,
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
        }
    }

    pub(crate) fn tab(&self) -> Tab {
        self.tab
    }

    /// An index into `rows()`.
    pub(crate) fn selected(&self) -> usize {
        self.confirm.unwrap_or(self.row)
    }

    /// The tab's rows, or Keep and Revert while a display change waits.
    pub(crate) fn rows(&self) -> Vec<Row> {
        self.items().iter().map(|item| self.draw(item)).collect()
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
            MenuInput::NextTab => self.show(self.tab.step(true)),
            MenuInput::PrevTab => self.show(self.tab.step(false)),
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

    /// The press the capture read, or `None` if it was cancelled.
    pub(crate) fn captured(&mut self, key: Option<K>) -> Vec<Effect<A, K>> {
        if let (Some(action), Some(key)) = (self.capturing.take(), key) {
            self.bind(action, key);
        }
        Vec::new()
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

    fn items(&self) -> Vec<Item> {
        if self.confirm.is_some() {
            return vec![Item::Keep, Item::Revert];
        }
        let mut items = match self.tab {
            Tab::Display => vec![Item::Mode, Item::Resolution, Item::VSync],
            Tab::Audio => (0..self.channels.len()).map(Item::Volume).collect(),
            Tab::Graphics => vec![Item::Preset],
            Tab::Controls => self.control_items(),
        };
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
        use RowKind::{Action, Button, Header, Value};
        let texts = &self.texts;
        let display = self.staged.display;
        let (label, value, kind) = match item {
            Item::Mode => (&texts.mode, self.mode_text().clone(), Value),
            Item::Resolution => {
                let size = match display.mode {
                    DisplayMode::Borderless => texts.monitor.clone(),
                    _ => display.size.to_string(),
                };
                (&texts.resolution, size, Value)
            }
            Item::VSync => {
                let switch = if display.vsync { &texts.on } else { &texts.off };
                (&texts.vsync, switch.clone(), Value)
            }
            Item::Volume(channel) => {
                let percent = format!("{:.0}%", self.staged.volumes[*channel] * 100.0);
                (&self.channels[*channel].1, percent, Value)
            }
            Item::Preset => {
                let preset = self.presets[self.staged.preset].clone();
                (&texts.preset, preset, Value)
            }
            Item::Header(group) => (group, String::new(), Header),
            Item::Action(index) => {
                let def = &self.staged.table.defs()[*index];
                let key = self.staged.table.binding(def.action);
                let key = key.map(|key| (self.key_text)(&key)).unwrap_or_default();
                (&def.label, key, Action)
            }
            Item::ResetAll => (&texts.reset_all, String::new(), Button),
            Item::Apply => (&texts.apply, String::new(), Button),
            Item::Back => (&texts.back, String::new(), Button),
            Item::Keep => (&texts.keep, String::new(), Button),
            Item::Revert => (&texts.revert, String::new(), Button),
        };
        Row {
            label: label.clone(),
            value,
            kind,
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
            self.row = wrap(self.row, items.len(), forward);
            if !matches!(items[self.row], Item::Header(_)) {
                break;
            }
        }
    }

    fn show(&mut self, tab: Tab) {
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
            MenuInput::Left => self.select(0),
            MenuInput::Right => self.select(1),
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
                self.staged.table.reset(None);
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
        match self.selected_item() {
            Item::Mode => {
                let mode = &mut self.staged.display.mode;
                *mode = MODES[wrap(*mode as usize, MODES.len(), forward)];
                self.offer_size();
            }
            Item::Resolution => self.change_resolution(forward),
            Item::VSync => self.staged.display.vsync = !self.staged.display.vsync,
            Item::Volume(channel) => return self.change_volume(channel, forward),
            Item::Preset => {
                let preset = &mut self.staged.preset;
                *preset = wrap(*preset, self.presets.len(), forward);
            }
            _ => {}
        }
        Vec::new()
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
            Some(at) => wrap(at, sizes.len(), forward),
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
        // A reserved key is refused, which leaves the binding as it was.
        let Ok(Some(other)) = self.staged.table.rebind(action, key) else {
            return;
        };
        if let Some(def) = self.staged.table.defs().iter().find(|d| d.action == other) {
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
        if self.staged.preset != self.applied.preset {
            effects.push(Effect::SetPreset(self.staged.preset));
        }
        // In declaration order, these rebinds and their swaps end at the staged table.
        for ((def, key), (_, old)) in self.staged.table.bound().zip(self.applied.table.bound()) {
            if key != old {
                effects.push(Effect::Rebind(def.action, key));
            }
        }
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

/// The index one `forward` or back from `at` among `count`, wrapping.
fn wrap(at: usize, count: usize, forward: bool) -> usize {
    let step = if forward { 1 } else { count - 1 };
    (at + step) % count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::ActionDef;

    const JUMP: u8 = 0;
    const CROUCH: u8 = 1;
    const USE: u8 = 2;
    const DRIVE: u8 = 3;
    const BRAKE: u8 = 4;

    fn size(width: u32, height: u32) -> PixelSize {
        PixelSize { width, height }
    }

    /// A driving group is declared between the actions of the unnamed one; `!` is reserved.
    fn table() -> BindingTable<u8, char> {
        let def = |action, label: &str, group: &str, default| ActionDef {
            action,
            name: label.to_lowercase(),
            label: label.into(),
            group: group.into(),
            default,
        };
        let defs = vec![
            def(JUMP, "Jump", "", ' '),
            def(CROUCH, "Crouch", "", 'c'),
            def(DRIVE, "Throttle", "Driving", 'w'),
            def(USE, "Use", "", 'e'),
            def(BRAKE, "Brake", "Driving", 's'),
        ];
        BindingTable::new(defs, vec!['!']).unwrap()
    }

    fn values() -> Values {
        Values {
            display: DisplaySettings::default(),
            volumes: vec![("master".into(), 0.8), ("music".into(), 0.6)],
            preset: 0,
            keys: Vec::new(),
            game: Vec::new(),
            other: Vec::new(),
        }
    }

    fn open_with(values: &Values, table: &BindingTable<u8, char>) -> Menu<u8, char> {
        let channels = [
            ("master".to_owned(), "Master".to_owned()),
            ("music".to_owned(), "Music".to_owned()),
        ];
        let presets = ["Auto".to_owned(), "Low".to_owned(), "High".to_owned()];
        let choices = DisplayChoices {
            fullscreen: vec![size(1280, 720), size(1920, 1080), size(2560, 1440)],
            windowed: vec![size(1280, 720), size(1600, 900)],
        };
        Menu::open(
            values,
            &channels,
            &presets,
            table,
            choices,
            |key| format!("<{key}>"),
            MenuTexts::default(),
        )
    }

    fn open() -> Menu<u8, char> {
        open_with(&values(), &table())
    }

    /// Feeds the inputs and returns every effect they had.
    fn press(menu: &mut Menu<u8, char>, inputs: &[MenuInput]) -> Vec<Effect<u8, char>> {
        inputs.iter().flat_map(|&input| menu.input(input)).collect()
    }

    fn selected_label(menu: &Menu<u8, char>) -> String {
        menu.rows()[menu.selected()].label.clone()
    }

    /// Moves down to the row with this label.
    fn select(menu: &mut Menu<u8, char>, label: &str) {
        for _ in 0..menu.rows().len() {
            if selected_label(menu) == label {
                return;
            }
            menu.input(MenuInput::Down);
        }
        panic!("no row {label}");
    }

    /// Goes to a tab and selects the row with this label.
    fn go(menu: &mut Menu<u8, char>, tab: Tab, label: &str) {
        menu.input(MenuInput::Tab(tab));
        select(menu, label);
    }

    fn value_of(menu: &Menu<u8, char>, label: &str) -> String {
        let row = menu.rows().into_iter().find(|row| row.label == label);
        row.unwrap_or_else(|| panic!("no row {label}")).value
    }

    fn apply(menu: &mut Menu<u8, char>) -> Vec<Effect<u8, char>> {
        select(menu, "Apply");
        menu.input(MenuInput::Enter)
    }

    fn capture(menu: &mut Menu<u8, char>, label: &str, key: char) {
        go(menu, Tab::Controls, label);
        menu.input(MenuInput::Enter);
        menu.captured(Some(key));
    }

    fn volume(channel: &str, value: f32) -> Effect<u8, char> {
        Effect::SetVolume {
            channel: channel.into(),
            value,
        }
    }

    fn rows_as_text(menu: &Menu<u8, char>) -> Vec<(String, String, RowKind)> {
        menu.rows()
            .into_iter()
            .map(|row| (row.label, row.value, row.kind))
            .collect()
    }

    /// Label, value and kind, as a test writes them.
    type Written<'a> = (&'a str, &'a str, RowKind);

    fn expected(rows: &[Written]) -> Vec<(String, String, RowKind)> {
        rows.iter()
            .map(|&(label, value, kind)| (label.into(), value.into(), kind))
            .collect()
    }

    #[test]
    fn each_tab_lists_its_rows_and_ends_with_apply_and_back() {
        use RowKind::{Action, Button, Header, Value};
        let mut menu = open();
        assert_eq!(menu.tab(), Tab::Display);
        assert_eq!(menu.selected(), 0);
        let tabs: [(Tab, &[Written]); 4] = [
            (
                Tab::Display,
                &[
                    ("Mode", "windowed", Value),
                    ("Resolution", "1280x720", Value),
                    ("VSync", "on", Value),
                ],
            ),
            (
                Tab::Audio,
                &[("Master", "80%", Value), ("Music", "60%", Value)],
            ),
            (Tab::Graphics, &[("Preset", "Auto", Value)]),
            // The unnamed group comes first, so none of it sits under a header.
            (
                Tab::Controls,
                &[
                    ("Jump", "< >", Action),
                    ("Crouch", "<c>", Action),
                    ("Use", "<e>", Action),
                    ("Driving", "", Header),
                    ("Throttle", "<w>", Action),
                    ("Brake", "<s>", Action),
                    ("Reset all", "", Button),
                ],
            ),
        ];
        for (tab, rows) in tabs {
            menu.input(MenuInput::Tab(tab));
            let mut rows = expected(rows);
            rows.extend(expected(&[("Apply", "", Button), ("Back", "", Button)]));
            assert_eq!(rows_as_text(&menu), rows, "{tab:?}");
        }
    }

    #[test]
    fn up_and_down_skip_headers_and_wrap() {
        let mut menu = open();
        go(&mut menu, Tab::Controls, "Use");
        menu.input(MenuInput::Down);
        assert_eq!(selected_label(&menu), "Throttle");
        menu.input(MenuInput::Up);
        assert_eq!(selected_label(&menu), "Use");

        go(&mut menu, Tab::Controls, "Jump");
        menu.input(MenuInput::Up);
        assert_eq!(selected_label(&menu), "Back");
        menu.input(MenuInput::Down);
        assert_eq!(selected_label(&menu), "Jump");
    }

    #[test]
    fn tab_keys_cycle_tabs_and_reset_the_row() {
        let mut menu = open();
        for tab in [Tab::Audio, Tab::Graphics, Tab::Controls, Tab::Display] {
            menu.input(MenuInput::Down);
            menu.input(MenuInput::NextTab);
            assert_eq!((menu.tab(), menu.selected()), (tab, 0));
        }
        menu.input(MenuInput::PrevTab);
        assert_eq!(menu.tab(), Tab::Controls);
        menu.input(MenuInput::Down);
        menu.input(MenuInput::Tab(Tab::Audio));
        assert_eq!((menu.tab(), menu.selected()), (Tab::Audio, 0));
    }

    #[test]
    fn a_tab_that_starts_with_a_header_selects_the_row_below_it() {
        let defs = vec![ActionDef {
            action: DRIVE,
            name: "throttle".into(),
            label: "Throttle".into(),
            group: "Driving".into(),
            default: 'w',
        }];
        let mut menu = open_with(&values(), &BindingTable::new(defs, vec![]).unwrap());
        menu.input(MenuInput::Tab(Tab::Controls));
        assert_eq!(menu.selected(), 1);
    }

    #[test]
    fn volume_steps_play_live() {
        let mut menu = open();
        go(&mut menu, Tab::Audio, "Music");
        assert_eq!(menu.input(MenuInput::Right), [volume("music", 0.65)]);
        assert_eq!(value_of(&menu, "Music"), "65%");
        assert_eq!(menu.input(MenuInput::Left), [volume("music", 0.6)]);
    }

    #[test]
    fn volume_stops_at_silent_and_full() {
        let mut values = values();
        values.volumes = vec![("master".into(), 0.98), ("music".into(), 0.02)];
        let mut menu = open_with(&values, &table());
        go(&mut menu, Tab::Audio, "Master");
        assert_eq!(menu.input(MenuInput::Right), [volume("master", 1.0)]);
        assert_eq!(menu.input(MenuInput::Right), []);
        select(&mut menu, "Music");
        assert_eq!(menu.input(MenuInput::Left), [volume("music", 0.0)]);
        assert_eq!(menu.input(MenuInput::Left), []);
    }

    #[test]
    fn back_restores_previewed_volumes_and_closes() {
        let mut menu = open();
        go(&mut menu, Tab::Audio, "Master");
        press(&mut menu, &[MenuInput::Right, MenuInput::Right]);
        assert_eq!(
            menu.input(MenuInput::Back),
            [volume("master", 0.8), Effect::Close]
        );
    }

    #[test]
    fn the_back_button_restores_only_the_volumes_that_ended_elsewhere() {
        let mut menu = open();
        go(&mut menu, Tab::Audio, "Master");
        press(&mut menu, &[MenuInput::Right, MenuInput::Left]);
        select(&mut menu, "Music");
        menu.input(MenuInput::Left);
        select(&mut menu, "Back");
        assert_eq!(
            menu.input(MenuInput::Enter),
            [volume("music", 0.6), Effect::Close]
        );
    }

    #[test]
    fn display_and_preset_are_staged_until_apply() {
        let mut menu = open();
        assert_eq!(apply(&mut menu), []);

        go(&mut menu, Tab::Display, "Mode");
        assert_eq!(press(&mut menu, &[MenuInput::Left]), []);
        assert_eq!(value_of(&menu, "Mode"), "fullscreen");
        select(&mut menu, "Resolution");
        assert_eq!(press(&mut menu, &[MenuInput::Right]), []);
        select(&mut menu, "VSync");
        assert_eq!(press(&mut menu, &[MenuInput::Right]), []);
        go(&mut menu, Tab::Graphics, "Preset");
        assert_eq!(press(&mut menu, &[MenuInput::Left]), []);
        assert_eq!(value_of(&menu, "Preset"), "High");

        let staged = DisplaySettings {
            mode: DisplayMode::Fullscreen,
            size: size(1920, 1080),
            vsync: false,
        };
        assert_eq!(
            apply(&mut menu),
            [Effect::SetDisplay(staged), Effect::SetPreset(2)]
        );
        assert_eq!(apply(&mut menu), []);
    }

    #[test]
    fn apply_sends_only_what_changed() {
        let mut menu = open();
        go(&mut menu, Tab::Graphics, "Preset");
        menu.input(MenuInput::Right);
        assert_eq!(apply(&mut menu), [Effect::SetPreset(1)]);
    }

    #[test]
    fn back_after_apply_restores_nothing_that_was_applied() {
        let mut menu = open();
        go(&mut menu, Tab::Audio, "Master");
        menu.input(MenuInput::Right);
        assert_eq!(apply(&mut menu), []);
        assert_eq!(menu.input(MenuInput::Back), [Effect::Close]);
    }

    #[test]
    fn resolution_cycles_the_choices_of_the_mode() {
        let mut menu = open();
        go(&mut menu, Tab::Display, "Resolution");
        menu.input(MenuInput::Right);
        assert_eq!(value_of(&menu, "Resolution"), "1600x900");
        menu.input(MenuInput::Right);
        assert_eq!(value_of(&menu, "Resolution"), "1280x720");
        menu.input(MenuInput::Left);
        assert_eq!(value_of(&menu, "Resolution"), "1600x900");
    }

    #[test]
    fn a_size_that_is_not_offered_steps_onto_either_end() {
        let mut values = values();
        values.display.size = size(800, 600);
        for (input, landed) in [
            (MenuInput::Right, "1280x720"),
            (MenuInput::Left, "1600x900"),
        ] {
            let mut menu = open_with(&values, &table());
            go(&mut menu, Tab::Display, "Resolution");
            menu.input(input);
            assert_eq!(value_of(&menu, "Resolution"), landed);
        }
    }

    #[test]
    fn a_mode_change_moves_the_size_into_the_new_modes_list() {
        let mut values = values();
        values.display.mode = DisplayMode::Fullscreen;
        values.display.size = size(2560, 1440);
        let mut menu = open_with(&values, &table());
        go(&mut menu, Tab::Display, "Mode");
        // Fullscreen to windowed: 2560x1440 is not offered, 1600x900 is nearest by area.
        menu.input(MenuInput::Right);
        assert_eq!(value_of(&menu, "Resolution"), "1600x900");
        // Through borderless on to fullscreen: 1600x900 is not offered there,
        // and 1280x720 is nearer by area than 1920x1080.
        press(&mut menu, &[MenuInput::Right, MenuInput::Right]);
        assert_eq!(value_of(&menu, "Mode"), "fullscreen");
        assert_eq!(value_of(&menu, "Resolution"), "1280x720");
        // Back to windowed, which offers 1280x720 too: it stays.
        press(&mut menu, &[MenuInput::Left, MenuInput::Left]);
        assert_eq!(value_of(&menu, "Mode"), "windowed");
        assert_eq!(value_of(&menu, "Resolution"), "1280x720");
    }

    #[test]
    fn select_moves_to_a_row_and_does_nothing_else() {
        let mut menu = open();
        menu.input(MenuInput::Tab(Tab::Controls));
        assert_eq!(menu.input(MenuInput::Select(1)), []);
        assert_eq!(selected_label(&menu), "Crouch");
        // The header and a row that is not there.
        assert_eq!(
            press(&mut menu, &[MenuInput::Select(3), MenuInput::Select(99)]),
            []
        );
        assert_eq!(selected_label(&menu), "Crouch");
        // How a click on an action's Reset works: select, then Delete.
        capture(&mut menu, "Jump", 'x');
        press(&mut menu, &[MenuInput::Select(0), MenuInput::Delete]);
        assert_eq!(value_of(&menu, "Jump"), "< >");

        let mut menu = confirming_borderless();
        assert_eq!(menu.input(MenuInput::Select(0)), []);
        assert_eq!(menu.input(MenuInput::Enter), [Effect::Keep]);
    }

    #[test]
    fn borderless_shows_the_monitor_size_as_fixed() {
        let mut menu = open();
        go(&mut menu, Tab::Display, "Mode");
        menu.input(MenuInput::Right);
        assert_eq!(value_of(&menu, "Mode"), "borderless");
        assert_eq!(value_of(&menu, "Resolution"), "Monitor");
        select(&mut menu, "Resolution");
        press(&mut menu, &[MenuInput::Right, MenuInput::Left]);
        assert_eq!(value_of(&menu, "Resolution"), "Monitor");
        let borderless = DisplaySettings {
            mode: DisplayMode::Borderless,
            ..DisplaySettings::default()
        };
        assert_eq!(apply(&mut menu), [Effect::SetDisplay(borderless)]);
    }

    #[test]
    fn enter_on_an_action_starts_a_capture_and_a_key_stages_it() {
        let mut menu = open();
        go(&mut menu, Tab::Controls, "Jump");
        assert_eq!(menu.input(MenuInput::Enter), [Effect::StartCapture]);
        assert_eq!(menu.captured(Some('c')), []);
        assert_eq!(value_of(&menu, "Jump"), "<c>");
        assert_eq!(value_of(&menu, "Crouch"), "< >");
        assert_eq!(menu.note(), Some("Swapped with Crouch"));
        menu.input(MenuInput::Down);
        assert_eq!(menu.note(), None);

        assert_eq!(
            apply(&mut menu),
            [Effect::Rebind(JUMP, 'c'), Effect::Rebind(CROUCH, ' ')]
        );
        assert_eq!(apply(&mut menu), []);
    }

    #[test]
    fn input_is_ignored_while_a_capture_waits() {
        let mut menu = open();
        go(&mut menu, Tab::Controls, "Jump");
        menu.input(MenuInput::Enter);
        let ignored = [
            MenuInput::Down,
            MenuInput::NextTab,
            MenuInput::Enter,
            MenuInput::Row(1),
            MenuInput::Back,
        ];
        assert_eq!(press(&mut menu, &ignored), []);
        assert_eq!((menu.tab(), menu.selected()), (Tab::Controls, 0));
        menu.captured(Some('j'));
        assert_eq!(value_of(&menu, "Jump"), "<j>");
        assert_eq!(menu.note(), None);
    }

    #[test]
    fn a_cancelled_capture_changes_nothing() {
        let mut menu = open();
        go(&mut menu, Tab::Controls, "Jump");
        menu.input(MenuInput::Enter);
        assert_eq!(menu.captured(None), []);
        assert_eq!(value_of(&menu, "Jump"), "< >");
        // A key that arrives after the cancel is not taken either.
        menu.captured(Some('j'));
        assert_eq!(value_of(&menu, "Jump"), "< >");
        assert_eq!(apply(&mut menu), []);
    }

    #[test]
    fn a_reserved_key_is_not_taken() {
        let mut menu = open();
        capture(&mut menu, "Jump", '!');
        assert_eq!(value_of(&menu, "Jump"), "< >");
        assert_eq!(apply(&mut menu), []);
    }

    #[test]
    fn delete_resets_the_selected_action_and_reset_all_resets_every_one() {
        let mut table = table();
        table.rebind(JUMP, 'j').unwrap();
        table.rebind(CROUCH, ' ').unwrap();
        table.rebind(BRAKE, 'b').unwrap();
        let mut menu = open_with(&values(), &table);

        go(&mut menu, Tab::Controls, "Jump");
        assert_eq!(menu.input(MenuInput::Delete), []);
        assert_eq!(value_of(&menu, "Jump"), "< >");
        assert_eq!(value_of(&menu, "Crouch"), "<j>");
        assert_eq!(value_of(&menu, "Brake"), "<b>");
        assert_eq!(menu.note(), Some("Swapped with Crouch"));

        select(&mut menu, "Reset all");
        assert_eq!(menu.input(MenuInput::Enter), []);
        assert_eq!(value_of(&menu, "Crouch"), "<c>");
        assert_eq!(value_of(&menu, "Brake"), "<s>");
        assert_eq!(
            apply(&mut menu),
            [
                Effect::Rebind(JUMP, ' '),
                Effect::Rebind(CROUCH, 'c'),
                Effect::Rebind(BRAKE, 's'),
            ]
        );
    }

    #[test]
    fn apply_rebinds_reproduce_the_staged_table() {
        let original = table();
        let mut menu = open_with(&values(), &original);
        // A chain of swaps, and a key shared across groups.
        capture(&mut menu, "Jump", 'e');
        capture(&mut menu, "Crouch", ' ');
        capture(&mut menu, "Use", 'w');
        capture(&mut menu, "Brake", 'w');
        let staged = rows_as_text(&menu);

        let mut applied = original.clone();
        for effect in apply(&mut menu) {
            let Effect::Rebind(action, key) = effect else {
                panic!("{effect:?}");
            };
            applied.rebind(action, key).unwrap();
        }
        let mut reopened = open_with(&values(), &applied);
        reopened.input(MenuInput::Tab(Tab::Controls));
        assert_eq!(rows_as_text(&reopened), staged);
    }

    #[test]
    fn a_click_selects_the_row_and_acts_as_enter() {
        let mut menu = open();
        menu.input(MenuInput::Tab(Tab::Controls));
        assert_eq!(menu.input(MenuInput::Row(1)), [Effect::StartCapture]);
        assert_eq!(selected_label(&menu), "Crouch");
        menu.captured(None);
        // The header and a row that is not there.
        assert_eq!(
            press(&mut menu, &[MenuInput::Row(3), MenuInput::Row(99)]),
            []
        );
        assert_eq!(selected_label(&menu), "Crouch");

        menu.input(MenuInput::Tab(Tab::Display));
        assert_eq!(menu.input(MenuInput::Row(2)), []);
        assert_eq!(selected_label(&menu), "VSync");
        assert_eq!(menu.input(MenuInput::Row(4)), [Effect::Close]);
    }

    /// A menu waiting to hear whether to keep the borderless mode it applied.
    fn confirming_borderless() -> Menu<u8, char> {
        let mut menu = open();
        go(&mut menu, Tab::Display, "Mode");
        menu.input(MenuInput::Right);
        apply(&mut menu);
        menu.confirming(true);
        menu
    }

    #[test]
    fn confirming_offers_keep_and_revert() {
        let mut menu = confirming_borderless();
        assert_eq!(
            rows_as_text(&menu),
            expected(&[
                ("Keep", "", RowKind::Button),
                ("Revert", "", RowKind::Button),
            ])
        );
        // Revert first, so two quick Enters after Apply keep nothing unseen.
        assert_eq!(menu.selected(), 1);
        assert_eq!(menu.input(MenuInput::Enter), [Effect::Revert]);
        menu.input(MenuInput::Left);
        // The plugin says it again every frame, which must not move the choice.
        menu.confirming(true);
        assert_eq!(menu.input(MenuInput::Enter), [Effect::Keep]);
        menu.input(MenuInput::Right);
        assert_eq!(menu.selected(), 1);
        assert_eq!(menu.input(MenuInput::Back), [Effect::Revert]);
        assert_eq!(menu.input(MenuInput::Row(1)), [Effect::Revert]);
        assert_eq!(menu.input(MenuInput::Row(0)), [Effect::Keep]);
        assert_eq!(
            press(&mut menu, &[MenuInput::NextTab, MenuInput::Row(2)]),
            []
        );
        assert_eq!(menu.tab(), Tab::Display);
    }

    #[test]
    fn a_kept_display_stays_in_the_menu() {
        let mut menu = confirming_borderless();
        press(&mut menu, &[MenuInput::Left, MenuInput::Enter]);
        menu.confirming(false);
        assert_eq!(selected_label(&menu), "Apply");
        assert_eq!(value_of(&menu, "Mode"), "borderless");
        assert_eq!(apply(&mut menu), []);
    }

    #[test]
    fn a_display_not_kept_goes_back_in_the_menu() {
        // Reverted by the player, or by the countdown running out.
        for answer in [Some(MenuInput::Back), None] {
            let mut menu = confirming_borderless();
            if let Some(input) = answer {
                menu.input(input);
            }
            menu.confirming(false);
            assert_eq!(value_of(&menu, "Mode"), "windowed", "{answer:?}");
            assert_eq!(apply(&mut menu), [], "{answer:?}");
        }
    }

    #[test]
    fn not_confirming_before_the_change_is_pending_changes_nothing() {
        let mut menu = open();
        go(&mut menu, Tab::Display, "Mode");
        menu.input(MenuInput::Right);
        apply(&mut menu);
        menu.confirming(false);
        assert_eq!(value_of(&menu, "Mode"), "borderless");
    }

    #[test]
    fn the_texts_can_be_replaced() {
        let texts = MenuTexts {
            master: "All".into(),
            ..MenuTexts::default()
        };
        let channels = [("master".to_owned(), "Master".to_owned())];
        let choices = DisplayChoices {
            fullscreen: Vec::new(),
            windowed: Vec::new(),
        };
        let mut menu: Menu<u8, char> = Menu::open(
            &values(),
            &channels,
            &["Auto".to_owned()],
            &table(),
            choices,
            char::to_string,
            texts,
        );
        menu.input(MenuInput::Tab(Tab::Audio));
        assert_eq!(selected_label(&menu), "All");
    }
}
