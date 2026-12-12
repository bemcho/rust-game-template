//! Two pages on one dialog root. The game owns the paused state and the root's lifetime.

use bevy::prelude::*;

use super::dialog::DialogInputs;
use super::{Dialog, DialogChosen, DialogCursor, DialogStyle, DialogSystems, OpenSettings};
use crate::{Asked, DialogChoice, DialogDirection, DialogRow};

/// Add alongside one [`super::DialogPlugin`] and a settings plugin with its screen enabled.
pub struct PauseMenuPlugin;

impl Plugin for PauseMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsHandoff>()
            .add_message::<PauseMenuAction>()
            .configure_sets(
                Update,
                super::screen::OpenScreen.before(DialogSystems::Keys),
            )
            .add_systems(Update, change_page.before(DialogSystems::Keys))
            .add_systems(
                Update,
                choose
                    .in_set(PauseSystems::Action)
                    .after(DialogSystems::Input)
                    .before(DialogSystems::Draw),
            );
    }
}

/// Read [`PauseMenuAction`] after this set in `Update`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PauseSystems {
    Action,
}

/// Game-provided labels for both pages.
#[derive(Clone, Debug)]
pub struct PauseTexts {
    pub title: String,
    pub hint: String,
    pub resume: String,
    pub settings: String,
    pub quit: String,
    pub question: String,
    pub cancel: String,
    pub confirm_quit: String,
}

/// Optional overrides for games with different panel styles on the two pages.
#[derive(Clone, Debug)]
pub struct PauseStyles {
    pub menu: DialogStyle,
    pub confirm_quit: DialogStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PausePage {
    Menu,
    ConfirmQuit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseAction {
    Resume,
    /// Quit was explicitly confirmed.
    Quit,
    /// Zero-based index in the game's rows.
    GameRow(usize),
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PauseMenuAction {
    pub menu: Entity,
    pub action: PauseAction,
}

/// The active page lives in the root's `Dialog`. Keep the other page here.
#[derive(Component)]
pub struct PauseMenu {
    page: PausePage,
    other: Dialog,
    other_style: Option<Box<DialogStyle>>,
}

impl PauseMenu {
    pub fn page(&self) -> PausePage {
        self.page
    }

    /// Spawn on Resume. Supply no styles to inherit the game's dialog defaults.
    pub fn spawn(
        commands: &mut Commands,
        texts: PauseTexts,
        game_rows: Vec<DialogRow>,
        styles: Option<PauseStyles>,
    ) -> Entity {
        let mut rows = Vec::with_capacity(game_rows.len() + 3);
        rows.push(DialogRow::new(texts.resume));
        rows.extend(game_rows);
        rows.push(DialogRow::new(texts.settings));
        rows.push(DialogRow::new(texts.quit));
        let list = Dialog {
            title: texts.title,
            hint: texts.hint,
            rows,
            ..default()
        };
        let question = Dialog {
            title: texts.question,
            rows: vec![
                DialogRow::new(texts.cancel),
                DialogRow::new(texts.confirm_quit),
            ],
            direction: DialogDirection::Row,
            ..default()
        };
        let mut root = commands.spawn_empty();
        let other_style = styles.map(|styles| {
            root.insert(styles.menu);
            Box::new(styles.confirm_quit)
        });
        root.insert((
            list,
            Self {
                page: PausePage::Menu,
                other: question,
                other_style,
            },
        ))
        .id()
    }
}

/// The request is written after dialog input and consumed by the next screen
/// open pass. Coverage lasts through the update in which Settings closes.
#[derive(Resource, Default)]
pub(super) struct SettingsHandoff {
    pub requested: bool,
    pub covered: bool,
}

#[derive(Component)]
struct TurnPage;

type PageChange = (
    Entity,
    &'static mut PauseMenu,
    &'static mut Dialog,
    &'static mut DialogStyle,
    &'static mut DialogCursor,
);

fn change_page(
    mut commands: Commands,
    mut pages: Query<PageChange, With<TurnPage>>,
    mut inputs: ResMut<DialogInputs>,
) {
    for (entity, mut menu, mut dialog, mut style, mut cursor) in &mut pages {
        // Picking still saw the old children in PreUpdate. Fresh keys have
        // yet to be queued, so only the old page's pointer events are lost.
        inputs.discard(entity);
        std::mem::swap(&mut *dialog, &mut menu.other);
        if let Some(other) = &mut menu.other_style {
            std::mem::swap(&mut *style, other);
        }
        (menu.page, *cursor) = match menu.page {
            PausePage::Menu => (PausePage::ConfirmQuit, DialogCursor::default()),
            PausePage::ConfirmQuit => (PausePage::Menu, DialogCursor::at(dialog.rows.len() - 1)),
        };
        commands.entity(entity).remove::<TurnPage>();
    }
}

fn choose(
    mut commands: Commands,
    mut choices: MessageReader<DialogChosen>,
    menus: Query<(&PauseMenu, &Dialog)>,
    mut actions: MessageWriter<PauseMenuAction>,
    mut settings: MessageWriter<OpenSettings>,
    mut handoff: ResMut<SettingsHandoff>,
) {
    for &DialogChosen {
        dialog: menu,
        choice,
    } in choices.read()
    {
        let Ok((pause, dialog)) = menus.get(menu) else {
            continue;
        };
        let action = match (pause.page, choice) {
            (PausePage::ConfirmQuit, DialogChoice::Row(1)) => PauseAction::Quit,
            (PausePage::ConfirmQuit, DialogChoice::Row(0) | DialogChoice::Back) => {
                commands.entity(menu).insert(TurnPage);
                continue;
            }
            (PausePage::Menu, DialogChoice::Row(0) | DialogChoice::Back) => PauseAction::Resume,
            (PausePage::Menu, DialogChoice::Row(row)) if row == dialog.rows.len() - 1 => {
                commands.entity(menu).insert(TurnPage);
                continue;
            }
            (PausePage::Menu, DialogChoice::Row(row)) if row == dialog.rows.len() - 2 => {
                handoff.requested = true;
                settings.write(OpenSettings);
                continue;
            }
            (
                PausePage::Menu,
                DialogChoice::Row(row)
                | DialogChoice::Answer {
                    row,
                    asked: Asked::Pick,
                    yes: true,
                },
            ) => PauseAction::GameRow(row - 1),
            _ => continue,
        };
        actions.write(PauseMenuAction { menu, action });
    }
}
