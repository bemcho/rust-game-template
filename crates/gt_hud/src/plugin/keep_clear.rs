//! A floating panel kept clear of the text nodes marked [`KeepClear`].

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy::text::TextLayoutInfo;
use bevy::ui::UiSystems;
use bevy::window::PrimaryWindow;

/// A UI text node that a [`Floating`] panel stays off. What counts is the
/// bounds of its rendered glyphs, shadow included ([`text_bounds`]), not its
/// layout slot. It must carry a text layout, so put it on the text node itself.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct KeepClear;

/// A panel that moves after layout to a place clear of every visible
/// [`KeepClear`] node, with its `Children`. Only the global transforms move,
/// never its `Node`: the correction is not fed back into the next layout. With
/// no clear place on the screen, the panel and its children are hidden for the
/// frame and tried again the next.
///
/// Keep one `Floating` panel: with none, or several, nothing is moved.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Floating;

/// Keeps the [`Floating`] panel clear of the [`KeepClear`] nodes, each frame, in
/// [`KeepClearSystems`].
///
/// Not part of `HudPlugin`. To hold it (the game's own map is open, say), gate
/// the set: `configure_sets(PostUpdate, KeepClearSystems.run_if(..))`.
#[derive(Resource, Clone, Copy, Debug)]
pub struct KeepClearPlugin {
    /// The space left between the panel and the text, in logical pixels, when
    /// there is room; it is scaled by the window's scale factor.
    pub gap: f32,
}

impl Default for KeepClearPlugin {
    fn default() -> Self {
        Self { gap: 8.0 }
    }
}

impl Plugin for KeepClearPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(*self).add_systems(
            PostUpdate,
            // Glyph bounds become current in `UiSystems::PostLayout`'s
            // `text_system`. Correct after shaping but before clipping and
            // render extraction.
            keep_floating_clear
                .in_set(KeepClearSystems)
                .in_set(UiSystems::PostLayout)
                .after(VisibilitySystems::VisibilityPropagate)
                .after(UiSystems::Layout)
                .after(bevy::ui::widget::text_system)
                .before(bevy::ui::update::update_clipping_system),
        );
    }
}

/// The system set of [`KeepClearPlugin`], in `PostUpdate`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeepClearSystems;

/// Keep the pointer placement if clear; otherwise try the closest clear
/// position, preferring a gap. A feasible rectangle can always be slid along
/// each axis until it meets the original coordinate, a screen edge, or an
/// occupied rectangle's edge. Try those coordinates in both axes, including
/// side pockets and spaces between notices, before giving up.
///
/// `None` when the panel does not fit the screen at all, or no place is clear.
pub fn clear_of(panel: Rect, occupied: &[Rect], screen: Vec2, gap: f32) -> Option<Rect> {
    let size = panel.size();
    let limit = screen - size;
    if limit.cmplt(Vec2::ZERO).any() {
        return None;
    }
    let origin = panel.min.clamp(Vec2::ZERO, limit);
    let on_screen = Rect::from_corners(origin, origin + size);
    if occupied
        .iter()
        .all(|rect| on_screen.intersect(*rect).is_empty())
    {
        return Some(on_screen);
    }

    for gap in [gap, 0.0] {
        let xs = [origin.x, 0.0, limit.x].into_iter().chain(
            occupied
                .iter()
                .flat_map(|r| [r.min.x - size.x - gap, r.max.x + gap]),
        );
        let ys = [origin.y, 0.0, limit.y].into_iter().chain(
            occupied
                .iter()
                .flat_map(|r| [r.min.y - size.y - gap, r.max.y + gap]),
        );
        let mut best: Option<Rect> = None;
        for x in xs.filter(|&x| (0.0..=limit.x).contains(&x)) {
            for y in ys.clone().filter(|&y| (0.0..=limit.y).contains(&y)) {
                let at = Vec2::new(x, y);
                let candidate = Rect::from_corners(at, at + size);
                if occupied
                    .iter()
                    .any(|r| !candidate.intersect(r.inflate(gap)).is_empty())
                {
                    continue;
                }
                // Fixed coordinate tie-break independent of ECS query order.
                let rank = |r: Rect| (r.min.distance_squared(origin), r.min.y, r.min.x);
                if best.is_none_or(|old| rank(candidate) < rank(old)) {
                    best = Some(candidate);
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

/// The text's rendered bounds in physical pixels, not the full-width flex
/// slot. Bevy positions glyph quads relative to the content-box's top left;
/// its shadow renderer adds the shadow's scaled offset to the same position.
pub fn text_bounds(
    node: &ComputedNode,
    at: &UiGlobalTransform,
    layout: &TextLayoutInfo,
    shadow: Option<&TextShadow>,
) -> Option<Rect> {
    if node.is_empty() {
        return None;
    }
    let top_left = at.translation + node.content_box().min;
    let rect = layout
        .glyphs
        .iter()
        .map(|glyph| {
            Rect::from_center_size(top_left + glyph.position, glyph.atlas_info.rect.size())
        })
        .reduce(|a, b| a.union(b))?;
    Some(if let Some(shadow) = shadow {
        let offset = shadow.offset / node.inverse_scale_factor();
        rect.union(Rect::from_corners(rect.min + offset, rect.max + offset))
    } else {
        rect
    })
}

/// After UI layout and text shaping, move the panel and its children together,
/// or suppress their inherited visibility this frame. Bevy recomputes these
/// global transforms from the unchanged `Node` positions; the correction is
/// never fed back into the next layout.
#[allow(clippy::type_complexity)]
fn keep_floating_clear(
    window: Single<&Window, With<PrimaryWindow>>,
    config: Res<KeepClearPlugin>,
    notices: Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            &TextLayoutInfo,
            &InheritedVisibility,
            Option<&TextShadow>,
        ),
        With<KeepClear>,
    >,
    panel: Single<(Entity, &ComputedNode, &Children), With<Floating>>,
    mut floating_nodes: Query<
        (
            &mut UiGlobalTransform,
            &mut InheritedVisibility,
            &mut Visibility,
        ),
        Without<KeepClear>,
    >,
    mut occupied: Local<Vec<Rect>>,
) {
    let (panel_entity, panel_node, children) = *panel;
    let Ok((panel_at, panel_visible, _)) = floating_nodes.get(panel_entity) else {
        return;
    };
    if !panel_visible.get() || panel_node.is_empty() {
        return;
    }
    occupied.clear();
    occupied.extend(
        notices
            .iter()
            .filter_map(|(node, at, layout, visible, shadow)| {
                if visible.get() {
                    text_bounds(node, at, layout, shadow)
                } else {
                    None
                }
            }),
    );
    let original = Rect::from_center_size(panel_at.translation, panel_node.size());
    let placed = clear_of(
        original,
        &occupied,
        Vec2::new(
            window.physical_width() as f32,
            window.physical_height() as f32,
        ),
        config.gap * window.scale_factor(),
    );

    for &entity in std::iter::once(&panel_entity).chain(children) {
        if let Ok((mut at, mut inherited, mut visibility)) = floating_nodes.get_mut(entity) {
            if let Some(placed) = placed {
                let delta = placed.min - original.min;
                if delta != Vec2::ZERO {
                    let mut affine = at.affine();
                    affine.translation += delta;
                    *at = affine.into();
                }
            } else {
                inherited.set_if_neq(InheritedVisibility::HIDDEN);
                // Do not change the picker's wanted Visibility. Mark the
                // parent dirty so next frame's propagation restores the
                // inherited state (including its children) before we retry.
                if entity == panel_entity {
                    visibility.set_changed();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    const OFFSET: Vec2 = Vec2::new(18.0, 20.0);
    const WIDTH: f32 = 320.0;

    #[test]
    fn a_panel_clears_the_notices_at_both_window_sizes() {
        for screen in [Vec2::new(1280.0, 720.0), Vec2::new(1920.0, 1080.0)] {
            let origin = screen * 0.5 + OFFSET;
            let panel = Rect::from_corners(origin, origin + Vec2::new(WIDTH, 151.0));
            let notice = Rect::from_center_size(
                Vec2::new(screen.x * 0.5, origin.y + 60.0),
                Vec2::new(200.0, 24.0),
            );
            assert!(!panel.intersect(notice).is_empty(), "reproduce the overlap");
            let placed = clear_of(panel, &[notice], screen, 8.0).expect("room above the notice");
            assert!(placed.intersect(notice).is_empty());
            assert!(placed.min.cmpge(Vec2::ZERO).all() && placed.max.cmple(screen).all());
            assert_eq!(placed.size(), panel.size());
            assert_eq!(clear_of(panel, &[notice], screen, 8.0), Some(placed));
            assert_eq!(clear_of(placed, &[notice], screen, 8.0), Some(placed));
        }
    }

    #[test]
    fn a_constrained_panel_yields_to_the_column_and_the_hint() {
        // Synthetic obstacles in a 640x360 logical viewport. The wrapped
        // hint may overlap the menu; only the panel must clear both.
        let screen = Vec2::new(640.0, 360.0);
        let panel = Rect::new(0.0, 200.0, 320.0, 351.0);
        let occupied = [
            Rect::new(260.0, 114.0, 380.0, 138.0), // first notice
            Rect::new(245.0, 146.0, 395.0, 168.0), // second notice
            Rect::new(200.0, 176.0, 440.0, 224.0), // a menu
            Rect::new(12.0, 194.0, 605.0, 348.0),  // the hint
        ];
        assert_eq!(clear_of(panel, &occupied, screen, 8.0), None);
        // With the notices gone, the same panel can be shown again.
        let placed = clear_of(panel, &occupied[3..], screen, 8.0).expect("room above hint");
        assert!(placed.intersect(occupied[3]).is_empty());
        assert!(placed.min.cmpge(Vec2::ZERO).all() && placed.max.cmple(screen).all());
    }

    #[test]
    fn a_free_side_is_not_blocked_by_the_column() {
        let screen = Vec2::new(800.0, 360.0);
        let panel = Rect::new(200.0, 160.0, 520.0, 311.0);
        let occupied = [
            Rect::new(340.0, 114.0, 460.0, 138.0),
            Rect::new(330.0, 146.0, 470.0, 168.0),
            Rect::new(330.0, 176.0, 470.0, 224.0),
            Rect::new(12.0, 240.0, 605.0, 348.0),
        ];
        let placed = clear_of(panel, &occupied, screen, 8.0).expect("room beside the notices");
        assert!(occupied.iter().all(|r| placed.intersect(*r).is_empty()));
        assert!(placed.min.cmpge(Vec2::ZERO).all() && placed.max.cmple(screen).all());
        let edge = Rect::new(0.0, 60.0, WIDTH, 211.0);
        assert_eq!(clear_of(edge, &occupied, screen, 8.0), Some(edge));
    }

    #[test]
    fn a_tall_panel_is_clamped_even_without_notices() {
        let panel = Rect::new(658.0, 580.0, 978.0, 731.0);
        assert_eq!(
            clear_of(panel, &[], Vec2::new(1280.0, 720.0), 8.0),
            Some(Rect::new(658.0, 569.0, 978.0, 720.0))
        );
    }

    #[test]
    fn a_panel_larger_than_the_screen_has_no_place() {
        let panel = Rect::new(0.0, 0.0, 900.0, 100.0);
        assert_eq!(clear_of(panel, &[], Vec2::new(800.0, 600.0), 8.0), None);
    }

    #[test]
    fn a_panel_that_fits_without_notices_is_only_clamped() {
        let panel = Rect::new(700.0, 100.0, 1020.0, 251.0); // half off the right edge
        let placed = clear_of(panel, &[], Vec2::new(800.0, 600.0), 8.0).expect("it fits");
        assert_eq!(placed, Rect::new(480.0, 100.0, 800.0, 251.0));
        assert_eq!(placed.size(), panel.size());
    }

    #[test]
    fn text_bounds_of_an_empty_node_is_none() {
        let bounds = text_bounds(
            &ComputedNode::default(),
            &UiGlobalTransform::default(),
            &TextLayoutInfo::default(),
            None,
        );
        assert_eq!(bounds, None);
    }

    fn window(width: u32, height: u32) -> Window {
        Window {
            resolution: bevy::window::WindowResolution::new(width, height)
                .with_scale_factor_override(1.0),
            ..default()
        }
    }

    /// A laid-out panel of `size` at `at` (its centre) with one child.
    fn spawn_panel(world: &mut World, size: Vec2, at: Vec2) -> (Entity, Entity) {
        let panel = world
            .spawn((
                Floating,
                ComputedNode { size, ..default() },
                UiGlobalTransform::from_xy(at.x, at.y),
                Visibility::Inherited,
                InheritedVisibility::VISIBLE,
            ))
            .id();
        let line = world
            .spawn((
                UiGlobalTransform::from_xy(at.x, at.y + 44.5),
                Visibility::Inherited,
                InheritedVisibility::VISIBLE,
            ))
            .id();
        world.entity_mut(panel).add_child(line);
        (panel, line)
    }

    fn translation(world: &World, entity: Entity) -> Vec2 {
        world
            .get::<UiGlobalTransform>(entity)
            .expect("a transform")
            .translation
    }

    #[test]
    fn separation_clamps_the_panel_and_child_with_no_visible_text() {
        let mut world = World::new();
        world.insert_resource(KeepClearPlugin::default());
        world.spawn((window(1280, 720), PrimaryWindow));
        // A laid-out panel goes 11 pixels below the screen. No text is marked,
        // so an empty-stack early return would be a bug.
        let (panel, line) =
            spawn_panel(&mut world, Vec2::new(320.0, 151.0), Vec2::new(818.0, 655.5));

        world
            .run_system_once(keep_floating_clear)
            .expect("run the separation");
        assert_eq!(translation(&world, panel), Vec2::new(818.0, 644.5));
        assert_eq!(translation(&world, line), Vec2::new(818.0, 689.0));
        assert!(world.get::<InheritedVisibility>(panel).unwrap().get());
        assert!(world.get::<InheritedVisibility>(line).unwrap().get());
    }

    #[derive(Resource, Default)]
    struct Changes(u32);

    /// Counts the frames a `Visibility` was changed before `Update`.
    fn count_changes(mut changes: ResMut<Changes>, changed: Query<(), Changed<Visibility>>) {
        changes.0 += changed.iter().count() as u32;
    }

    #[test]
    fn a_panel_with_no_clear_place_is_hidden_for_the_frame_and_retried() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, KeepClearPlugin::default()))
            .init_resource::<Changes>()
            .add_systems(Update, count_changes);
        app.world_mut().spawn((window(800, 600), PrimaryWindow));
        // Wider than the screen: no place at all.
        let (panel, line) = spawn_panel(
            app.world_mut(),
            Vec2::new(900.0, 100.0),
            Vec2::new(450.0, 50.0),
        );
        let hidden = |app: &App, entity| {
            !app.world()
                .get::<InheritedVisibility>(entity)
                .unwrap()
                .get()
        };

        app.update();
        assert!(hidden(&app, panel) && hidden(&app, line));
        assert_eq!(
            *app.world().get::<Visibility>(panel).unwrap(),
            Visibility::Inherited,
            "the wanted visibility is not changed"
        );
        // `Update` of the next frame sees the panel's `Visibility` changed, which
        // is what makes propagation restore it. The two spawned entities counted
        // in the first frame, the panel's mark is the third.
        app.update();
        assert_eq!(app.world().resource::<Changes>().0, 3);

        // Propagation restored them (done by hand: no `VisibilityPlugin` here),
        // and the panel is tried, and hidden, again.
        for entity in [panel, line] {
            *app.world_mut()
                .get_mut::<InheritedVisibility>(entity)
                .unwrap() = InheritedVisibility::VISIBLE;
        }
        app.update();
        assert!(hidden(&app, panel) && hidden(&app, line));
        assert_eq!(translation(app.world(), panel), Vec2::new(450.0, 50.0));
    }

    #[test]
    fn the_plugin_without_a_floating_panel_does_nothing() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, KeepClearPlugin::default()));
        app.world_mut().spawn((window(800, 600), PrimaryWindow));
        app.update();
        app.update();
    }
}
