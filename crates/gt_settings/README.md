# Extending Settings

With the `screen` feature, register rows and tabs in startup systems after
adding `SettingsPlugin`. Settings reads both registries each time it opens.

## GameRows

Call `GameRows::register_game_row` with a `GameRow` for each choice list.
The Game tab appears when it has rows. Apply saves changed choices under
`game.<key>`. Back discards pending choices.

`GameRows::register_graphics_row` puts a row on the Graphics tab, under Preset,
with the same checks and the same `game.<key>` line. Keys are unique across both
kinds. Graphics presets can carry the values of such rows: see "Presets that
carry row values" in the repository's `arch-readme.md`.

## Rows that need another row

A game row can have an effect only under another row's value. Say so apart from
the row, in a startup system, with
`gt_settings::{RowCondition, RowConditions, RowId}` in scope:

```rust
fn condition(mut conditions: ResMut<RowConditions>) {
    let only_in_the_dark = RowCondition {
        row: RowId::GameRow("golden_light".into()),
        values: vec!["off".into()],
        reason: "Only with Golden light off".into(),
    };
    conditions
        .enable_when("sun_shadows", only_in_the_dark)
        .expect("a good condition");
}
```

While `golden_light` shows `on`, the `sun_shadows` row stays in its place, grey:
it shows its stored value and the reason, its arrows are gone, and the
player cannot change it there. Turn golden light off and it is a normal row at once. A row without
a condition is always normal.

- `enable_when` takes the key of a game row, on the Game or the Graphics tab.
  `RowCondition::row` is any row with choices: `Mode`, `VSync`, `ReduceMotion`,
  `Preset` or a game row, on any tab. `values` are stored values, as for
  tooltips.
- The condition reads what the screen shows for the other row, applied or not:
  its default when the file holds nothing or nonsense.
- Going grey neither changes nor removes the row's value, but it is not frozen.
  A graphics preset that carries it still sets it, and changing another row of
  that preset moves to `Custom`, so that Apply stores all the preset's values
  over the player's own, this one too. A choice made while the row was normal is
  still saved by Apply, even if the row has gone grey since.
- The cursor rests on a grey row, so that a keyboard player can read it: an
  outline (`ScreenStyle::focus_outline`, else a `selected` line inside the row)
  and no fill, material or lift. Its tooltip shows as usual.
- The grey is `ScreenStyle::dim` (5.5:1 on the default panel; normal text is
  13.9:1). The reason is at 0.8 of `font_size`, on one line between the label and
  the value, cut off where the value begins, with no ellipsis or warning: keep
  it short. With the default style and Bevy's default font, the reason's
  characters plus 1.25 times those of the label and the shown value may come to
  48 (29 beside "Sun shadows" and "High"). When label and value fill the row,
  from about 39 characters together, no reason shows at all.
- There are no chains: a row that others depend on cannot have a condition, nor
  can a row depend on one that has. `enable_when` returns an `Err` for that, for
  a second condition on a row, a row that depends on itself or on a row without
  choices, no values, a blank reason or one with a line break, and a mode or
  switch value that does not exist.
- A row key or choice that no screen offers is warned of once when Settings
  opens, and `RowConditions::problems::<A>(world)` returns the same lines, for a
  game's test to keep empty. Such a condition greys nothing.

## Tooltips

Describe a row and the built-in screen shows a box for it: beside the pointer
once it has rested on the row, or beside the row the keys selected. A row
without a description shows none. When Settings opens, the selected row counts
as chosen by the keys, so its box comes after the delay, until the pointer
moves. Register in a startup system, with
`gt_settings::{RowHelp, RowHelps, RowId}` in scope:

```rust
fn describe(mut helps: ResMut<RowHelps>) {
    let clouds = RowHelp {
        about: "Clouds round the town.".into(),
        choices: vec![
            ("off".into(), "a clear sky.".into()),
            ("high".into(), "thick clouds, more work for the graphics card.".into()),
        ],
    };
    helps
        .describe(RowId::GameRow("clouds".into()), clouds)
        .expect("a good description");
}
```

- `RowId` names the built-in rows (`Mode`, `Resolution`, `VSync`,
  `ReduceMotion`, `Master`, `Preset`), a volume channel by its name, a game row
  by its key and an action by its name in the settings file.
- `choices` pair a stored value with its text; the box writes
  `<shown choice>: <text>`, so leave the choice's name out of the text. The
  stored values are `windowed`, `borderless` and `fullscreen` for `Mode`, `on`
  and `off` for the switches, the preset's label (`Auto`, `Custom` included) for
  `Preset`, and `GameChoice::value` for a game row. Volumes, actions and the
  resolution have no choices.
- `describe` returns an `Err` for what it can see alone. A row or choice the
  screen does not offer is warned of once when Settings opens;
  `RowHelps::problems::<A>(world)` returns the same lines.
- `rows_without_help::<A>(world)` lists the rows, and the Preset, Mode and game
  row choices, that still lack a text. It needs no window, so a game's test can
  keep it empty. Tabs a game fills itself (`GameTabs`) are not listed:

```rust
app.update(); // the startup systems register and describe the rows
assert_eq!(rows_without_help::<Action>(app.world()), []);
assert_eq!(RowHelps::problems::<Action>(app.world()), Vec::<String>::new());
```

The look is `ScreenStyle`'s: `tooltip_delay` (0.4 s), `tooltip_width` (420 px),
`tooltip_background`, `tooltip_border`, `tooltip_text` and `tooltip_font_size`,
which fall back to the panel's colours and the note's text size. The box wears
the panel's border width and corner radius, not its shadows or gradients. It
fades in unless `ReduceMotion` is on.

## GameTabs

Call `GameTabs::register_game_tab` for content the game draws and manages.
Tabs appear in registration order after Game, or after the last visible
built-in tab when Game has no rows. Each label must contain non-whitespace
text. Keys must be unique among tabs, nonempty and free of whitespace, `=`
and `#`.

Run `register` at startup and `fill` in Update with the Bevy prelude and
`gt_settings::{GameTab, GameTabs, GameTabArea}` in scope.

```rust
fn register(mut tabs: ResMut<GameTabs>) {
    let tab = GameTab { key: "news".into(), label: "News".into() };
    tabs.register_game_tab(tab).expect("valid News tab");
}
fn fill(mut commands: Commands, areas: Query<(Entity, &GameTabArea), Added<GameTabArea>>) {
    for (entity, area) in &areas {
        if area.key != "news" { continue }
        commands.entity(entity).with_child(Text::new("Latest news"));
    }
}
```

Each `GameTabArea` is a column that starts hidden. Settings shows the selected
area, preserves its children across redraws and removes them on close.
While Settings holds keyboard focus, Tab and Shift+Tab switch tabs.
Up and Down move between Apply and Back.
The game handles focus inside the area and saves its own data.

### Text fields and list rows

Pass the area entity and the screen's `ScreenStyle` to both helpers.
Bevy's default plugins supply UI layout, picking and keyboard focus.
Settings adds `TextInputPlugin` if the UI and picking plugins are installed
and the game hasn't already added it.

- `spawn_text_field` takes a `TextFieldSpec { placeholder, max_chars }` and
  returns the entity to query for `bevy::text::EditableText`. Read it with
  `text_field_value` and reset it with `clear_text_field`. Enter sends
  `TextFieldSubmitted { field, text }` and leaves the text intact. While
  editing, menu keys stay in the field. Escape releases focus, then a
  second Escape backs out of Settings.
- `spawn_list_row` takes a `ListRowSpec { label, detail, switch, button }`.
  Supply the initial switch state and button caption with `Some`, or omit
  either control with `None`. Match `ListRowToggled { switch, on }` and
  `ListRowPressed { button }` by entity against the returned `ListRow`.
  Edit the `Text` on `detail` to show status changes. Despawn `root` to
  remove the whole row.
