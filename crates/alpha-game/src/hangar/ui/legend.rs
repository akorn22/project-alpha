//! The legend card: what slot colours, glyphs and sizes mean.

use alpha_content::defs::WeaponClass;

use super::widgets::{DIM, VALUE, divider, label, panel, title};
use super::{
    AlignItems, BackgroundColor, ChildSpawnerCommands, Color, Display, FlexDirection, GlobalZIndex,
    HangarUi, Node, Pickable, PositionType, Query, Res, UiRect, With, default, px,
};
use crate::render::glyphs::{Glyph, class_color};
use crate::ui::kit::glyph_icon;

/// The legend card, shown or hidden with the LEGEND button or `I`.
#[derive(bevy::prelude::Component)]
pub(super) struct LegendCard;

pub(super) fn spawn_legend(parent: &mut ChildSpawnerCommands, bottom: f32) {
    let (node, _, outline) = panel();
    let background = BackgroundColor(Color::srgba(0.03, 0.05, 0.082, 0.98));
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(16.0),
                bottom: px(bottom),
                width: px(250.0),
                display: Display::None,
                row_gap: px(5.0),
                ..node
            },
            background,
            outline,
            GlobalZIndex(20),
            Pickable::IGNORE,
            LegendCard,
        ))
        .with_children(|card| {
            card.spawn(title("LEGEND"));
            card.spawn(divider());
            card.spawn(label("Weapon slots: colour = class", 10.5, DIM));
            for (class, name) in [
                (Some(WeaponClass::Ballistic), "ballistic"),
                (Some(WeaponClass::Energy), "energy"),
                (Some(WeaponClass::Missile), "missile"),
                (None, "any class"),
            ] {
                row(card, |left| swatch(left, class_color(class)), name);
            }
            card.spawn(label("Modules: shape = category", 10.5, DIM));
            for (glyph, name) in [
                (Glyph::Gun, "ballistic weapon"),
                (Glyph::Emitter, "energy weapon"),
                (Glyph::Pod, "missile weapon"),
                (Glyph::Thruster, "thruster"),
                (Glyph::Shield, "shield"),
                (Glyph::Reactor, "reactor"),
                (Glyph::Battery, "battery"),
                (Glyph::Support, "support system"),
            ] {
                row(card, |left| glyph_icon(left, glyph, 18.0), name);
            }
            card.spawn(label("Slot size = footprint", 10.5, DIM));
            card.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::FlexEnd,
                column_gap: px(14.0),
                ..default()
            })
            .with_children(|sizes| {
                for (side, name) in [(10.0, "small"), (16.0, "medium"), (24.0, "large")] {
                    sizes
                        .spawn(Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            row_gap: px(2.0),
                            ..default()
                        })
                        .with_children(|size| {
                            size.spawn((
                                Node {
                                    width: px(side),
                                    height: px(side),
                                    ..default()
                                },
                                BackgroundColor(Color::srgb(0.5, 0.62, 0.72)),
                                Pickable::IGNORE,
                            ));
                            size.spawn(label(name, 9.5, DIM));
                        });
                }
            });
        });
}

fn row(
    parent: &mut ChildSpawnerCommands,
    icon: impl FnOnce(&mut ChildSpawnerCommands),
    name: &str,
) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(8.0),
            padding: UiRect::left(px(4.0)),
            ..default()
        })
        .with_children(|row| {
            icon(row);
            row.spawn(label(name, 11.0, VALUE));
        });
}

fn swatch(parent: &mut ChildSpawnerCommands, color: Color) {
    parent.spawn((
        Node {
            width: px(18.0),
            height: px(10.0),
            ..default()
        },
        BackgroundColor(color),
        Pickable::IGNORE,
    ));
}

pub(super) fn update_legend(ui: Res<HangarUi>, mut card: Query<&mut Node, With<LegendCard>>) {
    if let Ok(mut node) = card.single_mut() {
        let display = if ui.legend_open {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}
