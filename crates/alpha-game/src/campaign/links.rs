//! Jobs as text with links, like a web page: the stations and fleets a job
//! names are words inside its sentence. Hovering one shows its card, clicking it
//! selects it as the target (when it is in this place), and the overworld window
//! closes. Used by the intel screen and the tracked list.

use alpha_campaign::contracts::{Contract, Part};
use alpha_campaign::{Campaign, Subject};
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::cards::subject_card;
use super::logview::subject_target;
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::hover::HoverCard;
use crate::ui::kit::{self, ACCENT, DIM, VALUE, label};

/// A station or fleet named inside a sentence.
#[derive(Component, Clone, Copy)]
pub(super) struct Link(pub Subject);

pub(super) struct LinksPlugin;

impl Plugin for LinksPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_click)
            .add_observer(on_over)
            .add_observer(on_out)
            .add_systems(
                Update,
                hover_card
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

/// `job`'s sentence as a wrapping row of words, the stations and fleets it
/// names being links. Words are separate nodes so the row wraps like text.
pub(super) fn spawn_job_text(
    parent: &mut ChildSpawnerCommands,
    campaign: &Campaign,
    job: &Contract,
    size: f32,
) {
    parent
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(size * 0.4),
                row_gap: px(1.0),
                align_items: AlignItems::Center,
                flex_grow: 1.0,
                flex_basis: px(0.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|text| {
            for part in campaign.describe_parts(job) {
                match part {
                    Part::Text(words) => {
                        for word in words.split_whitespace() {
                            text.spawn(label(word, size, VALUE));
                        }
                    }
                    Part::Link(subject, name) => {
                        let here = subject_target(campaign, subject).is_some();
                        spawn_link(text, subject, &name, size, here);
                    }
                }
            }
        });
}

/// A link: underlined, bright when it can be selected here, dim when it is
/// somewhere else (it still shows its card).
fn spawn_link(
    parent: &mut ChildSpawnerCommands,
    subject: Subject,
    name: &str,
    size: f32,
    here: bool,
) {
    let color = if here { ACCENT } else { DIM };
    parent
        .spawn((
            Node {
                border: UiRect::bottom(px(1.0)),
                ..default()
            },
            BorderColor::all(color.with_alpha(0.55)),
            BackgroundColor(Color::NONE),
            Link(subject),
            Pickable::default(),
        ))
        .with_child(label(name, size, color));
}

fn on_over(over: On<PointerOver>, mut links: Query<&mut BackgroundColor, With<Link>>) {
    if let Ok(mut background) = links.get_mut(over.event_target()) {
        background.0 = kit::button_background(false, true);
    }
}

fn on_out(out: On<PointerOut>, mut links: Query<&mut BackgroundColor, With<Link>>) {
    if let Ok(mut background) = links.get_mut(out.event_target()) {
        background.0 = Color::NONE;
    }
}

fn on_click(
    click: On<PointerClick>,
    links: Query<&Link>,
    campaign: Option<ResMut<ActiveCampaign>>,
    overworld: Option<ResMut<super::overworld::Overworld>>,
) {
    let (Ok(Link(subject)), Some(mut campaign)) = (links.get(click.event_target()), campaign)
    else {
        return;
    };
    let Some(target) = subject_target(&campaign.0, *subject) else {
        return;
    };
    campaign.0.select(target);
    // Selecting from the overworld window takes the player back to the map.
    if let Some(mut overworld) = overworld
        && overworld.is_open()
    {
        overworld.close(&mut campaign.0);
    }
}

/// The card of the link under the pointer.
fn hover_card(
    hovered: Res<HoverMap>,
    links: Query<&Link>,
    campaign: Res<ActiveCampaign>,
    content: Option<Res<GameContent>>,
    mut card: ResMut<HoverCard>,
) {
    let Some(content) = content else {
        return;
    };
    let over = hovered
        .values()
        .flat_map(|entities| entities.keys())
        .find_map(|entity| links.get(*entity).ok());
    if let Some(Link(subject)) = over {
        card.show(subject_card(&campaign.0, content.db(), *subject));
    }
}
