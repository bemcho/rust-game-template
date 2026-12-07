#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Slot {
    /// The one the game saves into by itself, overwriting it.
    Autosave,
    /// The slots the player saves into by hand, numbered from 1.
    Player(u8),
}

impl Slot {
    pub fn file_name(self) -> String {
        match self {
            Self::Autosave => "autosave.txt".into(),
            Self::Player(number) => format!("save-{number}.txt"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_match_roadside() {
        assert_eq!(Slot::Autosave.file_name(), "autosave.txt");
        assert_eq!(Slot::Player(3).file_name(), "save-3.txt");
    }
}
