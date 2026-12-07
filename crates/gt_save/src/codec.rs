use serde::Serialize;
use serde::de::DeserializeOwned;

/// How a game's save becomes the text of a slot's file, and back.
pub trait SaveCodec<T>: Send + Sync + 'static {
    fn encode(&self, value: &T) -> String;
    /// The error says what is wrong with the text.
    fn decode(&self, text: &str) -> Result<T, String>;
}

/// Pretty-printed [RON](https://docs.rs/ron), for any serde type.
///
/// `encode` panics on a value RON can't write (a failing `Serialize`, or one
/// nested too deep), rather than hand back text that would replace a good save.
pub struct RonCodec;

impl<T: Serialize + DeserializeOwned> SaveCodec<T> for RonCodec {
    fn encode(&self, value: &T) -> String {
        ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::default())
            .expect("the save can be written as RON")
    }

    fn decode(&self, text: &str) -> Result<T, String> {
        ron::from_str(text).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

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
        let text = RonCodec.encode(&sample);
        assert!(text.lines().count() > 1, "not pretty: {text}");
        assert_eq!(RonCodec.decode(&text), Ok(sample));
        let garbage: Result<Sample, String> = RonCodec.decode("not ron");
        assert!(garbage.is_err());
    }
}
