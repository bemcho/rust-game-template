//! Cut scenes: a reel of camera shots, letterboxed and captioned.

mod fade;
mod plugin;
mod reel;

pub use plugin::{
    Cutscene, CutsceneCamera, CutsceneEnded, CutsceneOverlay, CutscenePlaying, CutscenePlugin,
    CutsceneStyle, CutsceneSystems, Mark, Outcome, PlayCutscene, Shot, ShotStarted, SkipCutscene,
    StopCutscene, Words, cutscene_idle, cutscene_playing,
};
