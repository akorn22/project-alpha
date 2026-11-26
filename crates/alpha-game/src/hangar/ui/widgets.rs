use super::{
    AlignItems, BackgroundColor, Bundle, ButtonVisual, ChildSpawnerCommands, Color, FlexDirection,
    FontSize, HangarAction, Justify, JustifyContent, Node, Outline, Pickable, String, Text,
    TextColor, TextFont, TextLayout, UiRect, Vec, default, format, percent, px,
};

pub(super) fn panel() -> (Node, BackgroundColor, Outline) {
    (
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(12.0)),
            row_gap: px(8.0),
            ..default()
        },
        BackgroundColor(Color::srgba(0.03, 0.05, 0.082, 0.88)),
        Outline::new(px(1.0), px(0.0), Color::srgba(0.2, 0.35, 0.5, 0.55)),
    )
}

pub(super) fn text_font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

pub(super) fn label(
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

pub(super) fn title(text: impl Into<String>) -> (Text, TextFont, TextColor, Pickable) {
    label(text, 13.0, Color::srgb(0.55, 0.82, 1.0))
}

pub(super) fn divider() -> impl Bundle {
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

pub(super) fn spawn_action(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    action: HangarAction,
    primary: bool,
) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(9.0), px(6.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(button_background(primary, false)),
            Outline::new(px(1.0), px(0.0), button_outline(primary, false)),
            ButtonVisual { primary },
            action,
        ))
        .with_children(|button| {
            button.spawn(label(
                text,
                10.0,
                if primary {
                    Color::srgb(0.85, 0.95, 1.0)
                } else {
                    Color::srgb(0.62, 0.72, 0.82)
                },
            ));
        });
}

pub(super) fn button_background(primary: bool, hovered: bool) -> Color {
    match (primary, hovered) {
        (true, false) => Color::srgba(0.12, 0.32, 0.5, 0.95),
        (true, true) => Color::srgba(0.19, 0.44, 0.66, 1.0),
        (false, false) => Color::srgba(0.08, 0.13, 0.19, 0.9),
        (false, true) => Color::srgba(0.15, 0.25, 0.36, 0.96),
    }
}

pub(super) fn button_outline(primary: bool, hovered: bool) -> Color {
    match (primary, hovered) {
        (true, false) => Color::srgba(0.4, 0.8, 1.0, 0.8),
        (true, true) => Color::srgba(0.68, 0.92, 1.0, 1.0),
        (false, false) => Color::srgba(0.3, 0.42, 0.55, 0.55),
        (false, true) => Color::srgba(0.5, 0.7, 0.9, 0.85),
    }
}

pub(super) const GOOD: Color = Color::srgb(0.45, 0.9, 0.6);
pub(super) const BAD: Color = Color::srgb(0.95, 0.5, 0.42);
pub(super) const DIM: Color = Color::srgb(0.5, 0.62, 0.72);
pub(super) const VALUE: Color = Color::srgb(0.88, 0.94, 1.0);
pub(super) const ACCENT: Color = Color::srgb(0.55, 0.82, 1.0);

/// A change against the scenario default: text and whether it is good.
pub(super) type Change = Option<(String, bool)>;

/// The change from `base` to `current`, if it is visible at `precision`
/// decimals. `higher_is_better` decides its colour.
pub(super) fn change(
    current: f32,
    base: Option<f32>,
    precision: usize,
    higher_is_better: bool,
) -> Change {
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

pub(super) fn card(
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

pub(super) fn stat_row(
    parent: &mut ChildSpawnerCommands,
    name: &str,
    value: String,
    delta: Change,
) {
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

pub(super) fn bar(parent: &mut ChildSpawnerCommands, fraction: f32, color: Color) {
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

pub(super) fn capitalise(id: &str) -> String {
    let text = id.replace('_', " ");
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

pub(super) fn counted_list(names: impl IntoIterator<Item = String>) -> String {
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
