//! The arena minimap, top right: one dot per ship, a ring on the selected
//! target and a rectangle for what the camera shows.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::arena::Arena;
use crate::ship::{PlayerShip, SelectedTarget, ShipBody, Team};

/// Minimap width in logical pixels; the height follows the arena's shape.
const WIDTH: f32 = 220.0;
const MAX_HEIGHT: f32 = 180.0;

#[derive(Component)]
pub(super) struct Minimap;

/// The camera's visible area.
#[derive(Component)]
pub(super) struct MinimapView;

/// The dot for one ship.
#[derive(Component)]
pub(super) struct MinimapDot(Entity);

pub(super) fn spawn_minimap(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Name::new("minimap"),
            Node {
                width: px(WIDTH),
                height: px(WIDTH * 0.625),
                border: UiRect::all(px(1.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.04, 0.08, 0.8)),
            BorderColor::all(Color::srgba(0.25, 0.45, 0.7, 0.6)),
            Minimap,
        ))
        .with_children(|map| {
            map.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    border: UiRect::all(px(1.0)),
                    ..default()
                },
                BorderColor::all(Color::srgba(0.7, 0.85, 1.0, 0.35)),
                MinimapView,
            ));
        });
}

/// Arena position as a fraction of the minimap, (0, 0) top left.
fn map_fraction(position: Vec2, half: Vec2) -> Vec2 {
    let half = half.max(Vec2::ONE);
    Vec2::new(
        (position.x + half.x) / (2.0 * half.x),
        (half.y - position.y) / (2.0 * half.y),
    )
    .clamp(Vec2::ZERO, Vec2::ONE)
}

fn dot_style(team: Team, player: bool, selected: bool) -> (f32, Color, Color) {
    let fill = if player {
        Color::srgb(0.9, 0.98, 1.0)
    } else {
        match team {
            Team::Player => Color::srgb(0.4, 0.85, 1.0),
            Team::Hostile => Color::srgb(1.0, 0.4, 0.3),
        }
    };
    let ring = if selected {
        Color::srgb(0.86, 0.72, 0.55)
    } else {
        Color::NONE
    };
    let size = if player || selected { 8.0 } else { 6.0 };
    (size, fill, ring)
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn update_minimap(
    mut commands: Commands,
    arena: Option<Res<Arena>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Transform, &Projection), With<Camera2d>>,
    ships: Query<(Entity, &ShipBody, &Team, Has<PlayerShip>)>,
    player: Query<&SelectedTarget, With<PlayerShip>>,
    mut map: Query<(Entity, &mut Node), (With<Minimap>, Without<MinimapDot>, Without<MinimapView>)>,
    mut view: Query<&mut Node, (With<MinimapView>, Without<Minimap>, Without<MinimapDot>)>,
    mut dots: Query<
        (
            Entity,
            &MinimapDot,
            &mut Node,
            &mut BackgroundColor,
            &mut BorderColor,
        ),
        (Without<Minimap>, Without<MinimapView>),
    >,
) {
    let (Some(arena), Ok((map_entity, mut map_node))) = (arena, map.single_mut()) else {
        return;
    };
    let half = arena.0.half_extents.max(Vec2::ONE);
    let height = (WIDTH * half.y / half.x).clamp(40.0, MAX_HEIGHT);
    if map_node.height != px(height) {
        map_node.height = px(height);
    }

    if let (Ok(window), Ok((transform, Projection::Orthographic(ortho))), Ok(mut view)) =
        (window.single(), camera.single(), view.single_mut())
    {
        let extent = Vec2::new(window.width(), window.height()) * ortho.scale * 0.5;
        let center = transform.translation.truncate();
        let top_left = map_fraction(center + Vec2::new(-extent.x, extent.y), half);
        let bottom_right = map_fraction(center + Vec2::new(extent.x, -extent.y), half);
        view.left = percent(top_left.x * 100.0);
        view.top = percent(top_left.y * 100.0);
        view.width = percent((bottom_right.x - top_left.x) * 100.0);
        view.height = percent((bottom_right.y - top_left.y) * 100.0);
    }

    let target = player.single().ok().and_then(|selected| selected.entity);
    let mut drawn = Vec::new();
    for (dot_entity, dot, mut node, mut fill, mut border) in &mut dots {
        let Ok((_, body, team, is_player)) = ships.get(dot.0) else {
            commands.entity(dot_entity).despawn();
            continue;
        };
        drawn.push(dot.0);
        let (size, fill_color, ring) = dot_style(*team, is_player, target == Some(dot.0));
        let at = map_fraction(body.state.pos, half);
        node.left = percent(at.x * 100.0);
        node.top = percent(at.y * 100.0);
        node.width = px(size);
        node.height = px(size);
        node.margin = UiRect::new(px(-size * 0.5), px(0.0), px(-size * 0.5), px(0.0));
        fill.0 = fill_color;
        *border = BorderColor::all(ring);
    }

    for (entity, body, team, is_player) in &ships {
        if drawn.contains(&entity) {
            continue;
        }
        let (size, fill_color, ring) = dot_style(*team, is_player, target == Some(entity));
        let at = map_fraction(body.state.pos, half);
        commands.entity(map_entity).with_child((
            Node {
                position_type: PositionType::Absolute,
                left: percent(at.x * 100.0),
                top: percent(at.y * 100.0),
                width: px(size),
                height: px(size),
                margin: UiRect::new(px(-size * 0.5), px(0.0), px(-size * 0.5), px(0.0)),
                border: UiRect::all(px(1.0)),
                ..default()
            },
            BackgroundColor(fill_color),
            BorderColor::all(ring),
            MinimapDot(entity),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_corners_map_to_minimap_corners() {
        let half = Vec2::new(1600.0, 1000.0);
        assert_eq!(map_fraction(Vec2::new(-1600.0, 1000.0), half), Vec2::ZERO);
        assert_eq!(map_fraction(Vec2::new(1600.0, -1000.0), half), Vec2::ONE);
        assert_eq!(map_fraction(Vec2::ZERO, half), Vec2::splat(0.5));
        assert_eq!(map_fraction(Vec2::new(9000.0, 0.0), half).x, 1.0);
    }
}
