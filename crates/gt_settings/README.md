# Extending Settings

With the `screen` feature, register rows and tabs in startup systems after
adding `SettingsPlugin`. Settings reads both registries each time it opens.

## GameRows

Call `GameRows::register_game_row` with a `GameRow` for each choice list.
The Game tab appears when it has rows. Apply saves changed choices under
`game.<key>`. Back discards pending choices.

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
