//! The settings as typed values, and their text in the settings file.

use std::fmt;
use std::str::FromStr;

/// The format version written. Any number is read: unknown keys are kept anyway.
const VERSION: u32 = 1;
/// The volume channel every game has, which scales the others.
pub(crate) const MASTER: &str = "master";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayMode {
    #[default]
    Windowed,
    Borderless,
    Fullscreen,
}

impl FromStr for DisplayMode {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "windowed" => Ok(Self::Windowed),
            "borderless" => Ok(Self::Borderless),
            "fullscreen" => Ok(Self::Fullscreen),
            _ => Err("not windowed, borderless or fullscreen"),
        }
    }
}

impl fmt::Display for DisplayMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Windowed => "windowed",
            Self::Borderless => "borderless",
            Self::Fullscreen => "fullscreen",
        })
    }
}

/// A size in physical pixels, written `WxH`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

impl PixelSize {
    /// Whether neither side is longer than `other`'s.
    pub(crate) fn fits(self, other: PixelSize) -> bool {
        self.width <= other.width && self.height <= other.height
    }
}

impl FromStr for PixelSize {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let side = |number: &str| number.parse().ok().filter(|&pixels: &u32| pixels >= 1);
        text.split_once('x')
            .and_then(|(width, height)| {
                Some(Self {
                    width: side(width)?,
                    height: side(height)?,
                })
            })
            .ok_or("not a size such as 1280x720")
    }
}

impl fmt::Display for PixelSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplaySettings {
    pub mode: DisplayMode,
    /// The windowed size, or the fullscreen video mode.
    pub size: PixelSize,
    pub vsync: bool,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            mode: DisplayMode::Windowed,
            size: PixelSize {
                width: 1280,
                height: 720,
            },
            vsync: true,
        }
    }
}

/// What a player who has chosen nothing gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Defaults {
    pub display: DisplaySettings,
    /// 0.0 to 1.0. The other channels start at 1.0.
    pub master_volume: f32,
    /// An index into the graphics presets, where 0 is Auto.
    pub preset: usize,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            display: DisplaySettings::default(),
            master_volume: 1.0,
            preset: 0,
        }
    }
}

/// What the game declares, which the file is read against.
pub(crate) struct Schema {
    /// The volume channels besides master.
    pub channels: Vec<String>,
    /// The graphics preset labels, `Auto` first.
    pub presets: Vec<String>,
    pub defaults: Defaults,
}

/// Every setting, as the file holds it.
#[derive(Clone)]
pub(crate) struct Values {
    pub display: DisplaySettings,
    pub reduce_motion: Option<bool>,
    /// Master first, then the schema's channels in its order.
    pub volumes: Vec<(String, f32)>,
    /// An index into the schema's presets.
    pub preset: usize,
    /// The stored `keys.<name>` entries, without the prefix, not yet parsed.
    pub keys: Vec<(String, String)>,
    /// The game's own `game.<key>` entries, without the prefix.
    pub game: Vec<(String, String)>,
    /// Entries this version does not know, written back as they were.
    pub other: Vec<(String, String)>,
}

impl Values {
    /// The values these entries give, and one warning per bad value, which is
    /// replaced by its default.
    pub(crate) fn from_entries(
        entries: Vec<(String, String)>,
        schema: &Schema,
    ) -> (Self, Vec<String>) {
        let mut values = Self::defaults(schema);
        let mut warnings = Vec::new();
        for (key, value) in &entries {
            if let Err(problem) = values.read(key, value, schema) {
                warnings.push(format!("settings: {key} = {value}: {problem}"));
            }
        }
        (values, warnings)
    }

    /// The file's entries. `keys` is every key binding to write, in order.
    pub(crate) fn to_entries(
        &self,
        schema: &Schema,
        keys: &[(String, String)],
    ) -> Vec<(String, String)> {
        let entry = |key: &str, value: String| (key.to_owned(), value);
        let mut entries = vec![
            entry("version", VERSION.to_string()),
            entry("display.mode", self.display.mode.to_string()),
            entry("display.size", self.display.size.to_string()),
            entry("display.vsync", switch_text(self.display.vsync)),
        ];
        if let Some(reduce) = self.reduce_motion {
            entries.push(entry("display.reduce_motion", switch_text(reduce)));
        }
        entries.extend(
            self.volumes
                .iter()
                .map(|(channel, volume)| (format!("volume.{channel}"), volume_text(*volume))),
        );
        entries.push(entry(
            "graphics.preset",
            schema.presets[self.preset].clone(),
        ));
        entries.extend(
            keys.iter()
                .map(|(name, key)| (format!("keys.{name}"), key.clone())),
        );
        entries.extend(
            self.game
                .iter()
                .map(|(key, value)| (format!("game.{key}"), value.clone())),
        );
        entries.extend(self.other.iter().cloned());
        entries
    }

    /// The channel's own volume, if there is such a channel.
    pub(crate) fn volume(&self, channel: &str) -> Option<f32> {
        self.volumes
            .iter()
            .find(|(name, _)| name == channel)
            .map(|&(_, volume)| volume)
    }

    /// How loud a sound on this channel plays: master times the channel. An
    /// unknown channel plays at master.
    pub(crate) fn gain(&self, channel: &str) -> f32 {
        let master = self.volume(MASTER).unwrap_or(1.0);
        match self.volume(channel) {
            Some(volume) if channel != MASTER => master * volume,
            _ => master,
        }
    }

    /// Sets a channel's volume, held within 0 to 1.
    pub(crate) fn set_volume(&mut self, channel: &str, volume: f32) -> Result<(), String> {
        if volume.is_nan() {
            return Err(format!("settings: volume.{channel}: not a number; ignored"));
        }
        let slot = self
            .volume_mut(channel)
            .ok_or_else(|| format!("settings: no volume channel {channel:?}; ignored"))?;
        *slot = volume.clamp(0.0, 1.0);
        Ok(())
    }

    pub(crate) fn game_value(&self, key: &str) -> Option<&str> {
        entry_value(&self.game, key)
    }

    /// Stores one of the game's own values. A key or value one line of the
    /// file could not hold is refused.
    pub(crate) fn set_game_value(&mut self, key: &str, value: &str) -> Result<(), String> {
        check_game_value(key, value)?;
        match self.game.iter_mut().find(|(known, _)| known == key) {
            Some(entry) => entry.1 = value.into(),
            None => self.game.push((key.into(), value.into())),
        }
        Ok(())
    }

    fn defaults(schema: &Schema) -> Self {
        let mut volumes = vec![(MASTER.to_owned(), schema.defaults.master_volume)];
        volumes.extend(schema.channels.iter().map(|name| (name.clone(), 1.0)));
        Self {
            display: schema.defaults.display,
            reduce_motion: None,
            volumes,
            preset: schema.defaults.preset,
            keys: Vec::new(),
            game: Vec::new(),
            other: Vec::new(),
        }
    }

    /// Takes one entry. The error says what is wrong with the value and what is
    /// used instead.
    fn read(&mut self, key: &str, value: &str, schema: &Schema) -> Result<(), String> {
        match key {
            "version" => value
                .parse::<u32>()
                .map(drop)
                .map_err(|_| format!("not a number; using {VERSION}")),
            "display.mode" => set(&mut self.display.mode, value.parse(), |mode| {
                mode.to_string()
            }),
            "display.size" => set(&mut self.display.size, value.parse(), |size| {
                size.to_string()
            }),
            "display.vsync" => set(&mut self.display.vsync, parse_switch(value), switch_text),
            "display.reduce_motion" => set(
                &mut self.reduce_motion,
                parse_switch(value).map(Some),
                |value| switch_text(value.unwrap_or(false)),
            ),
            "graphics.preset" => {
                let found = schema.presets.iter().position(|label| label == value);
                set(&mut self.preset, found.ok_or("not a preset"), |preset| {
                    schema.presets[preset].clone()
                })
            }
            _ => {
                if let Some(name) = key.strip_prefix("keys.") {
                    self.keys.push((name.into(), value.into()));
                } else if let Some(name) = key.strip_prefix("game.") {
                    self.game.push((name.into(), value.into()));
                } else if let Some(volume) = key
                    .strip_prefix("volume.")
                    .and_then(|name| self.volume_mut(name))
                {
                    return set(volume, parse_volume(value), volume_text);
                } else {
                    self.other.push((key.into(), value.into()));
                }
                Ok(())
            }
        }
    }

    fn volume_mut(&mut self, channel: &str) -> Option<&mut f32> {
        self.volumes
            .iter_mut()
            .find(|(name, _)| name == channel)
            .map(|(_, volume)| volume)
    }
}

/// Whether one line of the file can hold `name` as (part of) a key.
pub(crate) fn is_file_key(name: &str) -> bool {
    let breaks = |c: char| c == '=' || c == '#' || c.is_whitespace();
    !name.is_empty() && !name.contains(breaks)
}

/// Whether one line of the file can hold `value`.
pub(crate) fn is_file_value(value: &str) -> bool {
    !value.contains(['#', '\n'])
}

/// Refuses a game value that one line of the file could not hold.
pub(crate) fn check_game_value(key: &str, value: &str) -> Result<(), String> {
    if !is_file_key(key) {
        return Err(format!(
            "settings: game value key {key:?} is empty or holds `=`, `#` or a space; ignored"
        ));
    }
    if !is_file_value(value) {
        return Err(format!(
            "settings: game.{key}: the value {value:?} holds `#` or a line break; ignored"
        ));
    }
    Ok(())
}

/// The value of the entry with `key`.
pub(crate) fn entry_value<'a>(entries: &'a [(String, String)], key: &str) -> Option<&'a str> {
    entries
        .iter()
        .find(|(known, _)| known == key)
        .map(|(_, value)| value.as_str())
}

/// Puts a good value in `slot`. A bad one leaves the default there.
fn set<T: Copy>(
    slot: &mut T,
    parsed: Result<T, &str>,
    text: impl Fn(T) -> String,
) -> Result<(), String> {
    *slot = parsed.map_err(|problem| format!("{problem}; using {}", text(*slot)))?;
    Ok(())
}

fn parse_switch(text: &str) -> Result<bool, &'static str> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("not on or off"),
    }
}

pub(crate) fn switch_text(on: bool) -> String {
    if on { "on" } else { "off" }.into()
}

fn parse_volume(text: &str) -> Result<f32, &'static str> {
    text.parse()
        .ok()
        .filter(|volume| (0.0..=1.0).contains(volume))
        .ok_or("not a number from 0 to 1")
}

fn volume_text(volume: f32) -> String {
    format!("{volume:.2}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spec's example file, with a preset other than the default.
    const EXAMPLE: &str = "\
# Written by the game; safe to edit while it is not running.
version = 1
display.mode = borderless        # windowed | borderless | fullscreen
display.size = 1920x1080         # windowed size or fullscreen video mode
display.vsync = on
volume.master = 0.80
volume.music = 0.60
graphics.preset = High
keys.jump = Space
keys.select = Mouse:Left
game.language = en
";

    fn schema() -> Schema {
        Schema {
            channels: vec!["music".into(), "effects".into()],
            presets: vec!["Auto".into(), "Low".into(), "High".into()],
            defaults: Defaults::default(),
        }
    }

    fn entries(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect()
    }

    fn read(pairs: &[(&str, &str)]) -> (Values, Vec<String>) {
        Values::from_entries(entries(pairs), &schema())
    }

    fn volumes(master: f32, music: f32, effects: f32) -> Vec<(String, f32)> {
        vec![
            ("master".into(), master),
            ("music".into(), music),
            ("effects".into(), effects),
        ]
    }

    #[test]
    fn no_entries_give_the_defaults() {
        let (values, warnings) = read(&[]);
        assert_eq!(
            values.display,
            DisplaySettings {
                mode: DisplayMode::Windowed,
                size: PixelSize {
                    width: 1280,
                    height: 720
                },
                vsync: true,
            }
        );
        assert_eq!(values.volumes, volumes(1.0, 1.0, 1.0));
        assert_eq!(values.preset, 0);
        assert!(values.keys.is_empty() && values.game.is_empty() && values.other.is_empty());
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn every_known_key_is_read() {
        let (parsed, _) = crate::file::parse(EXAMPLE);
        let (values, warnings) = Values::from_entries(parsed, &schema());
        assert_eq!(
            values.display,
            DisplaySettings {
                mode: DisplayMode::Borderless,
                size: PixelSize {
                    width: 1920,
                    height: 1080
                },
                vsync: true,
            }
        );
        assert_eq!(values.volumes, volumes(0.8, 0.6, 1.0));
        assert_eq!(values.preset, 2);
        assert_eq!(
            values.keys,
            entries(&[("jump", "Space"), ("select", "Mouse:Left")])
        );
        assert_eq!(values.game, entries(&[("language", "en")]));
        assert!(values.other.is_empty(), "{:?}", values.other);
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn motion_preference_round_trips_and_an_absent_key_stays_absent() {
        let key = "display.reduce_motion";
        for (text, expected) in [("on", Some(true)), ("off", Some(false)), ("maybe", None)] {
            let (values, warnings) = read(&[(key, text)]);
            assert_eq!(values.reduce_motion, expected);
            let saved = values.to_entries(&schema(), &[]);
            assert_eq!(
                saved
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.as_str()),
                expected.map(|_| text)
            );
            assert_eq!(warnings.len(), usize::from(expected.is_none()));
        }
        let (values, warnings) = read(&[]);
        assert!(warnings.is_empty());
        assert_eq!(values.reduce_motion, None);
        assert!(
            values
                .to_entries(&schema(), &[])
                .iter()
                .all(|(name, _)| name != key)
        );
    }

    #[test]
    fn display_mode_text_round_trips() {
        for mode in [
            DisplayMode::Windowed,
            DisplayMode::Borderless,
            DisplayMode::Fullscreen,
        ] {
            assert_eq!(mode.to_string().parse(), Ok(mode));
        }
    }

    #[test]
    fn a_bad_value_resets_that_entry_and_warns() {
        let (values, warnings) = read(&[
            ("display.mode", "huge"),
            ("display.size", "0x5"),
            ("display.vsync", "maybe"),
            ("volume.master", "loud"),
            ("volume.music", "1.5"),
            ("volume.effects", "0.25"),
            ("graphics.preset", "Ultra"),
        ]);
        assert_eq!(values.display, DisplaySettings::default());
        assert_eq!(values.volumes, volumes(1.0, 1.0, 0.25));
        assert_eq!(values.preset, 0);

        let expected = [
            ("settings: display.mode = huge:", "using windowed"),
            ("settings: display.size = 0x5:", "using 1280x720"),
            ("settings: display.vsync = maybe:", "using on"),
            ("settings: volume.master = loud:", "using 1.00"),
            ("settings: volume.music = 1.5:", "using 1.00"),
            ("settings: graphics.preset = Ultra:", "using Auto"),
        ];
        assert_eq!(warnings.len(), expected.len(), "{warnings:?}");
        for (warning, (start, end)) in warnings.iter().zip(expected) {
            assert!(warning.starts_with(start), "{warning}");
            assert!(warning.ends_with(end), "{warning}");
        }
    }

    #[test]
    fn unknown_keys_survive_a_round_trip() {
        let unknown = [("future.thing", "7"), ("volume.voice", "0.3")];
        let (values, warnings) = read(&[unknown[0], ("game.language", "en"), unknown[1]]);
        assert_eq!(values.other, entries(&unknown));
        assert!(warnings.is_empty(), "{warnings:?}");

        let written = values.to_entries(&schema(), &[]);
        let tail = [("game.language", "en"), unknown[0], unknown[1]];
        assert!(written.ends_with(&entries(&tail)), "{written:?}");
    }

    #[test]
    fn to_entries_writes_in_the_fixed_order() {
        let (values, _) = read(&[
            ("other.key", "x"),
            ("game.b", "2"),
            ("keys.stored", "KeyQ"),
            ("graphics.preset", "Low"),
            ("volume.effects", "0.5"),
            ("volume.master", "0.8"),
            ("display.vsync", "off"),
            ("display.size", "800x600"),
            ("display.mode", "fullscreen"),
            ("game.a", "1"),
        ]);
        // Only the keys handed in are written.
        let keys = entries(&[("jump", "Space"), ("select", "Mouse:Left")]);
        assert_eq!(
            values.to_entries(&schema(), &keys),
            entries(&[
                ("version", "1"),
                ("display.mode", "fullscreen"),
                ("display.size", "800x600"),
                ("display.vsync", "off"),
                ("volume.master", "0.80"),
                ("volume.music", "1.00"),
                ("volume.effects", "0.50"),
                ("graphics.preset", "Low"),
                ("keys.jump", "Space"),
                ("keys.select", "Mouse:Left"),
                ("game.b", "2"),
                ("game.a", "1"),
                ("other.key", "x"),
            ])
        );
    }

    #[test]
    fn gain_multiplies_master_and_channel() {
        let (values, _) = read(&[("volume.master", "0.5"), ("volume.music", "0.6")]);
        assert_eq!(values.volume("music"), Some(0.6));
        assert_eq!(values.volume("nope"), None);
        assert_eq!(values.gain("music"), 0.3);
        assert_eq!(values.gain("master"), 0.5);
        assert_eq!(values.gain("nope"), 0.5);
    }

    #[test]
    fn a_newer_version_number_is_read_without_complaint() {
        let (_, warnings) = read(&[("version", "7")]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let (_, warnings) = read(&[("version", "x")]);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].starts_with("settings: version = x:"),
            "{warnings:?}"
        );
    }

    #[test]
    fn set_volume_holds_it_within_0_and_1() {
        let (mut values, _) = read(&[]);
        assert_eq!(values.set_volume("music", 0.4), Ok(()));
        assert_eq!(values.set_volume("effects", 3.0), Ok(()));
        assert_eq!(values.set_volume("master", -1.0), Ok(()));
        assert_eq!(values.volumes, volumes(0.0, 0.4, 1.0));
        assert!(values.set_volume("voice", 0.5).is_err());
        assert!(values.set_volume("music", f32::NAN).is_err());
        assert_eq!(values.volumes, volumes(0.0, 0.4, 1.0));
    }

    #[test]
    fn set_game_value_stores_and_replaces() {
        let (mut values, _) = read(&[("game.language", "en")]);
        assert_eq!(values.set_game_value("language", "de"), Ok(()));
        assert_eq!(values.set_game_value("sensitivity", "0.5 fast"), Ok(()));
        assert_eq!(values.game_value("language"), Some("de"));
        assert_eq!(values.game_value("sensitivity"), Some("0.5 fast"));
        assert_eq!(values.game_value("nope"), None);
    }

    #[test]
    fn set_game_value_refuses_what_one_line_cannot_hold() {
        let (mut values, _) = read(&[]);
        for key in ["", "a=b", "a#b", "a b", "a\nb", "a\tb"] {
            assert!(values.set_game_value(key, "1").is_err(), "{key:?}");
        }
        for value in ["a#b", "a\nb"] {
            assert!(values.set_game_value("k", value).is_err(), "{value:?}");
        }
        assert!(values.game.is_empty(), "{:?}", values.game);
    }
}
