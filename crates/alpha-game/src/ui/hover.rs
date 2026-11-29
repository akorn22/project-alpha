//! Hover cards: a small panel next to the pointer with facts about what it is
//! on. Whoever owns the thing under the pointer asks for a card each frame
//! with [`HoverCard::show`]; when nobody asks, the card is hidden.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::kit::{self, DIM, VALUE, label};

/// Distance of the card from the pointer, in logical pixels.
const GAP: f32 = 16.0;
/// Width of the card, in logical pixels.
const WIDTH: f32 = 250.0;

/// What a card says: a title and lines of text, each in its own colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub title: String,
    pub color: Color,
    pub lines: Vec<(String, Color)>,
}

impl Card {
    /// A card with a title and no lines yet.
    #[must_use]
    pub fn new(title: impl Into<String>, color: Color) -> Self {
        Self {
            title: title.into(),
            color,
            lines: Vec::new(),
        }
    }

    /// Add a line in the plain colour.
    #[must_use]
    pub fn line(mut self, text: impl Into<String>) -> Self {
        self.lines.push((text.into(), VALUE));
        self
    }

    /// Add a line in `color`.
    #[must_use]
    pub fn note(mut self, text: impl Into<String>, color: Color) -> Self {
        self.lines.push((text.into(), color));
        self
    }

    /// Add a dim line.
    #[must_use]
    pub fn dim(self, text: impl Into<String>) -> Self {
        self.note(text, DIM)
    }
}

#[derive(Resource, Default)]
pub struct HoverCard {
    request: Option<Card>,
    shown: Option<Card>,
}

impl HoverCard {
    /// Show `card` next to the pointer this frame.
    pub fn show(&mut self, card: Card) {
        self.request = Some(card);
    }
}

#[derive(Component)]
struct CardRoot;

pub struct HoverCardPlugin;

impl Plugin for HoverCardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HoverCard>()
            .add_systems(Startup, spawn)
            .add_systems(Last, render);
    }
}

fn spawn(mut commands: Commands) {
    let (mut node, background, outline) = kit::panel();
    node.position_type = PositionType::Absolute;
    node.display = Display::None;
    node.width = px(WIDTH);
    node.row_gap = px(2.0);
    node.padding = UiRect::all(px(7.0));
    commands.spawn((
        Name::new("hover card"),
        node,
        background,
        outline,
        GlobalZIndex(200),
        Pickable::IGNORE,
        CardRoot,
    ));
}

fn render(
    mut commands: Commands,
    mut card: ResMut<HoverCard>,
    window: Query<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    mut root: Query<(Entity, &mut Node), With<CardRoot>>,
) {
    let Ok((entity, mut node)) = root.single_mut() else {
        return;
    };
    let request = card.request.take();
    let cursor = window
        .single()
        .ok()
        .and_then(|window| window.cursor_position().map(|at| (at, window.size())));
    let (Some(wanted), Some((at, size))) = (request, cursor) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        card.shown = None;
        return;
    };
    if card.shown.as_ref() != Some(&wanted) {
        commands.entity(entity).despawn_children();
        commands.entity(entity).with_children(|parent| {
            parent.spawn(label(&wanted.title, 12.0, wanted.color));
            for (text, color) in &wanted.lines {
                parent.spawn(label(text, 10.0, *color));
            }
        });
        card.shown = Some(wanted);
    }
    node.display = Display::Flex;
    // The card sits to the right of and below the pointer, and flips to the
    // other side near the edges of the window.
    let (x, y) = (at.x / ui_scale.0, at.y / ui_scale.0);
    let (width, height) = (size.x / ui_scale.0, size.y / ui_scale.0);
    if x + GAP + WIDTH > width {
        node.left = Val::Auto;
        node.right = px(width - x + GAP);
    } else {
        node.right = Val::Auto;
        node.left = px(x + GAP);
    }
    if y > height * 0.6 {
        node.top = Val::Auto;
        node.bottom = px(height - y + GAP);
    } else {
        node.bottom = Val::Auto;
        node.top = px(y + GAP);
    }
}
