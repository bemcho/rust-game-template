//! The Bevy side: the plugin, marks, shots and the systems that play a scene.

mod overlay;

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::time::common_conditions::paused;
use bevy::transform::TransformSystems;
use bevy::ui::UiSystems;

pub use overlay::CutsceneOverlay;
use overlay::{show_overlay, spawn_overlay};

use crate::reel::Reel;

/// Plays one scene at a time: moves every marked camera along its shots, and
/// says how each scene ended.
#[derive(Clone, Debug)]
pub struct CutscenePlugin {
    /// The letterbox, its words and the reel's timing.
    pub style: CutsceneStyle,
}

impl CutscenePlugin {
    /// The plugin with the default style.
    pub fn new() -> Self {
        Self {
            style: CutsceneStyle::default(),
        }
    }
}

impl Default for CutscenePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for CutscenePlugin {
    fn build(&self, app: &mut App) {
        if let Err(error) = self.style.validate() {
            panic!("CutscenePlugin: {error}");
        }
        app.add_message::<PlayCutscene>()
            .add_message::<SkipCutscene>()
            .add_message::<StopCutscene>()
            .add_message::<ShotStarted>()
            .add_message::<CutsceneEnded>()
            .init_resource::<Active>()
            .insert_resource(self.style.clone())
            .configure_sets(
                PostUpdate,
                (CutsceneSystems::Control, CutsceneSystems::Roll)
                    .chain()
                    .before(TransformSystems::Propagate)
                    // So that a new overlay or caption is laid out this frame.
                    // Without a `UiPlugin` these sets are empty.
                    .before(UiSystems::Prepare)
                    .before(UiSystems::Stack),
            )
            .add_systems(
                PostUpdate,
                (
                    // In the order the contract gives them: a stop ends what
                    // plays, a play starts the new scene, and a skip ends it.
                    (stop, play, skip).chain().in_set(CutsceneSystems::Control),
                    // The overlay shows the pose `roll` just placed.
                    (roll.run_if(not(paused)), show_overlay)
                        .chain()
                        .in_set(CutsceneSystems::Roll),
                ),
            );
    }
}

/// One text of the overlay: its font and its colour.
#[derive(Clone, Debug)]
pub struct Words {
    /// The font, its size, its weight and its smoothing.
    pub font: TextFont,
    /// The text's colour.
    pub colour: Color,
}

/// A scene's style: the letterbox's bars, the words on it and the reel's
/// timing. The default is the style every one of Roadside's scenes was made
/// with.
///
/// The plugin seeds this resource. Each scene takes a copy when it starts.
#[derive(Resource, Clone, Debug)]
pub struct CutsceneStyle {
    /// The top bar's share of the window height, 0 to 0.45.
    pub top_bar: f32,
    /// The bottom bar's share of the window height, 0 to 0.45.
    pub bottom_bar: f32,
    /// The bars' colour.
    pub bars: Color,
    /// The card's colour at full coverage.
    pub card_background: Color,
    /// The bottom caption's words.
    pub caption: Words,
    /// The card's words.
    pub card_text: Words,
    /// The skip hint's words.
    pub hint: Words,
    /// The skip hint's text; empty draws no hint.
    pub hint_text: String,
    /// Seconds a caption takes to fade in, from its shot's start.
    pub caption_fade: f32,
    /// How fast a card fades, per second; above zero.
    pub card_rate: f32,
    /// The overlay's global z index.
    pub z: i32,
}

impl Default for CutsceneStyle {
    fn default() -> Self {
        let words = |size: f32, colour: Color| Words {
            font: TextFont {
                font_size: FontSize::VMin(size),
                ..default()
            },
            colour,
        };
        Self {
            top_bar: 0.11,
            bottom_bar: 0.15,
            bars: Color::BLACK,
            card_background: Color::BLACK,
            caption: words(2.9, Color::srgb(0.93, 0.92, 0.86)),
            card_text: words(3.2, Color::srgb(0.85, 0.84, 0.8)),
            hint: words(1.6, Color::srgba(0.6, 0.6, 0.6, 0.7)),
            hint_text: String::new(),
            caption_fade: 0.5,
            card_rate: 4.0,
            z: 950,
        }
    }
}

impl CutsceneStyle {
    /// Why the style cannot be used, naming the field, or `Ok` if it can: the
    /// bars within 0 to 0.45 of the window, the fade at least 0, the card rate
    /// above 0, and every number finite.
    pub fn validate(&self) -> Result<(), String> {
        let bars = |name: &str, share: f32| {
            (0.0..=0.45).contains(&share).then_some(()).ok_or_else(|| {
                format!("CutsceneStyle.{name} must be finite, from 0.0 to 0.45, but is {share}")
            })
        };
        bars("top_bar", self.top_bar)?;
        bars("bottom_bar", self.bottom_bar)?;
        if !(self.caption_fade.is_finite() && self.caption_fade >= 0.0) {
            return Err(format!(
                "CutsceneStyle.caption_fade must be finite and at least 0, but is {}",
                self.caption_fade
            ));
        }
        if !(self.card_rate.is_finite() && self.card_rate > 0.0) {
            return Err(format!(
                "CutsceneStyle.card_rate must be finite and above 0, but is {}",
                self.card_rate
            ));
        }
        Ok(())
    }
}

/// Marks a camera a cut scene moves. The pose is written to its `Transform`, so
/// the camera must have no transformed parent.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CutsceneCamera;

/// Where a shot's camera stands or looks: a point, or a spot kept beside an
/// actor as it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// The actor the mark keeps beside; `None` for a fixed point.
    pub on: Option<Entity>,
    /// The offset from the actor's place, or the point itself.
    pub offset: Vec3,
}

impl Mark {
    /// A fixed point in the world.
    pub fn at(point: Vec3) -> Mark {
        Mark {
            on: None,
            offset: point,
        }
    }

    /// A spot `offset` from an actor's place, kept beside the actor as it moves.
    pub fn on(entity: Entity, offset: Vec3) -> Mark {
        Mark {
            on: Some(entity),
            offset,
        }
    }
}

/// One shot: the camera eases from the first eye and look to the second.
#[derive(Clone, Debug)]
pub struct Shot {
    /// Seconds on screen.
    pub seconds: f32,
    /// Where the camera stands, at the shot's start and at its end.
    pub eye: [Mark; 2],
    /// What the camera looks at, at the shot's start and at its end.
    pub look: [Mark; 2],
    /// The words shown with the shot.
    pub caption: String,
    /// A black card over the view, its caption in the middle.
    pub card: bool,
}

impl Shot {
    /// A shot that eases from one eye and look to another.
    pub fn moving(seconds: f32, eye: [Mark; 2], look: [Mark; 2]) -> Shot {
        Shot {
            seconds,
            eye,
            look,
            caption: String::new(),
            card: false,
        }
    }

    /// A shot on which the camera does not move.
    pub fn held(seconds: f32, eye: Mark, look: Mark) -> Shot {
        Shot::moving(seconds, [eye; 2], [look; 2])
    }

    /// The words shown with this shot.
    pub fn saying(self, caption: impl Into<String>) -> Shot {
        Shot {
            caption: caption.into(),
            ..self
        }
    }

    /// A black card, its caption in the middle.
    pub fn card(self) -> Shot {
        Shot { card: true, ..self }
    }
}

/// A scene: its name, for the messages, and its shots, in turn.
#[derive(Clone, Debug)]
pub struct Cutscene {
    /// The scene's name, which every message about it carries.
    pub name: String,
    /// Its shots, in turn.
    pub shots: Vec<Shot>,
}

/// Play this scene, replacing the one playing.
///
/// One frame's control messages apply as stop, then play, then skip: a stop and
/// a play in the same frame end the old scene `Stopped` and play the new one,
/// and a skip in that frame ends the new one at once.
#[derive(Message, Clone, Debug)]
pub struct PlayCutscene(pub Cutscene);

/// End the scene playing early, where it stands: a skip key.
///
/// With no scene playing it does nothing. It applies after a [`PlayCutscene`]
/// of the same frame, so that scene is skipped too.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct SkipCutscene;

/// End the scene playing early, where it stands: the game is done with it.
///
/// With no scene playing it is ignored. It applies before this frame's
/// [`PlayCutscene`], so a stop and a play together end the old scene `Stopped`
/// and play the new one.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct StopCutscene;

/// A shot of the scene began, `shot` counting from 0.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct ShotStarted {
    /// The scene's name.
    pub name: String,
    /// The shot's index.
    pub shot: usize,
}

/// The scene is over, for this reason. Every scene sends exactly one.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct CutsceneEnded {
    /// The scene's name.
    pub name: String,
    /// Why it ended.
    pub outcome: Outcome,
}

/// Why a scene ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Its last shot ran out.
    Finished,
    /// A [`SkipCutscene`] ended it early.
    Skipped,
    /// A [`StopCutscene`] ended it early.
    Stopped,
    /// A [`PlayCutscene`] started another scene over it.
    Replaced,
    /// No [`CutsceneCamera`] with a `Transform` was left to move.
    LostCamera,
    /// The scene could not be played; the one playing, if any, went on.
    Refused,
}

/// The scene playing, readable by the game after [`CutsceneSystems::Roll`].
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct CutscenePlaying {
    /// The scene's name.
    pub name: String,
    /// The shot on screen.
    pub shot: usize,
    /// Seconds since the scene began.
    pub elapsed: f32,
    /// Where the camera stands.
    pub eye: Vec3,
    /// What the camera looks at.
    pub look: Vec3,
}

/// A run condition for what must stop while a scene plays: the game's camera
/// rig, its input readers, its orders.
pub fn cutscene_idle() -> impl SystemCondition<()> {
    not(resource_exists::<CutscenePlaying>)
}

/// A run condition for what follows a scene: its own effects, its skip key.
pub fn cutscene_playing() -> impl SystemCondition<()> {
    not(cutscene_idle())
}

/// The plugin's system sets, in `PostUpdate` before transform propagation and
/// before the UI is laid out. `Control` reads the messages and places a scene's
/// first pose; `Roll` moves the camera along it. Hold `Roll`, or pause
/// `Time<Virtual>`, to pause a scene: `Control` goes on playing, skipping and
/// stopping.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CutsceneSystems {
    /// Plays, skips and stops the scenes the messages ask for.
    Control,
    /// Moves every marked camera along the reel, draws the overlay and ends the
    /// scene it runs out.
    Roll,
}

/// The run playing, if any. Always present.
#[derive(Resource, Default)]
pub(crate) struct Active(pub Option<Run>);

/// One scene being played: its shots, how far it is, and where its marks were
/// last seen.
pub(crate) struct Run {
    scene: Cutscene,
    reel: Reel,
    style: CutsceneStyle,
    /// Every anchor of every shot's last known place, held when the actor is
    /// gone.
    anchors: HashMap<Entity, Vec3>,
    /// The letterbox this scene draws, with its children.
    overlay: Entity,
}

/// Ends the run playing, if any: one [`CutsceneEnded`], the run gone and
/// [`CutscenePlaying`] removed. The one place a run ends.
pub(crate) fn end(
    commands: &mut Commands,
    active: &mut Active,
    ended: &mut MessageWriter<CutsceneEnded>,
    outcome: Outcome,
) {
    let Some(run) = active.0.take() else {
        return;
    };
    ended.write(CutsceneEnded {
        name: run.scene.name,
        outcome,
    });
    // The letterbox goes in the frame the scene ends, whatever the outcome. It
    // is despawned quietly: the game may have removed it first.
    commands.entity(run.overlay).try_despawn();
    commands.remove_resource::<CutscenePlaying>();
}

/// Plays the scenes the messages ask for, checking each first: a scene that
/// cannot play is refused and leaves the one playing as it is.
fn play(
    mut commands: Commands,
    style: Res<CutsceneStyle>,
    mut active: ResMut<Active>,
    marks: Query<&GlobalTransform>,
    mut cameras: Query<&mut Transform, With<CutsceneCamera>>,
    mut plays: MessageReader<PlayCutscene>,
    (mut started, mut ended): (MessageWriter<ShotStarted>, MessageWriter<CutsceneEnded>),
) {
    for PlayCutscene(scene) in plays.read() {
        let reason = if cameras.is_empty() {
            Some("no CutsceneCamera with a Transform".to_string())
        } else {
            refusal(scene, |anchor| marks.get(anchor).is_ok())
        };
        if let Some(reason) = reason.or_else(|| style.validate().err()) {
            warn!("Cutscene: {} refused: {reason}", scene.name);
            ended.write(CutsceneEnded {
                name: scene.name.clone(),
                outcome: Outcome::Refused,
            });
            continue;
        }
        if active.0.is_some() {
            end(&mut commands, &mut active, &mut ended, Outcome::Replaced);
        }
        let mut anchors = HashMap::new();
        // Every anchor is read now, not only the first shot's, so that one gone
        // before its shot is reached still has a place.
        remember(scene, &marks, &mut anchors);
        // The first pose is the first shot's start: `Reel::progress` is not
        // asked for it, as a zero-length shot at age 0 would divide by zero.
        let (eye, look) = aim(&scene.shots[0], 0.0, &anchors);
        let steps = scene
            .shots
            .iter()
            .map(|shot| (shot.seconds, shot.card))
            .collect::<Vec<_>>();
        let overlay = spawn_overlay(&mut commands, &style);
        active.0 = Some(Run {
            scene: scene.clone(),
            reel: Reel::new(&steps),
            style: style.clone(),
            anchors,
            overlay,
        });
        commands.insert_resource(CutscenePlaying {
            name: scene.name.clone(),
            shot: 0,
            elapsed: 0.0,
            eye,
            look,
        });
        started.write(ShotStarted {
            name: scene.name.clone(),
            shot: 0,
        });
        place_cameras(&mut cameras, eye, look);
    }
}

/// Ends the scene playing, if any, where it stands.
fn skip(
    mut commands: Commands,
    mut active: ResMut<Active>,
    mut skips: MessageReader<SkipCutscene>,
    mut ended: MessageWriter<CutsceneEnded>,
) {
    for _ in skips.read() {
        end(&mut commands, &mut active, &mut ended, Outcome::Skipped);
    }
}

/// Ends the scene playing, if any, where it stands.
fn stop(
    mut commands: Commands,
    mut active: ResMut<Active>,
    mut stops: MessageReader<StopCutscene>,
    mut ended: MessageWriter<CutsceneEnded>,
) {
    for _ in stops.read() {
        end(&mut commands, &mut active, &mut ended, Outcome::Stopped);
    }
}

/// Rolls the reel on by this frame, moving every marked camera along the shot
/// on screen, and ends the scene once the reel runs out or a camera is lost.
fn roll(
    (time, mut playing): (Res<Time>, Option<ResMut<CutscenePlaying>>),
    marks: Query<&GlobalTransform>,
    mut cameras: Query<&mut Transform, With<CutsceneCamera>>,
    (mut started, mut ended): (MessageWriter<ShotStarted>, MessageWriter<CutsceneEnded>),
    (mut active, mut commands): (ResMut<Active>, Commands),
) {
    let outcome = match active.0.as_mut() {
        Some(run) => step(
            run,
            time.delta_secs(),
            &marks,
            &mut cameras,
            &mut playing,
            &mut started,
        ),
        None => return,
    };
    if let Some(outcome) = outcome {
        end(&mut commands, &mut active, &mut ended, outcome);
    }
}

/// One frame of the run: the shots begun, the pose, and how the scene ended,
/// if it did.
fn step(
    run: &mut Run,
    dt: f32,
    marks: &Query<&GlobalTransform>,
    cameras: &mut Query<&mut Transform, With<CutsceneCamera>>,
    playing: &mut Option<ResMut<CutscenePlaying>>,
    started: &mut MessageWriter<ShotStarted>,
) -> Option<Outcome> {
    if cameras.is_empty() {
        warn!("Cutscene: {} lost its camera", run.scene.name);
        return Some(Outcome::LostCamera);
    }
    // The anchors move with their actors whether or not their shot is on
    // screen, so a later shot finds them where they were last seen.
    for (actor, place) in run.anchors.iter_mut() {
        if let Ok(now) = marks.get(*actor) {
            *place = now.translation();
        }
    }
    // Every frame adds its time, the first included, as Roadside's did.
    for shot in run.reel.advance(dt, run.style.card_rate) {
        started.write(ShotStarted {
            name: run.scene.name.clone(),
            shot,
        });
    }
    let Some(index) = run.reel.index() else {
        // The camera keeps last frame's pose, as in Roadside.
        return Some(Outcome::Finished);
    };
    let (eye, look) = aim(&run.scene.shots[index], run.reel.progress(), &run.anchors);
    place_cameras(cameras, eye, look);
    if let Some(playing) = playing.as_mut() {
        **playing = CutscenePlaying {
            name: run.scene.name.clone(),
            shot: index,
            elapsed: run.reel.elapsed(),
            eye,
            look,
        };
    }
    None
}

/// Where a shot's camera stands and looks, `t` of the way eased along it.
fn aim(shot: &Shot, t: f32, anchors: &HashMap<Entity, Vec3>) -> (Vec3, Vec3) {
    let eye = place(shot.eye[0], anchors).lerp(place(shot.eye[1], anchors), t);
    let look = place(shot.look[0], anchors).lerp(place(shot.look[1], anchors), t);
    (eye, look)
}

/// Every anchor of the scene's place, read from the world now.
fn remember(
    scene: &Cutscene,
    marks: &Query<&GlobalTransform>,
    anchors: &mut HashMap<Entity, Vec3>,
) {
    let actors = scene
        .shots
        .iter()
        .flat_map(|shot| shot.eye.iter().chain(&shot.look))
        .filter_map(|mark| mark.on);
    for actor in actors {
        anchors
            .entry(actor)
            .or_insert_with(|| world_place(actor, marks));
    }
}

/// Where an actor is in the world; the origin if the world does not know it.
fn world_place(actor: Entity, marks: &Query<&GlobalTransform>) -> Vec3 {
    marks
        .get(actor)
        .map_or(Vec3::ZERO, |place| place.translation())
}

/// Where a mark stands: an actor's last known place plus the offset, or a fixed
/// point. An actor that is gone holds its last known place rather than throwing
/// the camera to the world origin.
fn place(mark: Mark, anchors: &HashMap<Entity, Vec3>) -> Vec3 {
    let Some(actor) = mark.on else {
        return mark.offset;
    };
    anchors.get(&actor).copied().unwrap_or(Vec3::ZERO) + mark.offset
}

/// Puts every marked camera at a pose.
fn place_cameras(cameras: &mut Query<&mut Transform, With<CutsceneCamera>>, eye: Vec3, look: Vec3) {
    let pose = Transform::from_translation(eye).looking_at(look, Vec3::Y);
    for mut camera in cameras {
        camera.set_if_neq(pose);
    }
}

/// Why a scene cannot be played, naming the shot at fault, or `None` if it can.
/// `has_anchor` says whether a marked actor is in the world.
fn refusal(scene: &Cutscene, has_anchor: impl Fn(Entity) -> bool) -> Option<String> {
    if scene.shots.is_empty() {
        return Some("it has no shots".to_string());
    }
    for (index, shot) in scene.shots.iter().enumerate() {
        if !shot.seconds.is_finite() || shot.seconds < 0.0 {
            return Some(format!(
                "shot {index}: its seconds are {}, not finite and at least 0",
                shot.seconds
            ));
        }
        for mark in shot.eye.iter().chain(&shot.look) {
            if !mark.offset.is_finite() {
                return Some(format!(
                    "shot {index}: its offset {:?} is not finite",
                    mark.offset
                ));
            }
            if let Some(anchor) = mark.on
                && !has_anchor(anchor)
            {
                return Some(format!(
                    "shot {index}: its anchor {anchor} has no GlobalTransform"
                ));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::{TimeUpdateStrategy, Virtual};

    use super::overlay::{Card, CardText, Subtitle};
    use super::*;

    /// One frame of the test's clock: a binary fraction, so shot boundaries are
    /// exact.
    const FRAME: Duration = Duration::from_millis(125);
    const STEP: f32 = 0.125;

    /// Every message the plugin sent, collected each frame so that none expires
    /// unread.
    #[derive(Resource, Default)]
    struct Seen {
        started: Vec<ShotStarted>,
        ended: Vec<CutsceneEnded>,
    }

    fn collect(
        mut seen: ResMut<Seen>,
        mut started: MessageReader<ShotStarted>,
        mut ended: MessageReader<CutsceneEnded>,
    ) {
        seen.started.extend(started.read().cloned());
        seen.ended.extend(ended.read().cloned());
    }

    /// A headless app whose every update is one frame long.
    fn app() -> App {
        app_with(CutscenePlugin::new())
    }

    /// The same app, with a plugin of its own.
    fn app_with(plugin: CutscenePlugin) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, plugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .init_resource::<Seen>()
            // After the plugin's own systems, so a frame's messages are seen the
            // moment its update is over.
            .add_systems(Last, collect);
        // Bevy's first update only starts the clock: its delta is 0. Warm it up
        // until a whole frame has gone by, so that every later update adds one.
        for _ in 0..4 {
            app.update();
            if app.world().resource::<Time>().delta_secs() == STEP {
                return app;
            }
        }
        panic!("the clock never reached a frame");
    }

    fn run(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
        }
    }

    /// A camera a scene moves.
    fn camera(app: &mut App) -> Entity {
        app.world_mut()
            .spawn((CutsceneCamera, Transform::default()))
            .id()
    }

    /// Plays the scene, then lets its first frame go by.
    fn play(app: &mut App, scene: Cutscene) {
        app.world_mut().write_message(PlayCutscene(scene));
        app.update();
    }

    fn started(app: &App) -> Vec<usize> {
        app.world()
            .resource::<Seen>()
            .started
            .iter()
            .map(|message| message.shot)
            .collect()
    }

    fn started_messages(app: &App) -> Vec<ShotStarted> {
        app.world().resource::<Seen>().started.clone()
    }

    fn ended(app: &App) -> Vec<CutsceneEnded> {
        app.world().resource::<Seen>().ended.clone()
    }

    fn playing(app: &App) -> CutscenePlaying {
        app.world().resource::<CutscenePlaying>().clone()
    }

    fn pose_of(app: &App, camera: Entity) -> Transform {
        *app.world()
            .entity(camera)
            .get::<Transform>()
            .expect("a camera transform")
    }

    fn pose(eye: Vec3, look: Vec3) -> Transform {
        Transform::from_translation(eye).looking_at(look, Vec3::Y)
    }

    fn close(actual: &Transform, expected: &Transform) -> bool {
        actual.translation.distance(expected.translation) < 1e-4
            && same_rotation(actual.rotation, expected.rotation)
    }

    /// `q` and `-q` are the same rotation, so align their signs and compare the
    /// components, which `angle_between`'s arc cosine cannot do reliably.
    fn same_rotation(a: Quat, b: Quat) -> bool {
        let b = if a.dot(b) < 0.0 { -b } else { b };
        (Vec4::from(a) - Vec4::from(b)).abs().max_element() < 1e-4
    }

    fn at(x: f32, y: f32, z: f32) -> Mark {
        Mark::at(Vec3::new(x, y, z))
    }

    /// The one entity with `C`.
    fn one<C: Component>(app: &mut App) -> Entity {
        let mut query = app.world_mut().query_filtered::<Entity, With<C>>();
        let found = query.iter(app.world()).collect::<Vec<_>>();
        assert_eq!(found.len(), 1, "one {}", std::any::type_name::<C>());
        found[0]
    }

    /// How many entities have `C`.
    fn count<C: Component>(app: &mut App) -> usize {
        let mut query = app.world_mut().query_filtered::<Entity, With<C>>();
        query.iter(app.world()).count()
    }

    fn node_of(app: &App, entity: Entity) -> Node {
        app.world()
            .entity(entity)
            .get::<Node>()
            .expect("a node")
            .clone()
    }

    fn children_of(app: &App, entity: Entity) -> Vec<Entity> {
        app.world()
            .entity(entity)
            .get::<Children>()
            .map(|children| children.to_vec())
            .unwrap_or_default()
    }

    fn text_of(app: &App, entity: Entity) -> String {
        app.world()
            .entity(entity)
            .get::<Text>()
            .expect("text")
            .0
            .clone()
    }

    fn text_colour_of(app: &App, entity: Entity) -> Color {
        app.world()
            .entity(entity)
            .get::<TextColor>()
            .expect("a text colour")
            .0
    }

    fn background_of(app: &App, entity: Entity) -> Color {
        app.world()
            .entity(entity)
            .get::<BackgroundColor>()
            .expect("a background")
            .0
    }

    /// A text's colour's alpha.
    fn text_alpha_of(app: &App, entity: Entity) -> f32 {
        text_colour_of(app, entity).alpha()
    }

    /// A background's alpha.
    fn alpha_of(app: &App, entity: Entity) -> f32 {
        background_of(app, entity).alpha()
    }

    /// A text's size in `VMin`.
    fn vmin(app: &App, entity: Entity) -> f32 {
        let font = app
            .world()
            .entity(entity)
            .get::<TextFont>()
            .expect("a font");
        match font.font_size {
            FontSize::VMin(size) => size,
            other => panic!("not a VMin size: {other:?}"),
        }
    }

    fn percent(value: Val) -> f32 {
        match value {
            Val::Percent(percent) => percent,
            other => panic!("not a percentage: {other:?}"),
        }
    }

    fn z_index_of(app: &App, entity: Entity) -> i32 {
        app.world()
            .entity(entity)
            .get::<ZIndex>()
            .expect("a z index")
            .0
    }

    fn global_z_of(app: &App, entity: Entity) -> i32 {
        app.world()
            .entity(entity)
            .get::<GlobalZIndex>()
            .expect("a global z index")
            .0
    }

    fn end_of(name: &str, outcome: Outcome) -> CutsceneEnded {
        CutsceneEnded {
            name: name.to_string(),
            outcome,
        }
    }

    /// Two one-second shots: an eased move, then a held look back at the origin.
    fn two() -> Cutscene {
        Cutscene {
            name: "two".to_string(),
            shots: vec![
                Shot::moving(
                    1.0,
                    [at(0.0, 10.0, 10.0), at(10.0, 10.0, 10.0)],
                    [at(0.0, 0.0, 0.0), at(10.0, 0.0, 0.0)],
                ),
                Shot::held(1.0, at(0.0, 50.0, 0.0), at(0.0, 0.0, -1.0)),
            ],
        }
    }

    #[test]
    fn poses_follow_the_reel() {
        let mut app = app();
        let camera = camera(&mut app);
        play(&mut app, two());
        assert!((playing(&app).elapsed - STEP).abs() < 1e-6, "one frame in");
        // 10 * smoothstep(0.125).
        let eased = playing(&app).eye.x;
        assert!((eased - 0.4296875).abs() < 1e-5, "eased a tenth: {eased}");
        assert_eq!(started(&app), [0]);

        // 3 more updates (0.5 s): halfway along the first shot.
        run(&mut app, 3);
        let halfway = pose(Vec3::new(5.0, 10.0, 10.0), Vec3::new(5.0, 0.0, 0.0));
        assert!(
            close(&pose_of(&app, camera), &halfway),
            "{:?}",
            pose_of(&app, camera)
        );

        // 4 more (1.0 s): the second shot, held.
        run(&mut app, 4);
        assert_eq!(started(&app), [0, 1]);
        let held = pose(Vec3::new(0.0, 50.0, 0.0), Vec3::new(0.0, 0.0, -1.0));
        assert!(
            close(&pose_of(&app, camera), &held),
            "{:?}",
            pose_of(&app, camera)
        );

        // 4 more (1.5 s): a held shot does not move.
        run(&mut app, 4);
        assert!(close(&pose_of(&app, camera), &held));

        // 4 more (2.0 s): over, the camera on last frame's pose.
        run(&mut app, 4);
        assert_eq!(ended(&app), [end_of("two", Outcome::Finished)]);
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
        assert!(close(&pose_of(&app, camera), &held), "the last pose stays");

        // Nothing more is sent.
        run(&mut app, 3);
        assert_eq!(ended(&app), [end_of("two", Outcome::Finished)]);
    }

    #[test]
    fn every_shot_starts_once_and_in_order() {
        let mut app = app();
        camera(&mut app);
        play(
            &mut app,
            Cutscene {
                name: "quick".to_string(),
                shots: vec![
                    Shot::held(1.0, at(0.0, 1.0, 0.0), at(0.0, 0.0, 0.0)),
                    Shot::held(0.0, at(2.0, 1.0, 0.0), at(2.0, 0.0, 0.0)),
                    Shot::held(1.0, at(4.0, 1.0, 0.0), at(4.0, 0.0, 0.0)),
                ],
            },
        );
        assert_eq!(started(&app), [0]);
        // 7 more updates (1.0 s): the zero-length shot and the next in one frame.
        run(&mut app, 7);
        assert_eq!(started(&app), [0, 1, 2]);
        run(&mut app, 8);
        assert_eq!(started(&app), [0, 1, 2], "each shot starts once");
        assert_eq!(ended(&app), [end_of("quick", Outcome::Finished)]);
    }

    #[test]
    fn a_long_frame_passes_short_shots_in_the_start_frame() {
        let mut app = app();
        camera(&mut app);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            250,
        )));
        play(
            &mut app,
            Cutscene {
                name: "short".to_string(),
                shots: vec![
                    Shot::held(0.1, at(0.0, 1.0, 0.0), at(0.0, 0.0, 0.0)),
                    Shot::held(0.1, at(1.0, 1.0, 0.0), at(1.0, 0.0, 0.0)),
                    Shot::held(1.0, at(2.0, 1.0, 0.0), at(2.0, 0.0, 0.0)),
                ],
            },
        );
        assert_eq!(started(&app), [0, 1, 2]);
        assert_eq!(playing(&app).shot, 2);
    }

    #[test]
    fn a_scene_of_zero_length_shots_finishes_at_once() {
        let mut app = app();
        let camera = camera(&mut app);
        play(
            &mut app,
            Cutscene {
                name: "zeros".to_string(),
                shots: vec![
                    Shot::held(0.0, at(1.0, 1.0, 1.0), at(0.0, 0.0, 0.0)),
                    Shot::held(0.0, at(2.0, 2.0, 2.0), at(0.0, 0.0, 0.0)),
                ],
            },
        );
        assert_eq!(started(&app), [0, 1]);
        assert_eq!(ended(&app), [end_of("zeros", Outcome::Finished)]);
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
        // The pose `Control` placed for shot 0, which the end left alone.
        let first = pose(Vec3::new(1.0, 1.0, 1.0), Vec3::ZERO);
        assert!(
            close(&pose_of(&app, camera), &first),
            "{:?}",
            pose_of(&app, camera)
        );
    }

    #[test]
    fn the_first_pose_is_placed_at_progress_zero() {
        #[derive(Resource)]
        struct Go(bool);

        // A scene that opens with a zero-length shot, its `Roll` held: only
        // `Control` places the pose, at age 0, where `Reel::progress` would
        // divide 0 by 0.
        let mut app = app();
        let camera = camera(&mut app);
        app.insert_resource(Go(false))
            .configure_sets(PostUpdate, CutsceneSystems::Roll.run_if(|go: Res<Go>| go.0));
        play(
            &mut app,
            Cutscene {
                name: "zeros".to_string(),
                shots: vec![
                    Shot::held(0.0, at(1.0, 1.0, 1.0), at(0.0, 0.0, 0.0)),
                    Shot::held(1.0, at(2.0, 2.0, 2.0), at(0.0, 0.0, 0.0)),
                ],
            },
        );
        let placed = pose_of(&app, camera);
        assert!(
            placed.translation.is_finite() && placed.rotation.is_finite(),
            "{placed:?}"
        );
        assert!(close(&placed, &pose(Vec3::new(1.0, 1.0, 1.0), Vec3::ZERO)));
        let run = playing(&app);
        assert!(run.eye.is_finite() && run.look.is_finite(), "{run:?}");
        assert_eq!((run.shot, run.elapsed), (0, 0.0));
    }

    #[test]
    fn a_mark_follows_its_actor() {
        let mut app = app();
        camera(&mut app);
        let actor = app.world_mut().spawn(Transform::default()).id();
        play(
            &mut app,
            Cutscene {
                name: "follow".to_string(),
                shots: vec![Shot::held(
                    5.0,
                    at(0.0, 10.0, 10.0),
                    Mark::on(actor, Vec3::Y),
                )],
            },
        );
        assert!(playing(&app).look.distance(Vec3::Y) < 1e-4);

        // The actor moves; the mark reads its place after one propagation.
        app.world_mut()
            .entity_mut(actor)
            .insert(Transform::from_xyz(5.0, 0.0, 0.0));
        run(&mut app, 2);
        let want = Vec3::new(5.0, 1.0, 0.0);
        assert!(
            playing(&app).look.distance(want) < 1e-4,
            "{:?}",
            playing(&app)
        );
    }

    #[test]
    fn a_despawned_actor_holds_its_last_place() {
        let mut app = app();
        camera(&mut app);
        let actor = app
            .world_mut()
            .spawn(Transform::from_xyz(5.0, 0.0, 0.0))
            .id();
        play(
            &mut app,
            Cutscene {
                name: "gone".to_string(),
                shots: vec![Shot::held(
                    5.0,
                    at(0.0, 10.0, 10.0),
                    Mark::on(actor, Vec3::Y),
                )],
            },
        );
        run(&mut app, 2);
        let want = Vec3::new(5.0, 1.0, 0.0);
        assert!(playing(&app).look.distance(want) < 1e-4, "before it goes");

        app.world_mut().entity_mut(actor).despawn();
        for frame in 0..5 {
            app.update();
            let look = playing(&app).look;
            assert!(
                look.distance(want) < 1e-4,
                "held at frame {frame}: {look:?}"
            );
        }
        run(&mut app, 33);
        assert_eq!(ended(&app), [end_of("gone", Outcome::Finished)]);
    }

    #[test]
    fn an_anchor_despawned_before_its_shot_holds_its_place() {
        let mut app = app();
        camera(&mut app);
        let actor = app
            .world_mut()
            .spawn(Transform::from_xyz(5.0, 0.0, 0.0))
            .id();
        // Let the actor's global place settle before the scene reads it.
        app.update();
        play(
            &mut app,
            Cutscene {
                name: "late".to_string(),
                shots: vec![
                    Shot::held(1.0, at(0.0, 10.0, 10.0), at(0.0, 0.0, 0.0)),
                    Shot::held(1.0, at(0.0, 10.0, 10.0), Mark::on(actor, Vec3::Y)),
                ],
            },
        );
        app.world_mut().entity_mut(actor).despawn();
        run(&mut app, 8);
        assert_eq!(started(&app), [0, 1], "the second shot is on screen");
        let want = Vec3::new(5.0, 1.0, 0.0);
        assert!(
            playing(&app).look.distance(want) < 1e-4,
            "held where it was last seen: {:?}",
            playing(&app)
        );
    }

    #[test]
    fn bad_scenes_are_refused_and_change_nothing() {
        let mut app = app();
        let camera = camera(&mut app);
        let before = pose_of(&app, camera);
        let anchor = app.world_mut().spawn(Transform::default()).id();
        app.world_mut().entity_mut(anchor).despawn();
        let good = Shot::held(1.0, at(0.0, 1.0, 0.0), at(0.0, 0.0, 0.0));
        let nan = Mark::at(Vec3::new(f32::NAN, 0.0, 0.0));
        let scenes = [
            ("empty", Vec::new()),
            ("nan", vec![Shot::held(1.0, nan, at(0.0, 0.0, 0.0))]),
            (
                "negative",
                vec![Shot::held(-1.0, at(0.0, 1.0, 0.0), at(0.0, 0.0, 0.0))],
            ),
            (
                "endless",
                vec![Shot::held(
                    f32::INFINITY,
                    at(0.0, 1.0, 0.0),
                    at(0.0, 0.0, 0.0),
                )],
            ),
            (
                "gone",
                vec![
                    good,
                    Shot::held(1.0, at(0.0, 1.0, 0.0), Mark::on(anchor, Vec3::Y)),
                ],
            ),
        ];
        for (name, shots) in scenes {
            let seen = ended(&app).len();
            app.world_mut().write_message(PlayCutscene(Cutscene {
                name: name.to_string(),
                shots,
            }));
            app.update();
            assert_eq!(
                ended(&app)[seen..].to_vec(),
                [end_of(name, Outcome::Refused)],
                "{name}"
            );
            assert!(
                app.world().get_resource::<CutscenePlaying>().is_none(),
                "{name} starts nothing"
            );
            assert!(
                close(&pose_of(&app, camera), &before),
                "{name} leaves the camera"
            );
        }

        // Without a camera there is nothing to move, so the scene is refused too.
        app.world_mut().entity_mut(camera).despawn();
        let seen = ended(&app).len();
        app.world_mut().write_message(PlayCutscene(Cutscene {
            name: "blind".to_string(),
            shots: vec![Shot::held(1.0, at(0.0, 1.0, 0.0), at(0.0, 0.0, 0.0))],
        }));
        app.update();
        assert_eq!(
            ended(&app)[seen..].to_vec(),
            [end_of("blind", Outcome::Refused)]
        );
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
    }

    #[test]
    fn a_refusal_names_the_shot() {
        let ok = Shot::held(1.0, at(0.0, 1.0, 0.0), at(0.0, 0.0, 0.0));
        let marked = Shot::held(
            1.0,
            at(0.0, 1.0, 0.0),
            Mark::on(Entity::PLACEHOLDER, Vec3::Y),
        );
        let nan = Shot::held(
            1.0,
            Mark::at(Vec3::new(f32::NAN, 0.0, 0.0)),
            at(0.0, 0.0, 0.0),
        );
        let scene = |shots: Vec<Shot>| Cutscene {
            name: "bad".to_string(),
            shots,
        };
        let missing = |shots| refusal(&scene(shots), |_| false).expect("refused");

        assert!(missing(Vec::new()).contains("no shots"));
        let reason = missing(vec![ok.clone(), marked.clone()]);
        assert!(reason.contains("shot 1"), "{reason}");
        let reason = missing(vec![nan]);
        assert!(reason.contains("shot 0"), "{reason}");
        let reason = missing(vec![Shot::held(-1.0, at(0.0, 1.0, 0.0), at(0.0, 0.0, 0.0))]);
        assert!(reason.contains("shot 0"), "{reason}");
        let reason = missing(vec![Shot::held(
            f32::INFINITY,
            at(0.0, 1.0, 0.0),
            at(0.0, 0.0, 0.0),
        )]);
        assert!(reason.contains("shot 0"), "{reason}");

        assert_eq!(refusal(&scene(vec![ok, marked]), |_| true), None);
    }

    #[test]
    fn a_refused_scene_leaves_the_one_playing() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two());
        run(&mut app, 2);
        app.world_mut().write_message(PlayCutscene(Cutscene {
            name: "empty".to_string(),
            shots: Vec::new(),
        }));
        app.update();
        assert_eq!(ended(&app), [end_of("empty", Outcome::Refused)]);
        assert_eq!(playing(&app).name, "two", "the run goes on");
    }

    #[test]
    fn a_skip_ends_the_scene_where_it_stands() {
        let mut app = app();
        let camera = camera(&mut app);
        play(&mut app, two());
        run(&mut app, 3);
        app.world_mut().write_message(SkipCutscene);
        app.update();
        assert_eq!(ended(&app), [end_of("two", Outcome::Skipped)]);
        assert!(!started(&app).contains(&1), "the second shot never starts");
        // `Control` ends the scene before `Roll` could move the camera.
        let left = pose(Vec3::new(5.0, 10.0, 10.0), Vec3::new(5.0, 0.0, 0.0));
        assert!(
            close(&pose_of(&app, camera), &left),
            "{:?}",
            pose_of(&app, camera)
        );
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
    }

    #[test]
    fn a_skip_in_the_first_frame() {
        let mut app = app();
        camera(&mut app);
        app.world_mut().write_message(PlayCutscene(two()));
        app.world_mut().write_message(SkipCutscene);
        app.update();
        assert_eq!(started(&app), [0], "shot 0 began before the skip");
        assert_eq!(ended(&app), [end_of("two", Outcome::Skipped)]);
    }

    #[test]
    fn a_stop_ends_the_scene_where_it_stands() {
        let mut app = app();
        let camera = camera(&mut app);
        play(&mut app, two());
        run(&mut app, 3);
        app.world_mut().write_message(StopCutscene);
        app.update();
        assert_eq!(ended(&app), [end_of("two", Outcome::Stopped)]);
        assert!(!started(&app).contains(&1));
        let left = pose(Vec3::new(5.0, 10.0, 10.0), Vec3::new(5.0, 0.0, 0.0));
        assert!(close(&pose_of(&app, camera), &left));
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
    }

    #[test]
    fn a_new_scene_replaces_the_old() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two());
        run(&mut app, 3);
        let seen = started(&app).len();
        app.world_mut().write_message(PlayCutscene(Cutscene {
            name: "b".to_string(),
            ..two()
        }));
        app.update();
        assert_eq!(ended(&app), [end_of("two", Outcome::Replaced)]);
        assert_eq!(playing(&app).name, "b");
        assert_eq!(
            started_messages(&app)[seen..].to_vec(),
            [ShotStarted {
                name: "b".to_string(),
                shot: 0
            }],
            "the new scene starts its first shot"
        );

        run(&mut app, 16);
        assert_eq!(
            ended(&app),
            [
                end_of("two", Outcome::Replaced),
                end_of("b", Outcome::Finished)
            ]
        );
    }

    #[test]
    fn a_stop_then_a_play_in_one_frame_stops_the_old_and_plays_the_new() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two());
        run(&mut app, 3);
        app.world_mut().write_message(StopCutscene);
        app.world_mut().write_message(PlayCutscene(Cutscene {
            name: "b".to_string(),
            ..two()
        }));
        app.update();
        assert_eq!(ended(&app), [end_of("two", Outcome::Stopped)]);
        assert_eq!(playing(&app).name, "b", "the new scene plays");
        assert_eq!(
            started_messages(&app).last().cloned(),
            Some(ShotStarted {
                name: "b".to_string(),
                shot: 0
            })
        );
    }

    #[test]
    fn a_play_and_a_skip_in_one_frame_still_skips() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two());
        run(&mut app, 3);
        app.world_mut().write_message(PlayCutscene(Cutscene {
            name: "b".to_string(),
            ..two()
        }));
        app.world_mut().write_message(SkipCutscene);
        app.update();
        assert_eq!(
            ended(&app),
            [
                end_of("two", Outcome::Replaced),
                end_of("b", Outcome::Skipped)
            ]
        );
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
    }

    #[test]
    fn a_stop_with_nothing_playing_is_ignored() {
        let mut app = app();
        let camera = camera(&mut app);
        let before = pose_of(&app, camera);
        app.world_mut().write_message(StopCutscene);
        app.update();
        assert!(ended(&app).is_empty(), "nothing ends");
        assert!(close(&pose_of(&app, camera), &before), "the camera stays");
    }

    #[test]
    fn a_lost_camera_ends_the_scene() {
        let mut app = app();
        let camera = camera(&mut app);
        play(&mut app, two());
        run(&mut app, 2);
        app.world_mut().entity_mut(camera).despawn();
        app.update();
        assert_eq!(ended(&app), [end_of("two", Outcome::LostCamera)]);
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
        run(&mut app, 3);
        assert_eq!(ended(&app), [end_of("two", Outcome::LostCamera)], "once");
    }

    #[test]
    fn every_marked_camera_is_moved() {
        let mut app = app();
        let first = camera(&mut app);
        let second = camera(&mut app);
        play(&mut app, two());
        run(&mut app, 3);
        let want = pose(Vec3::new(5.0, 10.0, 10.0), Vec3::new(5.0, 0.0, 0.0));
        assert!(
            close(&pose_of(&app, first), &want),
            "{:?}",
            pose_of(&app, first)
        );
        assert!(
            close(&pose_of(&app, second), &want),
            "{:?}",
            pose_of(&app, second)
        );
    }

    #[test]
    fn a_held_roll_freezes_the_scene_but_not_a_skip() {
        #[derive(Resource)]
        struct Go(bool);

        let mut app = app();
        let camera = camera(&mut app);
        app.insert_resource(Go(true))
            .configure_sets(PostUpdate, CutsceneSystems::Roll.run_if(|go: Res<Go>| go.0));
        play(&mut app, two());
        let frozen = pose_of(&app, camera);
        app.insert_resource(Go(false));
        run(&mut app, 10);
        assert_eq!(playing(&app).elapsed, STEP, "the clock stands still");
        assert!(
            close(&pose_of(&app, camera), &frozen),
            "the camera stands still"
        );

        app.world_mut().write_message(SkipCutscene);
        app.update();
        assert_eq!(ended(&app), [end_of("two", Outcome::Skipped)]);
        assert!(app.world().get_resource::<CutscenePlaying>().is_none());
    }

    #[test]
    fn paused_virtual_time_freezes_the_scene() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two());
        run(&mut app, 1);
        assert_eq!(playing(&app).elapsed, 0.25);

        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        run(&mut app, 5);
        assert_eq!(playing(&app).elapsed, 0.25, "paused");

        app.world_mut().resource_mut::<Time<Virtual>>().unpause();
        app.update();
        assert_eq!(playing(&app).elapsed, 0.375, "on again");
    }

    /// One five-second shot that looks at an actor, a caption under it.
    fn watching(actor: Entity) -> Cutscene {
        Cutscene {
            name: "watching".to_string(),
            shots: vec![Shot::held(5.0, at(0.0, 10.0, 10.0), Mark::on(actor, Vec3::Y)).saying("a")],
        }
    }

    fn pause(app: &mut App) {
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
    }

    #[test]
    fn paused_virtual_time_holds_the_camera_and_the_overlay() {
        let mut app = app();
        let camera = camera(&mut app);
        let actor = app.world_mut().spawn(Transform::default()).id();
        play(&mut app, watching(actor));
        let subtitle = one::<Subtitle>(&mut app);
        let frozen = (pose_of(&app, camera), playing(&app));

        pause(&mut app);
        app.world_mut()
            .entity_mut(actor)
            .insert(Transform::from_xyz(5.0, 0.0, 0.0));
        run(&mut app, 5);
        assert!(
            close(&pose_of(&app, camera), &frozen.0),
            "the camera stays: {:?}",
            pose_of(&app, camera)
        );
        assert_eq!(playing(&app), frozen.1);
        assert_eq!(text_of(&app, subtitle), "a");
        assert!((text_alpha_of(&app, subtitle) - 0.25).abs() < 1e-5);

        app.world_mut().resource_mut::<Time<Virtual>>().unpause();
        app.update();
        let want = Vec3::new(5.0, 1.0, 0.0);
        assert!(
            playing(&app).look.distance(want) < 1e-4,
            "on after the actor: {:?}",
            playing(&app)
        );
    }

    #[test]
    fn a_paused_clock_still_plays_skips_and_stops() {
        let mut app = app();
        camera(&mut app);
        pause(&mut app);
        // A zero-length first shot is not passed while the clock is paused.
        let mut scene = two();
        scene.shots[0].seconds = 0.0;
        play(&mut app, scene);
        run(&mut app, 3);
        assert_eq!((playing(&app).shot, playing(&app).elapsed), (0, 0.0));
        assert_eq!(started(&app), [0]);

        app.world_mut().write_message(SkipCutscene);
        app.update();
        assert_eq!(ended(&app), [end_of("two", Outcome::Skipped)]);
        overlay_gone(&mut app);

        play(&mut app, two());
        app.world_mut().write_message(StopCutscene);
        app.update();
        assert_eq!(ended(&app)[1..].to_vec(), [end_of("two", Outcome::Stopped)]);
        overlay_gone(&mut app);
    }

    /// The set of a stand-in for the game's camera rig.
    #[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct Rig;

    /// The rig keeps the camera here.
    const HOME: Vec3 = Vec3::new(-7.0, 3.0, 2.0);

    fn rig(mut cameras: Query<&mut Transform, With<CutsceneCamera>>) {
        for mut camera in &mut cameras {
            camera.translation = HOME;
        }
    }

    /// The camera recipe of arch-readme.md: the rig takes the camera back in the
    /// frame after the scene's last, however the scene ends.
    #[test]
    fn a_rig_before_control_takes_the_camera_back_the_next_frame() {
        for skip in [false, true] {
            let mut app = app();
            let camera = camera(&mut app);
            app.configure_sets(
                PostUpdate,
                Rig.run_if(cutscene_idle()).before(CutsceneSystems::Control),
            )
            .add_systems(PostUpdate, rig.in_set(Rig));
            play(&mut app, two());
            let mut last = pose_of(&app, camera).translation;
            assert_ne!(last, HOME, "the scene has the camera from its first frame");
            if skip {
                app.world_mut().write_message(SkipCutscene);
            }
            let mut frames = 0;
            while ended(&app).is_empty() {
                last = pose_of(&app, camera).translation;
                app.update();
                frames += 1;
                assert!(frames < 30, "the scene ends");
            }
            assert_eq!(
                pose_of(&app, camera).translation,
                last,
                "the end frame keeps the scene's pose, skip: {skip}"
            );
            app.update();
            assert_eq!(pose_of(&app, camera).translation, HOME, "skip: {skip}");
        }
    }

    /// What a system of Bevy's UI finds of the overlay: the subtitle's words.
    #[derive(Resource, Default)]
    struct Laid(Option<String>);

    fn lay(mut laid: ResMut<Laid>, subtitles: Query<&Text, With<Subtitle>>) {
        laid.0 = subtitles.iter().next().map(|text| text.0.clone());
    }

    /// The headless app has no `UiPlugin`, so a probe stands in its sets.
    #[test]
    fn the_overlay_is_ready_for_the_ui_in_the_same_frame() {
        for set in [UiSystems::Prepare, UiSystems::Stack] {
            let mut app = app();
            camera(&mut app);
            app.init_resource::<Laid>()
                .add_systems(PostUpdate, lay.in_set(set.clone()));
            play(&mut app, two_saying("a", "b"));
            let laid = |app: &App| app.world().resource::<Laid>().0.clone();
            assert_eq!(laid(&app).as_deref(), Some("a"), "spawned, in {set:?}");
            run(&mut app, 7);
            assert_eq!(started(&app), [0, 1]);
            assert_eq!(laid(&app).as_deref(), Some("b"), "changed, in {set:?}");
        }
    }

    #[test]
    fn the_conditions_around_the_first_and_last_frame() {
        #[derive(Resource, Default)]
        struct Counts {
            idle: u32,
            playing: u32,
        }

        fn count_idle(mut counts: ResMut<Counts>) {
            counts.idle += 1;
        }

        fn count_playing(mut counts: ResMut<Counts>) {
            counts.playing += 1;
        }

        let mut app = app();
        camera(&mut app);
        app.init_resource::<Counts>()
            .add_systems(Update, count_idle.run_if(cutscene_idle()))
            .add_systems(Update, count_playing.run_if(cutscene_playing()));
        let counts = |app: &App| {
            let counts = app.world().resource::<Counts>();
            (counts.idle, counts.playing)
        };

        // The scene is played after `Update` has gone by in this frame.
        app.world_mut().write_message(PlayCutscene(two()));
        app.update();
        assert_eq!(counts(&app), (1, 0), "the start frame is idle");

        // Every frame while it plays, its end frame included.
        let mut frames = 0;
        while ended(&app).is_empty() {
            app.update();
            frames += 1;
            assert!(frames < 30, "the scene ends");
            assert_eq!(
                counts(&app),
                (1, frames),
                "playing in frame {frames}, up to its end"
            );
        }

        // The frame after the end frame is idle again.
        app.update();
        assert_eq!(counts(&app), (2, frames), "idle once it is over");
    }

    #[test]
    fn bad_styles_name_the_field() {
        let bad = |style: CutsceneStyle, needle: &str| {
            let error = style.validate().unwrap_err();
            assert!(error.contains(needle), "{error}");
        };
        bad(
            CutsceneStyle {
                top_bar: 0.6,
                ..default()
            },
            "CutsceneStyle.top_bar",
        );
        bad(
            CutsceneStyle {
                bottom_bar: f32::NAN,
                ..default()
            },
            "CutsceneStyle.bottom_bar",
        );
        bad(
            CutsceneStyle {
                caption_fade: -1.0,
                ..default()
            },
            "CutsceneStyle.caption_fade",
        );
        bad(
            CutsceneStyle {
                card_rate: 0.0,
                ..default()
            },
            "CutsceneStyle.card_rate",
        );
        assert_eq!(CutsceneStyle::default().validate(), Ok(()));
    }

    #[test]
    #[should_panic(expected = "CutsceneStyle.top_bar")]
    fn a_bad_style_panics_in_build() {
        App::new().add_plugins(CutscenePlugin {
            style: CutsceneStyle {
                top_bar: 0.6,
                ..default()
            },
        });
    }

    #[test]
    fn the_overlay_is_roadsides_letterbox() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two());

        let overlay = one::<CutsceneOverlay>(&mut app);
        let root = node_of(&app, overlay);
        assert_eq!(root.position_type, PositionType::Absolute, "the root");
        assert_eq!(root.width, Val::Percent(100.0), "the root's width");
        assert_eq!(root.height, Val::Percent(100.0), "the root's height");
        assert_eq!(root.flex_direction, FlexDirection::Column);
        assert_eq!(root.justify_content, JustifyContent::SpaceBetween);
        assert_eq!(global_z_of(&app, overlay), 950, "over gt_map's map");

        let frame = children_of(&app, overlay);
        assert_eq!(frame.len(), 3, "the card and the two bars");

        let card = one::<Card>(&mut app);
        assert_eq!(frame[0], card, "the card comes first");
        let node = node_of(&app, card);
        assert_eq!(node.position_type, PositionType::Absolute);
        assert_eq!(node.width, Val::Percent(100.0));
        assert_eq!(node.height, Val::Percent(100.0));
        assert_eq!(node.justify_content, JustifyContent::Center);
        assert_eq!(node.align_items, AlignItems::Center);
        assert_eq!(percent(node.padding.left), 18.0);
        assert_eq!(percent(node.padding.right), 18.0);
        assert_eq!(z_index_of(&app, card), 1);

        for (bar, height) in [(frame[1], 11.0), (frame[2], 15.0)] {
            let node = node_of(&app, bar);
            assert!(
                (percent(node.height) - height).abs() < 1e-4,
                "a bar {} % high, not {height}",
                percent(node.height)
            );
            assert_eq!(node.justify_content, JustifyContent::Center);
            assert_eq!(node.align_items, AlignItems::Center);
            assert_eq!(percent(node.padding.left), 12.0);
            assert_eq!(percent(node.padding.right), 12.0);
            assert_eq!(background_of(&app, bar), Color::BLACK);
        }

        let subtitle = one::<Subtitle>(&mut app);
        assert_eq!(children_of(&app, frame[2]), [subtitle], "under the picture");
        assert!((vmin(&app, subtitle) - 2.9).abs() < 1e-6);
        assert!(
            children_of(&app, frame[1]).is_empty(),
            "the top bar is bare"
        );

        let card_text = one::<CardText>(&mut app);
        assert_eq!(children_of(&app, card), [card_text]);
        assert!((vmin(&app, card_text) - 3.2).abs() < 1e-6);
        assert_eq!(count::<Text>(&mut app), 2, "no hint: the empty one");
    }

    #[test]
    fn the_hint_shows_when_given() {
        let mut app = app_with(CutscenePlugin {
            style: CutsceneStyle {
                hint_text: "skip".to_string(),
                ..default()
            },
        });
        camera(&mut app);
        play(&mut app, two());

        let overlay = one::<CutsceneOverlay>(&mut app);
        let frame = children_of(&app, overlay);
        let hint = children_of(&app, frame[2])
            .into_iter()
            .find(|hint| text_of(&app, *hint) == "skip")
            .expect("the hint, in the bottom bar");
        let node = node_of(&app, hint);
        assert_eq!(node.position_type, PositionType::Absolute);
        assert_eq!(percent(node.right), 2.0);
        assert_eq!(percent(node.bottom), 12.0);
        assert_eq!(text_colour_of(&app, hint), Color::srgba(0.6, 0.6, 0.6, 0.7));
        assert!((vmin(&app, hint) - 1.6).abs() < 1e-6);
    }

    /// Nothing of the overlay is left in the world.
    fn overlay_gone(app: &mut App) {
        assert_eq!(count::<CutsceneOverlay>(app), 0, "the root");
        assert_eq!(count::<Card>(app), 0, "the card");
        assert_eq!(count::<Subtitle>(app), 0, "the subtitle");
        assert_eq!(count::<CardText>(app), 0, "the card text");
    }

    #[test]
    fn the_overlay_goes_in_the_frame_the_scene_ends() {
        // Finish: the last shot runs out.
        {
            let mut app = app();
            camera(&mut app);
            play(&mut app, two());
            run(&mut app, 15);
            assert_eq!(ended(&app), [end_of("two", Outcome::Finished)]);
            overlay_gone(&mut app);
        }

        // Skip.
        {
            let mut app = app();
            camera(&mut app);
            play(&mut app, two());
            run(&mut app, 2);
            app.world_mut().write_message(SkipCutscene);
            app.update();
            assert_eq!(ended(&app), [end_of("two", Outcome::Skipped)]);
            overlay_gone(&mut app);
        }

        // Stop.
        {
            let mut app = app();
            camera(&mut app);
            play(&mut app, two());
            run(&mut app, 2);
            app.world_mut().write_message(StopCutscene);
            app.update();
            assert_eq!(ended(&app), [end_of("two", Outcome::Stopped)]);
            overlay_gone(&mut app);
        }

        // A lost camera.
        {
            let mut app = app();
            let cam = camera(&mut app);
            play(&mut app, two());
            run(&mut app, 2);
            app.world_mut().entity_mut(cam).despawn();
            app.update();
            assert_eq!(ended(&app), [end_of("two", Outcome::LostCamera)]);
            overlay_gone(&mut app);
        }

        // Replace: the old one goes, the new one is there.
        {
            let mut app = app();
            camera(&mut app);
            play(&mut app, two());
            app.world_mut().write_message(PlayCutscene(Cutscene {
                name: "b".to_string(),
                ..two()
            }));
            app.update();
            assert_eq!(ended(&app), [end_of("two", Outcome::Replaced)]);
            assert_eq!(count::<CutsceneOverlay>(&mut app), 1, "one overlay");
        }

        // A refused scene starts no overlay.
        {
            let mut app = app();
            camera(&mut app);
            play(
                &mut app,
                Cutscene {
                    name: "empty".to_string(),
                    shots: Vec::new(),
                },
            );
            assert_eq!(ended(&app), [end_of("empty", Outcome::Refused)]);
            overlay_gone(&mut app);
        }
    }

    /// `two`, with shot 0 saying `first` and shot 1 `second`.
    fn two_saying(first: &str, second: &str) -> Cutscene {
        let mut scene = two();
        scene.shots[0] = scene.shots[0].clone().saying(first);
        scene.shots[1] = scene.shots[1].clone().saying(second);
        scene
    }

    #[test]
    fn the_caption_fades_in_with_its_shot() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two_saying("a", "b"));

        let subtitle = one::<Subtitle>(&mut app);
        let card_text = one::<CardText>(&mut app);
        assert_eq!(text_of(&app, subtitle), "a");
        assert!((text_alpha_of(&app, subtitle) - 0.25).abs() < 1e-5);
        assert_eq!(text_of(&app, card_text), "", "the card is empty");

        run(&mut app, 1);
        assert!((text_alpha_of(&app, subtitle) - 0.5).abs() < 1e-5);
        run(&mut app, 3);
        assert!((text_alpha_of(&app, subtitle) - 1.0).abs() < 1e-5);
        assert_eq!(text_of(&app, card_text), "");

        // The second shot starts its own fade.
        run(&mut app, 4);
        assert_eq!(text_of(&app, subtitle), "b");
        assert!((text_alpha_of(&app, subtitle) - 0.25).abs() < 1e-5);
        assert_eq!(text_of(&app, card_text), "");
    }

    #[test]
    fn an_unchanged_overlay_is_not_marked_changed() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two_saying("a", "b"));
        let subtitle = one::<Subtitle>(&mut app);
        let card_text = one::<CardText>(&mut app);
        let card = one::<Card>(&mut app);
        let ticks = |app: &App| {
            let world = app.world();
            let words = [subtitle, card_text].map(|entity| {
                let entity = world.entity(entity);
                [
                    entity.get_ref::<Text>().expect("text").last_changed(),
                    entity
                        .get_ref::<TextColor>()
                        .expect("colour")
                        .last_changed(),
                ]
            });
            let card = world.entity(card).get_ref::<BackgroundColor>();
            (words, card.expect("a background").last_changed())
        };

        // 0.75 s: the caption has faded in and the shot goes on.
        run(&mut app, 5);
        let before = ticks(&app);
        app.update();
        assert_eq!(ticks(&app), before);
    }

    #[test]
    fn a_card_shot_blacks_out_and_clears() {
        let mut app = app();
        camera(&mut app);
        let eye = at(0.0, 10.0, 10.0);
        let look = at(0.0, 0.0, 0.0);
        play(
            &mut app,
            Cutscene {
                name: "cards".to_string(),
                shots: vec![
                    Shot::held(1.0, eye, look).card().saying("title"),
                    Shot::held(1.0, eye, look).saying("next"),
                ],
            },
        );

        let card = one::<Card>(&mut app);
        let card_text = one::<CardText>(&mut app);
        let subtitle = one::<Subtitle>(&mut app);
        let eased = 1.0 - (-0.5f32).exp();
        assert!(
            (alpha_of(&app, card) - eased).abs() < 1e-4,
            "blacking out: {}",
            alpha_of(&app, card)
        );
        assert_eq!(text_of(&app, card_text), "title", "on the card");
        assert_eq!(text_of(&app, subtitle), "", "nothing under it");

        // 7 frames on the card: 0.875 s.
        run(&mut app, 6);
        let black = 1.0 - (-3.5f32).exp();
        assert!(
            (alpha_of(&app, card) - black).abs() < 1e-4,
            "nearly black: {}",
            alpha_of(&app, card)
        );

        // 1.0 s: the next shot, the card fading out again.
        run(&mut app, 1);
        let clearing = black * (-0.5f32).exp();
        assert!(
            (alpha_of(&app, card) - clearing).abs() < 1e-4,
            "clearing: {}",
            alpha_of(&app, card)
        );
        assert_eq!(text_of(&app, card_text), "");
        assert_eq!(text_of(&app, subtitle), "next");
        assert!(
            text_alpha_of(&app, subtitle).abs() < 1e-5,
            "its fade starts"
        );
    }

    const CARD_SECONDS: f32 = 4.0;

    fn play_card_fixture(app: &mut App) {
        camera(app);
        let eye = at(0.0, 10.0, 10.0);
        let look = at(0.0, 0.0, 0.0);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        play(
            app,
            Cutscene {
                name: "style".into(),
                shots: vec![
                    Shot::held(CARD_SECONDS, eye, look).card().saying("Title"),
                    Shot::held(1.0, eye, look).saying("Caption"),
                ],
            },
        );
        app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
    }

    fn themed_reel_style() -> CutsceneStyle {
        let words = |font, size, colour| Words {
            font: TextFont::from_font_size(FontSize::Px(size)).with_font(font),
            colour,
        };
        CutsceneStyle {
            card_background: Color::srgba(0.3, 0.12, 0.06, 0.6),
            card_rate: std::f32::consts::LN_2 / STEP,
            caption_fade: 0.75,
            caption: words(
                bevy::asset::uuid_handle!("00000000-0000-0000-0000-000000000001"),
                16.0,
                Color::srgba(0.3, 0.8, 0.9, 0.7),
            ),
            card_text: words(
                bevy::asset::uuid_handle!("00000000-0000-0000-0000-000000000002"),
                24.0,
                Color::srgba(0.8, 0.7, 0.1, 0.9),
            ),
            hint: words(
                bevy::asset::uuid_handle!("00000000-0000-0000-0000-000000000003"),
                12.0,
                Color::srgba(0.7, 0.8, 0.7, 0.5),
            ),
            hint_text: "Skip".into(),
            ..default()
        }
    }

    fn reel(app: &App) -> &Reel {
        &app.world().resource::<Active>().0.as_ref().unwrap().reel
    }

    fn assert_reel_ink(ink: Color, full: Color, factor: f32) {
        assert_eq!(ink.with_alpha(1.0), full.with_alpha(1.0));
        assert!((ink.alpha() - full.alpha() * factor).abs() < 1e-6);
    }

    fn assert_reel_words(app: &App, entity: Entity, expected: &Words, factor: f32) {
        let font = app.world().get::<TextFont>(entity).unwrap();
        assert_eq!(font.font, expected.font.font);
        assert_eq!(font.font_size, expected.font.font_size);
        assert_reel_ink(text_colour_of(app, entity), expected.colour, factor);
    }

    #[test]
    fn cutscene_style_default_card_starts_transparent_then_fades_black() {
        let mut app = app();
        play_card_fixture(&mut app);
        let card = one::<Card>(&mut app);
        assert_eq!(background_of(&app, card), Color::BLACK.with_alpha(0.0));
        // The card approaches full coverage exponentially.
        run(&mut app, (CARD_SECONDS / STEP) as usize - 1);
        assert!((reel(&app).card() - 1.0).abs() < 1e-6);
        assert_reel_ink(background_of(&app, card), Color::BLACK, 1.0);

        let style = themed_reel_style();
        let seeded = app_with(CutscenePlugin {
            style: style.clone(),
        });
        assert_eq!(
            seeded.world().resource::<CutsceneStyle>().card_background,
            style.card_background
        );
    }

    #[test]
    fn cutscene_style_resource_controls_card_and_words() {
        let mut app = app();
        let style = themed_reel_style();
        app.insert_resource(style.clone());
        play_card_fixture(&mut app);
        let card = one::<Card>(&mut app);
        assert_eq!(
            background_of(&app, card),
            style.card_background.with_alpha(0.0)
        );

        app.insert_resource(CutsceneStyle::default());
        run(&mut app, 1);
        let factor = reel(&app).card();
        assert!((factor - 0.5).abs() < 1e-6);
        assert_reel_ink(background_of(&app, card), style.card_background, factor);
        let card_text = one::<CardText>(&mut app);
        let words_factor = crate::fade::caption_alpha(reel(&app).age(), style.caption_fade);
        assert_eq!(text_of(&app, card_text), "Title");
        assert_reel_words(&app, card_text, &style.card_text, words_factor);
        let caption = one::<Subtitle>(&mut app);
        let bottom = app.world().get::<ChildOf>(caption).unwrap().parent();
        let hint = children_of(&app, bottom)
            .into_iter()
            .find(|&node| text_of(&app, node) == style.hint_text)
            .unwrap();
        assert_reel_words(&app, hint, &style.hint, 1.0);

        run(&mut app, (CARD_SECONDS / STEP) as usize);
        let caption = one::<Subtitle>(&mut app);
        let words_factor = crate::fade::caption_alpha(reel(&app).age(), style.caption_fade);
        assert_eq!(text_of(&app, caption), "Caption");
        assert_reel_words(&app, caption, &style.caption, words_factor);
    }

    #[test]
    fn an_overlay_the_game_removed_is_left_alone() {
        let mut app = app();
        camera(&mut app);
        play(&mut app, two());
        let overlay = one::<CutsceneOverlay>(&mut app);
        app.world_mut().entity_mut(overlay).despawn();

        run(&mut app, 15);
        assert_eq!(ended(&app), [end_of("two", Outcome::Finished)]);
        overlay_gone(&mut app);
    }

    #[test]
    fn a_custom_style_is_used() {
        let mut app = app_with(CutscenePlugin {
            style: CutsceneStyle {
                top_bar: 0.0,
                bottom_bar: 0.2,
                bars: Color::WHITE,
                z: 40,
                ..default()
            },
        });
        camera(&mut app);
        play(&mut app, two());

        let overlay = one::<CutsceneOverlay>(&mut app);
        assert_eq!(global_z_of(&app, overlay), 40);
        let frame = children_of(&app, overlay);
        for (bar, height) in [(frame[1], 0.0), (frame[2], 20.0)] {
            assert!(
                (percent(node_of(&app, bar).height) - height).abs() < 1e-4,
                "{} % high",
                percent(node_of(&app, bar).height)
            );
            assert_eq!(background_of(&app, bar), Color::WHITE);
        }
    }
}
