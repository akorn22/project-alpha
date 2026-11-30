//! The overworld window: every screen the player opens with a key while
//! flying (Intel, Inventory) is a tab of one window of one size, so a player
//! who remembers one key can reach the rest. The clock stops while it is open.
//! It does not open while docked, in an encounter or with wreckage waiting.

use alpha_campaign::{Campaign, TimeSpeed};
use bevy::prelude::*;

use super::ActiveCampaign;
use super::prebattle::{screen_panel, screen_root};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, DIM};

/// One tab of the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tab {
    Intel,
    Inventory,
}

impl Tab {
    const ALL: [Tab; 2] = [Tab::Intel, Tab::Inventory];

    fn name(self) -> &'static str {
        match self {
            Tab::Intel => "Intel",
            Tab::Inventory => "Inventory",
        }
    }

    pub(super) fn key(self) -> KeyCode {
        match self {
            Tab::Intel => KeyCode::KeyI,
            Tab::Inventory => KeyCode::KeyC,
        }
    }

    fn key_name(self) -> &'static str {
        match self {
            Tab::Intel => "I",
            Tab::Inventory => "C",
        }
    }
}

/// Which tab is open, and the clock speed the window stopped.
#[derive(Resource, Default)]
pub(super) struct Overworld {
    tab: Option<Tab>,
    resume: Option<TimeSpeed>,
}

impl Overworld {
    #[must_use]
    pub(super) fn is_open(&self) -> bool {
        self.tab.is_some()
    }

    #[must_use]
    pub(super) fn showing(&self, tab: Tab) -> bool {
        self.tab == Some(tab)
    }

    /// Show `tab`: open the window and stop the clock, or switch tab if it is
    /// open already. It does not open while docked, in an encounter or with
    /// wreckage waiting.
    pub(super) fn open(&mut self, tab: Tab, campaign: &mut Campaign) {
        if self.is_open() {
            self.tab = Some(tab);
        } else if !campaign.is_docked()
            && campaign.encounter().is_none()
            && campaign.wreckage().is_none()
        {
            self.tab = Some(tab);
            self.resume = (campaign.speed != TimeSpeed::Paused).then_some(campaign.speed);
            campaign.speed = TimeSpeed::Paused;
        }
    }

    /// Open on `tab`, or close if it is the one showing.
    pub(super) fn toggle(&mut self, tab: Tab, campaign: &mut Campaign) {
        if self.showing(tab) {
            self.close(campaign);
        } else {
            self.open(tab, campaign);
        }
    }

    /// Close the window and give the clock back.
    pub(super) fn close(&mut self, campaign: &mut Campaign) {
        self.tab = None;
        if let Some(speed) = self.resume.take() {
            campaign.speed = speed;
        }
    }
}

#[derive(Component)]
struct Root;

/// A tab button.
#[derive(Component)]
struct TabButton(Tab);

/// What the window shows, to build it again only when that changes.
#[derive(Debug, Clone, PartialEq)]
enum View {
    Intel(super::intel::View),
    Inventory(super::inventory::View),
}

pub(super) struct OverworldPlugin;

impl Plugin for OverworldPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Overworld>()
            .add_observer(on_tab_click)
            .add_systems(
                Update,
                (input, sync)
                    .chain()
                    .after(super::input)
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mut overworld: ResMut<Overworld>,
    mut campaign: ResMut<ActiveCampaign>,
    pause: Res<crate::ui::menu::PauseMenu>,
    report: Res<super::report::Report>,
) {
    let campaign = &mut campaign.0;
    if overworld.is_open() {
        if keys.just_pressed(KeyCode::Escape) {
            overworld.close(campaign);
        } else if keys.just_pressed(KeyCode::Tab) {
            let next = Tab::ALL
                .iter()
                .cycle()
                .skip_while(|tab| !overworld.showing(**tab))
                .nth(1)
                .copied();
            overworld.tab = next;
        } else if let Some(tab) = Tab::ALL
            .into_iter()
            .find(|tab| keys.just_pressed(tab.key()))
        {
            overworld.toggle(tab, campaign);
        }
    } else if !pause.is_open()
        && !report.is_open()
        && let Some(tab) = Tab::ALL
            .into_iter()
            .find(|tab| keys.just_pressed(tab.key()))
    {
        overworld.open(tab, campaign);
    }
}

fn on_tab_click(
    click: On<PointerClick>,
    buttons: Query<&TabButton>,
    mut overworld: ResMut<Overworld>,
) {
    if let Ok(TabButton(tab)) = buttons.get(click.event_target())
        && overworld.is_open()
    {
        overworld.tab = Some(*tab);
    }
}

fn sync(
    mut commands: Commands,
    overworld: Res<Overworld>,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    existing: Query<Entity, With<Root>>,
    mut shown: Local<Option<(Tab, View)>>,
) {
    let Some(tab) = overworld.tab else {
        for root in &existing {
            commands.entity(root).despawn();
        }
        *shown = None;
        return;
    };
    let campaign = &campaign.0;
    let view = match tab {
        Tab::Intel => View::Intel(super::intel::view_of(campaign)),
        Tab::Inventory => View::Inventory(super::inventory::view_of(campaign)),
    };
    if shown
        .as_ref()
        .is_some_and(|(was, now)| *was == tab && *now == view)
        && !existing.is_empty()
    {
        return;
    }
    for root in &existing {
        commands.entity(root).despawn();
    }
    let root = screen_root(&mut commands, "overworld window");
    commands.entity(root).insert((Root, GlobalZIndex(80)));
    commands.entity(root).with_children(|root| {
        let (mut node, background, outline) = screen_panel();
        // One size for every tab.
        node.width = px(800.0);
        node.height = px(600.0);
        node.overflow = Overflow::clip();
        root.spawn((node, background, outline, super::hud::BlocksMap))
            .with_children(|panel| {
                panel
                    .spawn(Node {
                        column_gap: px(6.0),
                        ..default()
                    })
                    .with_children(|strip| {
                        for each in Tab::ALL {
                            let on = each == tab;
                            strip
                                .spawn((
                                    Node {
                                        padding: UiRect::axes(px(14.0), px(5.0)),
                                        ..default()
                                    },
                                    BackgroundColor(kit::toggle_background(on)),
                                    Outline::new(px(1.0), px(0.0), kit::toggle_outline(on)),
                                    TabButton(each),
                                    Pickable::default(),
                                ))
                                .with_child(kit::label(
                                    format!("{} ({})", each.name(), each.key_name()),
                                    kit::size::BODY + 1.0,
                                    kit::toggle_text(on),
                                ));
                        }
                        strip.spawn((
                            kit::label("Tab switches, Esc closes", kit::size::SMALL, DIM),
                            Node {
                                margin: UiRect::left(Val::Auto),
                                align_self: AlignSelf::Center,
                                ..default()
                            },
                        ));
                    });
                panel.spawn(kit::divider());
                match &view {
                    View::Intel(view) => super::intel::content(panel, campaign, view),
                    View::Inventory(view) => {
                        super::inventory::content(panel, campaign, content.db(), view);
                    }
                }
            });
    });
    *shown = Some((tab, view));
}
