use serde::Serialize;
use serde::de::DeserializeOwned;

/// How a game's save becomes the text of a slot's file, and back.
pub trait SaveCodec<T>: Send + Sync + 'static {
    /// The error says what could not be written.
    fn encode(&self, value: &T) -> Result<String, String>;
    /// The error says what is wrong with the text.
    fn decode(&self, text: &str) -> Result<T, String>;
}

/// Pretty-printed [RON](https://docs.rs/ron), for serde types.
///
/// RON only partly supports `flatten` and untagged, internally tagged and adjacently tagged enums.
#[derive(Clone, Copy, Debug, Default)]
pub struct RonCodec;

impl<T: Serialize + DeserializeOwned> SaveCodec<T> for RonCodec {
    fn encode(&self, value: &T) -> Result<String, String> {
        ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::default())
            .map_err(|error| error.to_string())
    }

    fn decode(&self, text: &str) -> Result<T, String> {
        ron::from_str(text).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use serde::ser::Error;
    use serde::{Deserialize, Serializer};

    use super::*;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Sample {
        hours: u32,
        name: String,
    }

    #[test]
    fn ron_codec_round_trips_and_rejects_garbage() {
        let sample = Sample {
            hours: 9,
            name: "first\nsecond".into(),
        };
        let text = RonCodec.encode(&sample).expect("written");
        assert!(text.lines().count() > 1, "not pretty: {text}");
        assert_eq!(RonCodec.decode(&text), Ok(sample));
        let garbage: Result<Sample, String> = RonCodec.decode("not ron");
        assert!(garbage.is_err());
    }

    /// A save RON can't write: its `Serialize` fails.
    #[derive(Deserialize)]
    struct Unwritable;

    impl Serialize for Unwritable {
        fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(Error::custom("the clock is not set"))
        }
    }

    #[test]
    fn ron_codec_reports_a_value_it_cannot_write() {
        let error = RonCodec.encode(&Unwritable).expect_err("not written");
        assert!(error.contains("the clock is not set"), "{error}");
    }
}
