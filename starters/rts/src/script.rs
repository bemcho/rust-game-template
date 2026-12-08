//! What the starter is told to do on its command line: `--units N` and a
//! `--script` timeline, so that a walk or a load test runs the same every time.
//! Positions are `[x, z]` in metres.
//!
//! A script is events separated by `;`, each `<seconds> <verb> <arguments>`,
//! in seconds of real time since the game began to play. [`Act`] has the verbs.

use crate::sites::{PAD, START};

/// The most units one spawn can ask for.
pub const MAX_UNITS: usize = 20_000;
/// Without `--units`, this many units start by the view.
const DEFAULT_UNITS: usize = 200;
/// A spawn that does not say otherwise makes every fifth unit large.
const LARGE_EVERY: usize = 5;
/// The longest side of a building, in metres: the most the solid index takes.
const MAX_BUILDING: f32 = 2000.0;

/// One thing to do, and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Seconds since the game began to play.
    pub at_s: f32,
    /// What to do then.
    pub act: Act,
}

/// What an event does. The angle brackets name its words in a script, and the
/// square ones those that can be left out.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// `spawn <N> <X> <Z> [EVERY=5]`: units on a lattice around a point, every
    /// `every`th of them large.
    Spawn {
        count: usize,
        at: [f32; 2],
        every: usize,
    },
    /// `stack <N> <X> <Z> [EVERY=5]`: the same units, all on the point.
    Stack {
        count: usize,
        at: [f32; 2],
        every: usize,
    },
    /// `order <X> <Z> [all|small|large]`: sends those units to the point.
    Order { to: [f32; 2], who: Who },
    /// `herd <N> <X> <Z>`: deer on small loops round the point, in a herd.
    Herd { count: usize, at: [f32; 2] },
    /// `wander`: sends all units, in groups, to seeded points of the wander area.
    Wander,
    /// `build <X> <Z> <W> <D> [YAW=0]`: a building of `size` metres, turned by
    /// `yaw_deg` degrees.
    Build {
        at: [f32; 2],
        size: [f32; 2],
        yaw_deg: f32,
    },
    /// `raze <X> <Z>`: removes the building at the point.
    Raze { at: [f32; 2] },
    /// `look <X> <Z> <DIST>`: looks at the point from `distance` metres.
    Look { at: [f32; 2], distance: f32 },
    /// `map open|close`: shows or hides the full map.
    Map { open: bool },
}

/// Which units an order is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who {
    /// Every unit.
    All,
    /// Only small units.
    Small,
    /// Only large units.
    Large,
}

/// The events of a script, by time; those of one time keep their order.
/// Events due in the same frame do not see each other's units or buildings.
pub fn parse(script: &str) -> Result<Vec<Event>, String> {
    let mut events = script
        .split(';')
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| parse_event(text).map_err(|why| format!("{why} in {text:?}")))
        .collect::<Result<Vec<_>, _>>()?;
    events.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    Ok(events)
}

/// What the command line asks for: the units to start with (200 by the view, or
/// `--units N` on the level pad), then the events of `--script`.
pub fn from_args(args: &[String]) -> Result<Vec<Event>, String> {
    let (count, at) = match flag_value(args, "--units")? {
        Some(word) => (
            unit_count(word).map_err(|why| format!("--units: {why}"))?,
            PAD,
        ),
        None => (DEFAULT_UNITS, START),
    };
    let mut events = Vec::new();
    if count > 0 {
        let every = LARGE_EVERY;
        let act = Act::Spawn { count, at, every };
        events.push(Event { at_s: 0.0, act });
    }
    if let Some(script) = flag_value(args, "--script")? {
        events.extend(parse(script)?);
    }
    Ok(events)
}

/// The argument after `flag`, if the flag is there.
fn flag_value<'a>(args: &'a [String], flag: &str) -> Result<Option<&'a str>, String> {
    let Some(at) = args.iter().position(|arg| arg == flag) else {
        return Ok(None);
    };
    match args.get(at + 1) {
        Some(value) if !value.starts_with("--") => Ok(Some(value)),
        _ => Err(format!("{flag} needs a value")),
    }
}

fn parse_event(text: &str) -> Result<Event, String> {
    let mut words = text.split_whitespace();
    let time = words.next().unwrap_or_default();
    let at_s = number(time)
        .ok()
        .filter(|&seconds| seconds >= 0.0)
        .ok_or_else(|| format!("the time {time:?} is not 0 or more seconds"))?;
    let verb = words.next().ok_or("no verb")?;
    let act = parse_act(verb, &words.collect::<Vec<_>>())?;
    Ok(Event { at_s, act })
}

fn parse_act(verb: &str, words: &[&str]) -> Result<Act, String> {
    Ok(match (verb, words) {
        ("spawn" | "stack", [count, x, z, rest @ ..]) if rest.len() <= 1 => {
            let (count, at) = (unit_count(count)?, point(x, z)?);
            let every = match rest.first() {
                Some(word) => word
                    .parse()
                    .map_err(|_| format!("EVERY {word:?} is not a whole number"))?,
                None => LARGE_EVERY,
            };
            if verb == "spawn" {
                Act::Spawn { count, at, every }
            } else {
                Act::Stack { count, at, every }
            }
        }
        ("order", [x, z, rest @ ..]) if rest.len() <= 1 => Act::Order {
            to: point(x, z)?,
            who: match rest.first() {
                None | Some(&"all") => Who::All,
                Some(&"small") => Who::Small,
                Some(&"large") => Who::Large,
                Some(other) => return Err(format!("no units are called {other:?}")),
            },
        },
        ("wander", []) => Act::Wander,
        ("herd", [count, x, z]) => Act::Herd {
            count: unit_count(count)?,
            at: point(x, z)?,
        },
        ("map", ["open"]) => Act::Map { open: true },
        ("map", ["close"]) => Act::Map { open: false },
        ("build", [x, z, width, depth, rest @ ..]) if rest.len() <= 1 => {
            let size = point(width, depth)?;
            if !size.iter().all(|&side| side > 0.0 && side <= MAX_BUILDING) {
                return Err(format!(
                    "the size must be above 0 and at most {MAX_BUILDING} m"
                ));
            }
            Act::Build {
                at: point(x, z)?,
                size,
                yaw_deg: rest.first().map_or(Ok(0.0), |word| number(word))?,
            }
        }
        ("raze", [x, z]) => Act::Raze { at: point(x, z)? },
        ("look", [x, z, distance]) => {
            let (at, distance) = (point(x, z)?, number(distance)?);
            if distance <= 0.0 {
                return Err("the distance must be above 0".into());
            }
            Act::Look { at, distance }
        }
        _ => return Err(format!("unknown verb or wrong arguments for {verb:?}")),
    })
}

fn number(word: &str) -> Result<f32, String> {
    word.parse()
        .ok()
        .filter(|value: &f32| value.is_finite())
        .ok_or_else(|| format!("{word:?} is not a number"))
}

fn point(x: &str, z: &str) -> Result<[f32; 2], String> {
    Ok([number(x)?, number(z)?])
}

fn unit_count(word: &str) -> Result<usize, String> {
    word.parse()
        .ok()
        .filter(|&count| count <= MAX_UNITS)
        .ok_or_else(|| format!("{word:?} is not a count of 0 to {MAX_UNITS} units"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(at_s: f32, act: Act) -> Event {
        Event { at_s, act }
    }

    #[test]
    fn map_events_open_and_close() {
        assert_eq!(
            parse("2 map open; 4 map close").unwrap(),
            [
                event(2.0, Act::Map { open: true }),
                event(4.0, Act::Map { open: false })
            ]
        );
        assert!(parse("2 map toggle").is_err());
    }

    #[test]
    fn events_parse_and_sort_by_time() {
        assert_eq!(
            parse("2 order 300 -40 large; 0 spawn 1000 0 0").unwrap(),
            vec![
                event(
                    0.0,
                    Act::Spawn {
                        count: 1000,
                        at: [0.0, 0.0],
                        every: 5
                    }
                ),
                event(
                    2.0,
                    Act::Order {
                        to: [300.0, -40.0],
                        who: Who::Large
                    }
                ),
            ]
        );
        assert_eq!(parse(" ").unwrap(), Vec::<Event>::new());
    }

    #[test]
    fn herd_parses() {
        assert_eq!(
            parse("1 herd 50 10 -20").unwrap(),
            [event(
                1.0,
                Act::Herd {
                    count: 50,
                    at: [10.0, -20.0]
                }
            )]
        );
        // A bad count names itself, as the other verbs' do.
        let error = parse("1 herd many 10 -20").unwrap_err();
        assert!(error.contains("many"), "{error}");
        let error = parse("1 herd 20001 10 -20").unwrap_err();
        assert!(error.contains("20000"), "{error}");
        assert!(parse("1 herd 5 10").is_err());
    }

    #[test]
    fn events_of_one_time_keep_their_order() {
        let events = parse("1 order 1 0; 0 wander; 1 order 2 0 all; 1 order 3 0 small;").unwrap();
        let order = |x: f32, who| Act::Order { to: [x, 0.0], who };
        assert_eq!(
            events.into_iter().map(|e| e.act).collect::<Vec<_>>(),
            vec![
                Act::Wander,
                order(1.0, Who::All),
                order(2.0, Who::All),
                order(3.0, Who::Small),
            ]
        );
    }

    #[test]
    fn every_verb_parses() {
        let script = "1 stack 200 -260 0 1; 2 wander; 3 build 70 70 40 12 45; 4 raze 70 70; \
                      5 look -960 0 160";
        assert_eq!(
            parse(script).unwrap(),
            vec![
                event(
                    1.0,
                    Act::Stack {
                        count: 200,
                        at: [-260.0, 0.0],
                        every: 1
                    }
                ),
                event(2.0, Act::Wander),
                event(
                    3.0,
                    Act::Build {
                        at: [70.0, 70.0],
                        size: [40.0, 12.0],
                        yaw_deg: 45.0
                    }
                ),
                event(4.0, Act::Raze { at: [70.0, 70.0] }),
                event(
                    5.0,
                    Act::Look {
                        at: [-960.0, 0.0],
                        distance: 160.0
                    }
                ),
            ]
        );
        // The yaw of a building can be left out.
        assert_eq!(
            parse("0 build 1 2 3 4").unwrap()[0].act,
            Act::Build {
                at: [1.0, 2.0],
                size: [3.0, 4.0],
                yaw_deg: 0.0
            }
        );
    }

    #[test]
    fn bad_events_name_themselves() {
        let err = |s: &str, needle: &str| {
            let error = parse(s).unwrap_err();
            assert!(error.contains(needle), "{s}: {needle} not in {error}");
        };
        err("1 fly 0 0", "fly");
        err("x order 0 0", "x order");
        err("1 order 0", "order");
        err("-1 order 0 0", "time");
        err("1 order nan 0", "nan");
        err("1 spawn 20001 0 0", "20000");
        err("1 build 0 0 0 5", "size");
        err("1 build 0 0 2001 5", "size");
        err("1 look 0 0 0", "distance");
        // Nothing is left over unread, and every event is quoted whole.
        err("1 wander 3", "1 wander 3");
        err("1 order 0 0 big", "big");
        err("1 order 0 0 all 7", "1 order 0 0 all 7");
        err("0 wander; 2", "\"2\"");
    }

    fn args(args: &[&str]) -> Result<Vec<Event>, String> {
        from_args(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn the_units_flag_becomes_a_spawn() {
        let spawn = |count, at| Act::Spawn {
            count,
            at,
            every: 5,
        };
        assert_eq!(args(&["rts"]).unwrap(), vec![event(0.0, spawn(200, START))]);
        assert_eq!(
            args(&["rts", "--units", "1000"]).unwrap(),
            vec![event(0.0, spawn(1000, PAD))]
        );
        assert_eq!(args(&["rts", "--units", "0"]).unwrap(), Vec::<Event>::new());
        assert_eq!(
            args(&["rts", "--units", "1000", "--script", "5 wander"])
                .unwrap()
                .len(),
            2
        );
        for bad in [
            &["rts", "--units", "many"][..],
            &["rts", "--units", "20001"],
            &["rts", "--units"],
        ] {
            assert!(args(bad).unwrap_err().contains("--units"), "{bad:?}");
        }
        assert!(args(&["rts", "--script"]).unwrap_err().contains("--script"));
    }
}
