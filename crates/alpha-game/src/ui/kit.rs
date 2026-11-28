//! The shared UI kit: colours, glass panels, labels, buttons, cards and stat
//! rows used by the menus and the hangar, so every screen speaks the same
//! visual language as the combat HUD.

use bevy::prelude::*;
use bevy::text::FontSize;

use crate::render::glyphs::{self, Glyph, glyph_color};

// --------------------------------------------------------------------------
// Tokens
// --------------------------------------------------------------------------

/// Good news: a better number, a ready state.
pub const GOOD: Color = Color::srgb(0.45, 0.9, 0.6);
/// Bad news: a worse number, a blocked state.
pub const BAD: Color = Color::srgb(0.95, 0.5, 0.42);
/// Secondary text.
pub const DIM: Color = Color::srgb(0.5, 0.62, 0.72);
/// Primary text.
pub const VALUE: Color = Color::srgb(0.88, 0.94, 1.0);
/// Headings and highlights.
pub const ACCENT: Color = Color::srgb(0.55, 0.82, 1.0);

/// The dark veil over the game behind pause and tactical overlays.
pub const VEIL: Color = Color::srgba(0.0, 0.0, 0.0, 0.55);

/// Text sizes.
pub mod size {
    pub const WORDMARK: f32 = 46.0;
    pub const TITLE: f32 = 22.0;
    pub const HEADING: f32 = 13.0;
    pub const BODY: f32 = 13.0;
    pub const SMALL: f32 = 10.5;
}

pub const PANEL_FILL: Color = Color::srgba(0.03, 0.05, 0.082, 0.88);
pub const PANEL_EDGE: Color = Color::srgba(0.2, 0.35, 0.5, 0.55);

// --------------------------------------------------------------------------
// Panels and text
// --------------------------------------------------------------------------

/// A glass panel: dark blue fill, thin accent border, column layout.
pub fn panel() -> (Node, BackgroundColor, Outline) {
    (
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(12.0)),
            row_gap: px(8.0),
            ..default()
        },
        BackgroundColor(PANEL_FILL),
        Outline::new(px(1.0), px(0.0), PANEL_EDGE),
    )
}

pub fn text_font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

pub fn label(
    text: impl Into<String>,
    size: f32,
    color: Color,
) -> (Text, TextFont, TextColor, Pickable) {
    (
        Text::new(text),
        text_font(size),
        TextColor(color),
        Pickable::IGNORE,
    )
}

pub fn title(text: impl Into<String>) -> (Text, TextFont, TextColor, Pickable) {
    label(text, size::HEADING, ACCENT)
}

pub fn divider() -> impl Bundle {
    (
        Node {
            height: px(1.0),
            width: percent(100.0),
            margin: UiRect::vertical(px(2.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.18, 0.3, 0.42, 0.7)),
        Pickable::IGNORE,
    )
}

/// A module glyph (see [`glyphs`]) drawn from rotated UI nodes, `size` px
/// square, pointing right.
pub fn glyph_icon(parent: &mut ChildSpawnerCommands, glyph: Glyph, size: f32) {
    let color = glyph_color(glyph).to_srgba();
    parent
        .spawn((
            Node {
                width: px(size),
                height: px(size),
                flex_shrink: 0.0,
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|icon| {
            for part in glyphs::parts(glyph) {
                let (width, height) = (part.size.x * size, part.size.y * size);
                let shade = 0.3 + 0.65 * part.shade;
                icon.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: px(width),
                        height: px(height),
                        left: px((0.5 + part.offset.x) * size - width * 0.5),
                        top: px((0.5 - part.offset.y) * size - height * 0.5),
                        ..default()
                    },
                    UiTransform::from_rotation(Rot2::radians(-part.rotation)),
                    BackgroundColor(Color::srgb(
                        color.red * shade,
                        color.green * shade,
                        color.blue * shade,
                    )),
                    Pickable::IGNORE,
                ));
            }
        });
}

/// A small coloured tag, for example a difficulty.
pub fn badge(text: &str, color: Color) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(px(7.0), px(2.0)),
            ..default()
        },
        BackgroundColor(color.with_alpha(0.18)),
        Outline::new(px(1.0), px(0.0), color.with_alpha(0.8)),
        children![label(text, size::SMALL, color)],
        Pickable::IGNORE,
    )
}

// --------------------------------------------------------------------------
// Buttons
// --------------------------------------------------------------------------

pub fn button_background(primary: bool, hovered: bool) -> Color {
    match (primary, hovered) {
        (true, false) => Color::srgba(0.12, 0.32, 0.5, 0.95),
        (true, true) => Color::srgba(0.19, 0.44, 0.66, 1.0),
        (false, false) => Color::srgba(0.08, 0.13, 0.19, 0.9),
        (false, true) => Color::srgba(0.15, 0.25, 0.36, 0.96),
    }
}

pub fn button_outline(primary: bool, hovered: bool) -> Color {
    match (primary, hovered) {
        (true, false) => Color::srgba(0.4, 0.8, 1.0, 0.8),
        (true, true) => Color::srgba(0.68, 0.92, 1.0, 1.0),
        (false, false) => Color::srgba(0.3, 0.42, 0.55, 0.55),
        (false, true) => Color::srgba(0.5, 0.7, 0.9, 0.85),
    }
}

/// Toggles that live on a screen all the time (the HUD's) are quiet: an "on"
/// toggle is a thin bright outline and bright text, not a bright fill that
/// pulls the eye away from the game.
pub fn toggle_background(on: bool) -> Color {
    if on {
        Color::srgba(0.08, 0.15, 0.22, 0.75)
    } else {
        Color::srgba(0.06, 0.1, 0.15, 0.55)
    }
}

pub fn toggle_outline(on: bool) -> Color {
    if on {
        Color::srgba(0.4, 0.8, 1.0, 0.75)
    } else {
        Color::srgba(0.3, 0.42, 0.55, 0.4)
    }
}

pub fn toggle_text(on: bool) -> Color {
    if on { ACCENT } else { DIM }
}

// --------------------------------------------------------------------------
// Cards and rows
// --------------------------------------------------------------------------

/// A change against a reference: text and whether it is good.
pub type Change = Option<(String, bool)>;

/// The change from `base` to `current`, if it is visible at `precision`
/// decimals. `higher_is_better` decides its colour.
#[must_use]
pub fn change(current: f32, base: Option<f32>, precision: usize, higher_is_better: bool) -> Change {
    let delta = current - base?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let threshold = 0.5 * 10_f32.powi(-(precision as i32));
    (delta.abs() >= threshold).then(|| {
        (
            format!("{delta:+.precision$}"),
            (delta > 0.0) == higher_is_better,
        )
    })
}

/// A titled box inside a panel.
pub fn card(
    parent: &mut ChildSpawnerCommands,
    heading: &str,
    body: impl FnOnce(&mut ChildSpawnerCommands),
) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(9.0)),
                row_gap: px(4.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.085, 0.13, 0.85)),
            Outline::new(px(1.0), px(0.0), Color::srgba(0.16, 0.28, 0.4, 0.6)),
            Pickable::IGNORE,
        ))
        .with_children(|card| {
            card.spawn(label(heading, 10.5, ACCENT));
            body(card);
        });
}

/// A name on the left, a value and an optional change on the right.
pub fn stat_row(parent: &mut ChildSpawnerCommands, name: &str, value: String, delta: Change) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(8.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|row| {
            row.spawn((
                label(name, 11.5, DIM),
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
            ));
            row.spawn(label(value, 12.0, VALUE));
            let (text, color) = delta.map_or((String::new(), DIM), |(text, good)| {
                (text, if good { GOOD } else { BAD })
            });
            row.spawn((
                label(text, 10.5, color),
                Node {
                    width: px(58.0),
                    ..default()
                },
                TextLayout::justify(Justify::Right),
            ));
        });
}

/// A name and a value that wraps inside the row, for facts with long values
/// (a fleet list).
pub fn fact_row(parent: &mut ChildSpawnerCommands, name: &str, value: String) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::FlexStart,
                column_gap: px(12.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|row| {
            row.spawn((
                label(name, 11.5, DIM),
                Node {
                    width: percent(32.0),
                    flex_shrink: 0.0,
                    ..default()
                },
            ));
            row.spawn((
                label(value, 12.0, VALUE),
                Node {
                    flex_grow: 1.0,
                    flex_basis: px(0.0),
                    ..default()
                },
                TextLayout::justify(Justify::Right),
            ));
        });
}

/// A thin horizontal bar filled to `fraction`.
pub fn bar(parent: &mut ChildSpawnerCommands, fraction: f32, color: Color) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                height: px(4.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.3, 0.4, 0.5, 0.25)),
            Pickable::IGNORE,
        ))
        .with_children(|track| {
            track.spawn((
                Node {
                    width: percent(fraction.clamp(0.0, 1.0) * 100.0),
                    height: percent(100.0),
                    ..default()
                },
                BackgroundColor(color),
                Pickable::IGNORE,
            ));
        });
}

/// `light_plating` as `Light plating`.
#[must_use]
pub fn capitalise(id: &str) -> String {
    let text = id.replace('_', " ");
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Names with repeats folded: `2x Pulse Laser, Autocannon`.
#[must_use]
pub fn counted_list(names: impl IntoIterator<Item = String>) -> String {
    let mut counted: Vec<(String, usize)> = Vec::new();
    for name in names {
        match counted.iter_mut().find(|(seen, _)| *seen == name) {
            Some((_, count)) => *count += 1,
            None => counted.push((name, 1)),
        }
    }
    counted
        .iter()
        .map(|(name, count)| {
            if *count > 1 {
                format!("{count}x {name}")
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}
