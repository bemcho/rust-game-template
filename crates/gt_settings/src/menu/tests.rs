use super::*;
use crate::bindings::{ActionDef, Reservation};
use crate::condition::RowCondition;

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
        extra_scopes: vec![],
        default,
    };
    let defs = vec![
        def(JUMP, "Jump", "", ' '),
        def(CROUCH, "Crouch", "", 'c'),
        def(DRIVE, "Throttle", "Driving", 'w'),
        def(USE, "Use", "", 'e'),
        def(BRAKE, "Brake", "Driving", 's'),
    ];
    BindingTable::new(defs, vec![Reservation::all('!')]).unwrap()
}

fn values() -> Values {
    Values {
        display: DisplaySettings::default(),
        reduce_motion: None,
        volumes: vec![("master".into(), 0.8), ("music".into(), 0.6)],
        preset: 0,
        keys: Vec::new(),
        game: Vec::new(),
        other: Vec::new(),
    }
}

fn open_with(values: &Values, table: &BindingTable<u8, char>) -> Menu<u8, char> {
    open_with_game_rows(values, table, &[])
}

fn open_with_game_rows(
    values: &Values,
    table: &BindingTable<u8, char>,
    rows: &[GameRow],
) -> Menu<u8, char> {
    open_with_rows(values, table, rows, &[])
}

fn open_with_rows(
    values: &Values,
    table: &BindingTable<u8, char>,
    game_rows: &[GameRow],
    graphics_rows: &[GameRow],
) -> Menu<u8, char> {
    let labels = strings(&["Auto", "Low", "High"]);
    let choices = MenuRows {
        game_rows,
        graphics_rows,
        presets: &labels,
        preset_values: &Presets::default(),
        conditions: &ConditionBook::default(),
    };
    open_menu(values, table, choices)
}

/// What a test varies of the choices the menu is opened with.
struct MenuRows<'a> {
    game_rows: &'a [GameRow],
    graphics_rows: &'a [GameRow],
    presets: &'a [String],
    preset_values: &'a Presets,
    conditions: &'a ConditionBook,
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|&item| item.into()).collect()
}

fn open_menu(
    values: &Values,
    table: &BindingTable<u8, char>,
    rows: MenuRows<'_>,
) -> Menu<u8, char> {
    let channels = [
        ("master".to_owned(), "Master".to_owned()),
        ("music".to_owned(), "Music".to_owned()),
    ];
    let choices = DisplayChoices {
        fullscreen: vec![size(1280, 720), size(1920, 1080), size(2560, 1440)],
        windowed: vec![size(1280, 720), size(1600, 900)],
    };
    Menu::open(
        values,
        table,
        MenuChoices {
            reduce_motion_row: false,
            conditions: rows.conditions,
            channels: &channels,
            presets: rows.presets,
            preset_values: rows.preset_values,
            display: choices,
            game_rows: rows.game_rows,
            graphics_rows: rows.graphics_rows,
            game_tab_count: 0,
        },
        |key| format!("<{key}>"),
        MenuTexts::default(),
    )
}

fn two_game_rows() -> [GameRow; 2] {
    let row = |key: &str, label: &str, choices: [(&str, &str); 2]| GameRow {
        key: key.into(),
        label: label.into(),
        choices: choices
            .into_iter()
            .map(|(value, label)| GameChoice {
                value: value.into(),
                label: label.into(),
            })
            .collect(),
        default: choices[0].0.into(),
    };
    [
        row(
            "mode",
            "News sources",
            [("world", "World"), ("europe", "Europe")],
        ),
        row("reports", "Reports", [("on", "On"), ("off", "Off")]),
    ]
}

// Expected RED: Menu has no Game tab, game draft, or SetGameValue effect.
#[test]
fn game_rows_draft_keeps_only_applied_choices() {
    let rows = two_game_rows();
    let mut saved = values();
    saved.game.push(("mode".into(), "unrecognized".into()));
    let mut menu = open_with_game_rows(&saved, &table(), &rows);
    go(&mut menu, Tab::Game, "News sources");
    assert_eq!(
        menu.rows()
            .into_iter()
            .map(|row| row.label)
            .collect::<Vec<_>>(),
        ["News sources", "Reports", "Apply", "Back"]
    );
    assert_eq!(value_of(&menu, "News sources"), "World");
    assert!(apply(&mut menu).is_empty());
    select(&mut menu, "News sources");
    assert!(menu.input(MenuInput::Right).is_empty());
    select(&mut menu, "Back");
    assert_eq!(menu.input(MenuInput::Enter), [Effect::Close]);

    let mut menu = open_with_game_rows(&saved, &table(), &rows);
    go(&mut menu, Tab::Game, "News sources");
    assert_eq!(value_of(&menu, "News sources"), "World");
    assert!(menu.input(MenuInput::Right).is_empty());
    select(&mut menu, "Reports");
    assert!(menu.input(MenuInput::Right).is_empty());
    assert_eq!(
        apply(&mut menu),
        [
            Effect::SetGameValue {
                key: "mode".into(),
                value: "europe".into(),
            },
            Effect::SetGameValue {
                key: "reports".into(),
                value: "off".into(),
            },
        ]
    );
    assert!(apply(&mut menu).is_empty());
}

fn labels(menu: &Menu<u8, char>) -> Vec<String> {
    menu.rows().into_iter().map(|row| row.label).collect()
}

#[test]
fn graphics_rows_stand_under_preset_before_apply_and_back() {
    let mut menu = open_with_rows(&values(), &table(), &[], &two_game_rows());
    menu.input(MenuInput::Tab(Tab::Graphics));
    assert_eq!(
        labels(&menu),
        ["Preset", "News sources", "Reports", "Apply", "Back"]
    );
}

#[test]
fn graphics_rows_do_not_bring_a_game_tab() {
    let menu = open_with_rows(&values(), &table(), &[], &two_game_rows());
    assert!(!menu.tabs().contains(&Tab::Game));
}

#[test]
fn each_row_stays_on_its_own_tab() {
    let [mode, reports] = two_game_rows();
    let mut menu = open_with_rows(&values(), &table(), &[mode], &[reports]);
    menu.input(MenuInput::Tab(Tab::Graphics));
    assert_eq!(labels(&menu), ["Preset", "Reports", "Apply", "Back"]);
    menu.input(MenuInput::Tab(Tab::Game));
    assert_eq!(labels(&menu), ["News sources", "Apply", "Back"]);
}

#[test]
fn an_applied_graphics_row_sends_its_value() {
    let mut menu = open_with_rows(&values(), &table(), &[], &two_game_rows());
    go(&mut menu, Tab::Graphics, "Reports");
    assert!(menu.input(MenuInput::Right).is_empty());
    assert_eq!(
        apply(&mut menu),
        [Effect::SetGameValue {
            key: "reports".into(),
            value: "off".into(),
        }]
    );
}

#[test]
fn only_the_tabs_with_long_lists_scroll() {
    let scrolls = |menu: &mut Menu<u8, char>, tab| {
        menu.input(MenuInput::Tab(tab));
        menu.scrolls_rows()
    };
    let mut without = open();
    assert!(!scrolls(&mut without, Tab::Display));
    assert!(!scrolls(&mut without, Tab::Graphics));
    assert!(scrolls(&mut without, Tab::Controls));
    let mut with = open_with_rows(&values(), &table(), &[], &two_game_rows());
    assert!(scrolls(&mut with, Tab::Graphics));
}

const LOW: usize = 1;
const HIGH: usize = 2;
const CUSTOM_PRESET: usize = 3;

/// Low holds both rows of `two_game_rows`, at Europe and Off; High holds only
/// the first, at Europe.
fn preset_values() -> Presets {
    let declared = |label: &str, values: &[(&str, &str)]| {
        let values = values.iter();
        let values = values.map(|&(key, value)| (key.to_owned(), value.to_owned()));
        (label.to_owned(), values.collect())
    };
    Presets::new(
        &strings(&["Auto", "Low", "High"]),
        &[
            declared("Low", &[("mode", "europe"), ("reports", "off")]),
            declared("High", &[("mode", "europe")]),
        ],
    )
    .expect("declared well")
}

/// `two_game_rows` on the Graphics tab, at `preset`, with these saved values.
fn open_at_preset(preset: usize, saved: &[(&str, &str)]) -> Menu<u8, char> {
    open_with_preset_values(preset_values(), preset, saved)
}

fn open_with_preset_values(
    preset_values: Presets,
    preset: usize,
    saved: &[(&str, &str)],
) -> Menu<u8, char> {
    let mut values = values();
    values.preset = preset;
    let saved = saved.iter();
    values.game = saved
        .map(|&(key, value)| (key.into(), value.into()))
        .collect();
    let labels = strings(&["Auto", "Low", "High", "Custom"]);
    let rows = MenuRows {
        game_rows: &[],
        graphics_rows: &two_game_rows(),
        presets: &labels,
        preset_values: &preset_values,
        conditions: &ConditionBook::default(),
    };
    let mut menu = open_menu(&values, &table(), rows);
    menu.input(MenuInput::Tab(Tab::Graphics));
    menu
}

/// The Preset row and both game rows, as shown.
fn shown(menu: &Menu<u8, char>) -> [String; 3] {
    ["Preset", "News sources", "Reports"].map(|label| value_of(menu, label))
}

fn turn(menu: &mut Menu<u8, char>, label: &str, direction: MenuInput) {
    select(menu, label);
    assert!(menu.input(direction).is_empty());
}

fn game_value(key: &str, value: &str) -> Effect<u8, char> {
    Effect::SetGameValue {
        key: key.into(),
        value: value.into(),
    }
}

#[test]
fn a_governed_row_shows_the_presets_value_over_the_saved_one() {
    let menu = open_at_preset(LOW, &[("mode", "world"), ("reports", "on")]);
    assert_eq!(shown(&menu), ["Low", "Europe", "Off"]);
}

#[test]
fn a_row_the_preset_does_not_govern_keeps_the_preset_when_changed() {
    let mut menu = open_at_preset(HIGH, &[("reports", "off")]);
    assert_eq!(shown(&menu), ["High", "Europe", "Off"]);
    turn(&mut menu, "Reports", MenuInput::Right);
    assert_eq!(shown(&menu), ["High", "Europe", "On"]);
    assert_eq!(apply(&mut menu), [game_value("reports", "on")]);
}

#[test]
fn custom_shows_the_saved_values() {
    let menu = open_at_preset(CUSTOM_PRESET, &[("mode", "europe"), ("reports", "off")]);
    assert_eq!(shown(&menu), ["Custom", "Europe", "Off"]);
}

#[test]
fn custom_shows_the_default_for_a_missing_or_unknown_value() {
    let menu = open_at_preset(CUSTOM_PRESET, &[("mode", "retired")]);
    assert_eq!(shown(&menu), ["Custom", "World", "On"]);
}

#[test]
fn a_changed_governed_row_moves_to_custom_with_the_presets_values() {
    let mut menu = open_at_preset(LOW, &[("reports", "on")]);
    turn(&mut menu, "News sources", MenuInput::Right);
    assert_eq!(shown(&menu), ["Custom", "World", "Off"]);
    assert_eq!(
        apply(&mut menu),
        [
            Effect::SetPreset(CUSTOM_PRESET),
            game_value("mode", "world"),
            game_value("reports", "off"),
        ]
    );
    assert!(apply(&mut menu).is_empty());
}

#[test]
fn a_governed_row_turned_back_stays_custom_and_is_stored() {
    let mut menu = open_at_preset(LOW, &[]);
    turn(&mut menu, "News sources", MenuInput::Right);
    turn(&mut menu, "News sources", MenuInput::Right);
    assert_eq!(shown(&menu), ["Custom", "Europe", "Off"]);
    assert_eq!(
        apply(&mut menu),
        [
            Effect::SetPreset(CUSTOM_PRESET),
            game_value("mode", "europe"),
            game_value("reports", "off"),
        ]
    );
}

#[test]
fn moving_the_preset_row_shows_its_values_at_once() {
    let mut menu = open_at_preset(0, &[]);
    assert_eq!(shown(&menu), ["Auto", "World", "On"]);
    turn(&mut menu, "Preset", MenuInput::Right);
    assert_eq!(shown(&menu), ["Low", "Europe", "Off"]);
}

#[test]
fn moving_the_preset_row_to_custom_shows_the_saved_values() {
    let mut menu = open_at_preset(HIGH, &[("mode", "world"), ("reports", "off")]);
    turn(&mut menu, "Preset", MenuInput::Right);
    assert_eq!(shown(&menu), ["Custom", "World", "Off"]);
    assert_eq!(apply(&mut menu), [Effect::SetPreset(CUSTOM_PRESET)]);
}

#[test]
fn moving_the_preset_row_drops_what_was_taken_over() {
    let mut menu = open_at_preset(LOW, &[("mode", "world"), ("reports", "on")]);
    turn(&mut menu, "Reports", MenuInput::Right);
    assert_eq!(shown(&menu), ["Custom", "Europe", "On"]);
    turn(&mut menu, "Preset", MenuInput::Left);
    turn(&mut menu, "Preset", MenuInput::Right);
    assert_eq!(shown(&menu), ["Custom", "World", "On"]);
}

#[test]
fn a_choice_a_preset_hides_at_apply_is_not_stored() {
    let mut menu = open_at_preset(0, &[]);
    turn(&mut menu, "Reports", MenuInput::Right);
    turn(&mut menu, "Preset", MenuInput::Right);
    assert_eq!(apply(&mut menu), [Effect::SetPreset(LOW)]);
    turn(&mut menu, "Preset", MenuInput::Left);
    assert_eq!(shown(&menu), ["Auto", "World", "On"]);
}

#[test]
fn back_sends_nothing_of_a_take_over() {
    let mut menu = open_at_preset(LOW, &[]);
    turn(&mut menu, "News sources", MenuInput::Right);
    assert_eq!(menu.input(MenuInput::Back), [Effect::Close]);
}

/// Low holds the first row at a value it does not offer.
fn low_at_mars() -> Presets {
    let values = vec![("mode".to_owned(), "mars".to_owned())];
    Presets::new(&strings(&["Auto", "Low"]), &[("Low".into(), values)]).expect("declared well")
}

#[test]
fn a_preset_value_that_is_no_choice_shows_the_rows_default() {
    let menu = open_with_preset_values(low_at_mars(), LOW, &[("mode", "europe")]);
    assert_eq!(value_of(&menu, "News sources"), "World");
}

#[test]
fn a_preset_problem_names_the_preset_key_and_value() {
    let rows = two_game_rows();
    let row_for = |key: &str| rows.iter().find(|row| row.key == key);
    let problems = preset_problems(&low_at_mars(), &strings(&["Auto", "Low"]), row_for);
    assert_eq!(problems.len(), 1, "{problems:?}");
    for part in ["Low", "game.mode", "mars", "not one of its row's choices"] {
        assert!(problems[0].contains(part), "{part} in {problems:?}");
    }
}

#[test]
fn a_preset_key_without_a_row_is_a_problem() {
    let problems = preset_problems(&low_at_mars(), &strings(&["Auto", "Low"]), |_| None);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("no row"), "{problems:?}");
}

#[test]
fn values_their_rows_offer_are_no_problem() {
    let rows = two_game_rows();
    let row_for = |key: &str| rows.iter().find(|row| row.key == key);
    let labels = strings(&["Auto", "Low", "High", "Custom"]);
    assert!(preset_problems(&preset_values(), &labels, row_for).is_empty());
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
    use RowKind::{Action, Button, Header, Number, PrimaryButton, Value};
    let mut menu = open();
    assert_eq!(menu.tab(), Tab::Display);
    assert_eq!(menu.selected(), 0);
    let tabs: [(Tab, &[Written]); 4] = [
        (
            Tab::Display,
            &[
                ("Mode", "windowed", Value),
                ("Resolution", "1280x720", Number),
                ("VSync", "on", Value),
            ],
        ),
        (
            Tab::Audio,
            &[("Master", "80%", Number), ("Music", "60%", Number)],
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
        rows.extend(expected(&[
            ("Apply", "", PrimaryButton),
            ("Back", "", Button),
        ]));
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

/// What an input moved: the focus before it and after it.
fn moved_by(menu: &mut Menu<u8, char>, input: MenuInput) -> Option<MenuMove> {
    let before = menu.focus();
    menu.input(input);
    moved(before, menu.focus())
}

#[test]
fn a_tab_or_a_row_moves_the_focus_and_a_changed_value_does_not() {
    let mut menu = open();
    assert_eq!(moved_by(&mut menu, MenuInput::Down), Some(MenuMove::Step));
    assert_eq!(moved_by(&mut menu, MenuInput::Right), None);
    assert_eq!(moved_by(&mut menu, MenuInput::Delete), None);
    assert_eq!(moved_by(&mut menu, MenuInput::Select(1)), None);
    assert_eq!(
        moved_by(&mut menu, MenuInput::Select(2)),
        Some(MenuMove::Step)
    );
    assert_eq!(moved_by(&mut menu, MenuInput::NextTab), Some(MenuMove::Tab));
    assert_eq!(moved_by(&mut menu, MenuInput::Tab(Tab::Audio)), None);
    assert_eq!(
        moved_by(&mut menu, MenuInput::Tab(Tab::Graphics)),
        Some(MenuMove::Tab)
    );
    // A tab that is not offered is not shown.
    let mut bare = open_with(
        &values(),
        &BindingTable::new(vec![], vec![Reservation::all('!')]).unwrap(),
    );
    assert_eq!(moved_by(&mut bare, MenuInput::Tab(Tab::Controls)), None);
}

#[test]
fn keep_and_revert_move_between_them_without_wrapping() {
    let mut menu = open();
    menu.confirming(true);
    // Revert is selected first.
    assert_eq!(menu.focus(), (Tab::Display, 1));
    assert_eq!(moved_by(&mut menu, MenuInput::Up), Some(MenuMove::Step));
    assert_eq!(moved_by(&mut menu, MenuInput::Up), None);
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
fn without_actions_there_is_no_controls_tab() {
    let no_actions = BindingTable::new(vec![], vec![Reservation::all('!')]).unwrap();
    let mut menu = open_with(&values(), &no_actions);
    assert_eq!(menu.tabs(), [Tab::Display, Tab::Audio, Tab::Graphics]);

    menu.input(MenuInput::Tab(Tab::Graphics));
    menu.input(MenuInput::NextTab);
    assert_eq!(menu.tab(), Tab::Display);
    menu.input(MenuInput::PrevTab);
    assert_eq!(menu.tab(), Tab::Graphics);

    menu.input(MenuInput::Tab(Tab::Controls));
    assert_eq!(menu.tab(), Tab::Graphics);
}

#[test]
fn a_tab_that_starts_with_a_header_selects_the_row_below_it() {
    let defs = vec![ActionDef {
        action: DRIVE,
        name: "throttle".into(),
        label: "Throttle".into(),
        group: "Driving".into(),
        extra_scopes: vec![],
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

fn scoped_menu_table() -> BindingTable<u8, char> {
    let def = |action, label: &str, group: &str, default| ActionDef {
        action,
        name: label.to_lowercase(),
        label: label.into(),
        group: group.into(),
        extra_scopes: vec![],
        default,
    };
    let mut use_action = def(USE, "Use", "On foot", 'e');
    use_action.extra_scopes.push("Driving".into());
    BindingTable::new(
        vec![
            use_action,
            def(JUMP, "Jump", "On foot", 'w'),
            def(DRIVE, "Throttle", "Driving", 'w'),
            def(BRAKE, "Brake", "Driving", '2'),
        ],
        vec![crate::bindings::Reservation {
            key: '2',
            except: vec![BRAKE],
        }],
    )
    .unwrap()
}

#[test]
fn staged_rebinds_obey_scopes_and_reservation_exemptions() {
    let original = scoped_menu_table();
    let mut menu = open_with(&values(), &original);
    capture(&mut menu, "Use", 'w');
    assert_eq!(value_of(&menu, "Use"), "<e>");
    capture(&mut menu, "Jump", 'e');
    assert_eq!(value_of(&menu, "Jump"), "<w>");
    capture(&mut menu, "Use", '2');
    assert_eq!(value_of(&menu, "Use"), "<e>");
    capture(&mut menu, "Brake", 'e');
    assert_eq!(value_of(&menu, "Brake"), "<2>");
    assert_eq!(apply(&mut menu), []);
    capture(&mut menu, "Throttle", 'd');
    capture(&mut menu, "Use", 'w');
    assert_eq!(menu.note(), Some("Swapped with Jump"));
    assert_eq!(value_of(&menu, "Jump"), "<e>");
    capture(&mut menu, "Jump", 'w');
    assert_eq!(menu.note(), Some("Swapped with Use"));
    assert_eq!(value_of(&menu, "Use"), "<e>");
    capture(&mut menu, "Brake", 'b');
    menu.input(MenuInput::Delete);
    assert_eq!(value_of(&menu, "Brake"), "<2>");
}

#[test]
fn staged_apply_handles_targets_that_cannot_be_replayed_in_declaration_order() {
    let original = scoped_menu_table();
    let mut menu = open_with(&values(), &original);
    capture(&mut menu, "Jump", 'j');
    capture(&mut menu, "Throttle", 'd');
    capture(&mut menu, "Use", 'w');
    let staged = rows_as_text(&menu);
    let mut applied = original.clone();
    let effects = apply(&mut menu);
    assert_eq!(
        effects,
        [Effect::SetBindings(vec![
            (USE, 'w'),
            (JUMP, 'j'),
            (DRIVE, 'd')
        ])]
    );
    let Effect::SetBindings(targets) = &effects[0] else {
        panic!("expected atomic apply")
    };
    applied.set_bindings(targets).unwrap();
    let mut reopened = open_with(&values(), &applied);
    reopened.input(MenuInput::Tab(Tab::Controls));
    assert_eq!(rows_as_text(&reopened), staged);
    // Reset all is also allowed when individual swaps would be unsafe.
    select(&mut menu, "Reset all");
    menu.input(MenuInput::Enter);
    for effect in apply(&mut menu) {
        match effect {
            Effect::Rebind(action, key) => {
                applied.rebind(action, key).unwrap();
            }
            Effect::SetBindings(targets) => applied.set_bindings(&targets).unwrap(),
            _ => panic!("{effect:?}"),
        }
    }
    assert_eq!(
        applied.bound().map(|(_, key)| key).collect::<Vec<_>>(),
        ['e', 'w', 'w', '2']
    );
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
            ("Keep", "", RowKind::PrimaryButton),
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
fn up_and_down_move_between_keep_and_revert() {
    // As they are drawn: Keep above Revert.
    let mut menu = confirming_borderless();
    menu.input(MenuInput::Up);
    assert_eq!(selected_label(&menu), "Keep");
    menu.input(MenuInput::Up);
    assert_eq!(selected_label(&menu), "Keep");
    menu.input(MenuInput::Down);
    assert_eq!(selected_label(&menu), "Revert");
    menu.input(MenuInput::Down);
    assert_eq!(selected_label(&menu), "Revert");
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
fn a_menu_opened_on_an_unkept_display_shows_the_previous_one_after_the_wait() {
    let mut values = values();
    values.display.mode = DisplayMode::Borderless;
    let mut menu = open_with(&values, &table());
    menu.not_kept(DisplaySettings::default());
    menu.confirming(true);
    menu.confirming(false);
    assert_eq!(value_of(&menu, "Mode"), "windowed");
    assert_eq!(apply(&mut menu), []);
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
        &table(),
        MenuChoices {
            reduce_motion_row: false,
            conditions: &ConditionBook::default(),
            channels: &channels,
            presets: &["Auto".to_owned()],
            preset_values: &Presets::default(),
            display: choices,
            game_rows: &[],
            graphics_rows: &[],
            game_tab_count: 0,
        },
        char::to_string,
        texts,
    );
    menu.input(MenuInput::Tab(Tab::Audio));
    assert_eq!(selected_label(&menu), "All");
}

#[test]
fn game_tab_focus_stays_on_apply_and_back() {
    let mut menu = open();
    menu.game_tab_count = 1;
    menu.input(MenuInput::PrevTab);
    assert_eq!(menu.focus(), (Tab::Custom(0), 0));
    assert_eq!(
        rows_as_text(&menu),
        expected(&[
            ("Apply", "", RowKind::PrimaryButton),
            ("Back", "", RowKind::Button),
        ])
    );
    menu.input(MenuInput::Down);
    assert_eq!(menu.selected(), 1);
    menu.input(MenuInput::Up);
    assert_eq!(menu.selected(), 0);
    menu.input(MenuInput::NextTab);
    assert_eq!(menu.tab(), Tab::Display);
}

#[test]
fn a_row_says_which_setting_it_is_and_buttons_are_none() {
    let mut menu = open_with_rows(&values(), &table(), &[], &two_game_rows());
    menu.input(MenuInput::Tab(Tab::Audio));
    let ids: Vec<_> = (0..4).map(|row| menu.row_id(row)).collect();
    let music = RowId::Volume("music".into());
    assert_eq!(ids, [Some(RowId::Master), Some(music), None, None]);
    menu.input(MenuInput::Tab(Tab::Controls));
    assert_eq!(menu.row_id(0), Some(RowId::Action("jump".into())));
}

#[test]
fn a_renamed_auto_preset_is_still_stored_as_auto() {
    let presets = strings(&["Automatic", "Low"]);
    let rows = MenuRows {
        game_rows: &[],
        graphics_rows: &[],
        presets: &presets,
        preset_values: &Presets::default(),
        conditions: &ConditionBook::default(),
    };
    let mut menu = open_menu(&values(), &table(), rows);
    menu.input(MenuInput::Tab(Tab::Graphics));
    let shown = Some(("Auto".to_owned(), "Automatic".to_owned()));
    assert_eq!(menu.shown_choice_at(0), shown);
}

const ONLY_LIGHT_OFF: &str = "Only with Golden light off";

/// Golden light (On by default), Sun shadows and Haze.
fn light_rows() -> [GameRow; 3] {
    let row = |key: &str, label: &str, choices: [(&str, &str); 2]| GameRow {
        key: key.into(),
        label: label.into(),
        choices: choices
            .into_iter()
            .map(|(value, label)| GameChoice {
                value: value.into(),
                label: label.into(),
            })
            .collect(),
        default: choices[0].0.into(),
    };
    [
        row("light", "Golden light", [("on", "On"), ("off", "Off")]),
        row("shadows", "Sun shadows", [("low", "Low"), ("high", "High")]),
        row("haze", "Haze", [("thin", "Thin"), ("thick", "Thick")]),
    ]
}

/// Each of `keys` can be changed only while `row` shows `value`.
fn only_when(keys: &[&str], row: &RowId, value: &str) -> ConditionBook {
    let mut book = ConditionBook::default();
    for key in keys {
        let condition = RowCondition {
            row: row.clone(),
            values: vec![value.into()],
            reason: ONLY_LIGHT_OFF.into(),
        };
        book.add(key, condition).expect("a good condition");
    }
    book
}

fn shadows_need_light_off() -> ConditionBook {
    only_when(&["shadows"], &RowId::GameRow("light".into()), "off")
}

/// The Game tab of `light_rows`, under these conditions.
fn lit_menu(values: &Values, conditions: &ConditionBook) -> Menu<u8, char> {
    let labels = strings(&["Auto", "Low", "High"]);
    let rows = MenuRows {
        game_rows: &light_rows(),
        graphics_rows: &[],
        presets: &labels,
        preset_values: &Presets::default(),
        conditions,
    };
    let mut menu = open_menu(values, &table(), rows);
    menu.input(MenuInput::Tab(Tab::Game));
    menu
}

fn stored(game: &[(&str, &str)]) -> Values {
    let mut values = values();
    values.game = game
        .iter()
        .map(|&(key, value)| (key.into(), value.into()))
        .collect();
    values
}

fn reason_of(menu: &Menu<u8, char>, label: &str) -> Option<String> {
    let row = menu.rows().into_iter().find(|row| row.label == label);
    row.unwrap_or_else(|| panic!("no row {label}")).blocked
}

#[test]
fn only_the_row_with_an_unmet_condition_has_a_reason() {
    let menu = lit_menu(&values(), &shadows_need_light_off());
    let reasons = ["Golden light", "Sun shadows", "Haze", "Apply"].map(|row| reason_of(&menu, row));
    assert_eq!(reasons, [None, Some(ONLY_LIGHT_OFF.into()), None, None]);
}

#[test]
fn first_middle_and_last_grey_rows_take_the_cursor_and_no_change() {
    let book = only_when(&["light", "shadows", "haze"], &RowId::VSync, "off");
    let mut menu = lit_menu(&values(), &book);
    for (label, value) in [
        ("Golden light", "On"),
        ("Sun shadows", "Low"),
        ("Haze", "Thin"),
    ] {
        select(&mut menu, label);
        let inputs = [
            MenuInput::Left,
            MenuInput::Right,
            MenuInput::Enter,
            MenuInput::Delete,
        ];
        assert_eq!(press(&mut menu, &inputs), [], "{label}");
        let revision = menu.row_revision();
        menu.input(MenuInput::Row(menu.selected()));
        menu.input(MenuInput::Right);
        assert_eq!(menu.row_revision(), revision, "{label}");
        assert_eq!(value_of(&menu, label), value);
    }
    go(&mut menu, Tab::Display, "VSync");
    menu.input(MenuInput::Right);
    go(&mut menu, Tab::Game, "Haze");
    menu.input(MenuInput::Right);
    assert_eq!(value_of(&menu, "Haze"), "Thick");
    assert_eq!(reason_of(&menu, "Golden light"), None);
}

#[test]
fn the_other_rows_shown_value_decides_before_it_is_applied() {
    let mut menu = lit_menu(&stored(&[("shadows", "high")]), &shadows_need_light_off());
    select(&mut menu, "Golden light");
    menu.input(MenuInput::Right);
    assert_eq!(reason_of(&menu, "Sun shadows"), None);
    assert_eq!(value_of(&menu, "Sun shadows"), "High");
    menu.input(MenuInput::Left);
    assert!(reason_of(&menu, "Sun shadows").is_some());
    assert_eq!(value_of(&menu, "Sun shadows"), "High");
}

#[test]
fn an_unknown_stored_value_counts_as_the_default() {
    let book = shadows_need_light_off();
    let nonsense = lit_menu(&stored(&[("light", "banana")]), &book);
    assert!(reason_of(&nonsense, "Sun shadows").is_some());
    let off = lit_menu(&stored(&[("light", "off")]), &book);
    assert_eq!(reason_of(&off, "Sun shadows"), None);
}

#[test]
fn apply_stores_nothing_for_a_grey_row() {
    let mut menu = lit_menu(&stored(&[("shadows", "high")]), &shadows_need_light_off());
    select(&mut menu, "Sun shadows");
    menu.input(MenuInput::Right);
    select(&mut menu, "Haze");
    menu.input(MenuInput::Right);
    let haze = Effect::SetGameValue {
        key: "haze".into(),
        value: "thick".into(),
    };
    assert_eq!(apply(&mut menu), [haze]);
    assert_eq!(value_of(&menu, "Sun shadows"), "High");
}

#[test]
fn a_display_that_was_not_kept_is_judged_as_it_was_before() {
    let book = only_when(&["shadows"], &RowId::Mode, "windowed");
    let mut menu = lit_menu(&values(), &book);
    go(&mut menu, Tab::Display, "Mode");
    menu.input(MenuInput::Right);
    menu.input(MenuInput::Tab(Tab::Game));
    assert!(reason_of(&menu, "Sun shadows").is_some());
    menu.input(MenuInput::Tab(Tab::Display));
    apply(&mut menu);
    menu.confirming(true);
    menu.confirming(false);
    menu.input(MenuInput::Tab(Tab::Game));
    assert_eq!(reason_of(&menu, "Sun shadows"), None);
}

#[test]
fn a_condition_the_rows_cannot_meet_greys_nothing() {
    let book = only_when(&["shadows"], &RowId::GameRow("light".into()), "dim");
    let menu = lit_menu(&values(), &book);
    assert_eq!(reason_of(&menu, "Sun shadows"), None);
}
