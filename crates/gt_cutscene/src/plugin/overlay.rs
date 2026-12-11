//! The letterbox over a playing scene: the two bars, the caption under the
//! picture, the card over it and the skip hint.

use bevy::prelude::*;

use crate::fade::caption_alpha;

use super::{Active, CutsceneStyle, Words};

/// The root of the letterbox the plugin draws over a playing scene. If picking
/// must see through it, the game adds `Pickable::IGNORE` to the root and to
/// every entity under it, in a system after
/// [`CutsceneSystems::Roll`](super::CutsceneSystems::Roll): the children do not
/// exist yet when the root is added.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CutsceneOverlay;

/// The caption at the bottom of the picture.
#[derive(Component)]
pub(crate) struct Subtitle;

/// The card over the view.
#[derive(Component)]
pub(crate) struct Card;

/// The card's caption, in the middle of the view.
#[derive(Component)]
pub(crate) struct CardText;

/// Spawns the letterbox for a scene starting in this frame: the card, the two
/// bars, the caption, and the skip hint when the style gives one. Returns the
/// root, which [`super::end`] despawns with its children.
pub(crate) fn spawn_overlay(commands: &mut Commands, style: &CutsceneStyle) -> Entity {
    let bar = |height: f32| Node {
        width: Val::Percent(100.0),
        height: Val::Percent(height),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        padding: UiRect::horizontal(Val::Percent(12.0)),
        ..default()
    };
    let words = |text: &str, words: &Words| {
        (
            Text::new(text),
            words.font.clone(),
            TextColor(words.colour),
            TextLayout::justify(Justify::Center),
        )
    };
    commands
        .spawn((
            CutsceneOverlay,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
            GlobalZIndex(style.z),
        ))
        .with_children(|frame| {
            frame
                .spawn((
                    Card,
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        padding: UiRect::horizontal(Val::Percent(18.0)),
                        ..default()
                    },
                    BackgroundColor(style.card_background.with_alpha(0.0)),
                    ZIndex(1),
                ))
                .with_child((CardText, words("", &style.card_text)));
            frame.spawn((bar(style.top_bar * 100.0), BackgroundColor(style.bars)));
            frame
                .spawn((bar(style.bottom_bar * 100.0), BackgroundColor(style.bars)))
                .with_children(|bottom| {
                    bottom.spawn((Subtitle, words("", &style.caption)));
                    if !style.hint_text.is_empty() {
                        bottom.spawn((
                            words(&style.hint_text, &style.hint),
                            Node {
                                position_type: PositionType::Absolute,
                                right: Val::Percent(2.0),
                                bottom: Val::Percent(12.0),
                                ..default()
                            },
                        ));
                    }
                });
        })
        .id()
}

/// The words and colour of one of the overlay's two captions.
type Captions<'w, 's, A, B> = Query<'w, 's, (&'static mut Text, &'static mut TextColor), (A, B)>;

/// Draws the overlay for the shot on screen: the card's fade and the two
/// captions, fading in with their shot. Runs in
/// [`CutsceneSystems::Roll`](super::CutsceneSystems::Roll) after the pose, and
/// leaves an overlay the game despawned alone, as the queries find nothing.
pub(crate) fn show_overlay(
    active: Res<Active>,
    mut cards: Query<&mut BackgroundColor, With<Card>>,
    mut subtitles: Captions<With<Subtitle>, Without<CardText>>,
    mut card_texts: Captions<With<CardText>, Without<Subtitle>>,
) {
    let Some(run) = active.0.as_ref() else {
        return;
    };
    let Some(shot) = run
        .reel
        .index()
        .and_then(|index| run.scene.shots.get(index))
    else {
        return;
    };
    let style = &run.style;
    let shown = caption_alpha(run.reel.age(), style.caption_fade);
    for mut card in &mut cards {
        card.set_if_neq(BackgroundColor(faded(
            style.card_background,
            run.reel.card(),
        )));
    }
    let (on_card, under) = if shot.card {
        (shot.caption.as_str(), "")
    } else {
        ("", shot.caption.as_str())
    };
    for (text, mut colour) in &mut subtitles {
        set_caption(text, under);
        colour.set_if_neq(TextColor(faded(style.caption.colour, shown)));
    }
    for (text, mut colour) in &mut card_texts {
        set_caption(text, on_card);
        colour.set_if_neq(TextColor(faded(style.card_text.colour, shown)));
    }
}

/// Writes the caption, leaving the text unchanged, for change detection too,
/// when it is already there.
fn set_caption(mut text: Mut<Text>, caption: &str) {
    if text.0 != caption {
        caption.clone_into(&mut text.0);
    }
}

/// `colour` at `shown` of its own alpha.
fn faded(colour: Color, shown: f32) -> Color {
    colour.with_alpha(colour.alpha() * shown)
}
