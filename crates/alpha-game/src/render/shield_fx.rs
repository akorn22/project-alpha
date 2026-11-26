//! The look of a shield: a glass dome that gathers opacity at its edge, with
//! ripples that spread from every hit, and a post-process pass that bends the
//! picture under the dome so the ship beneath seems to shiver behind it.
//!
//! The dome is a [`Material2d`] on a quad, drawn by `shield_dome.wesl`. The warp
//! is a fullscreen pass over the finished scene (`shield_warp.wesl`) that is
//! only active in combat, fed from the same ripples. Both read the simulation
//! (`Health`, hit events) and never write back.

use alpha_sim::shield::ShieldStatus;
use bevy::asset::{AssetPath, RenderAssetUsages, embedded_asset, embedded_path};
use bevy::core_pipeline::fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin};
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::{Core2d, Core2dSystems};
use bevy::ecs::schedule::{IntoScheduleConfigs, ScheduleConfigs, ScheduleLabel};
use bevy::ecs::system::BoxedSystem;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};
use bevy::window::PrimaryWindow;

use crate::render::fx::FxEvent;
use crate::render::hull_visuals::HullStyle;
use crate::render::style::{self, glow};
use crate::ship::{Health, ShipBody, shield_radius};
use crate::state::AppState;

pub struct ShieldFxPlugin;

impl Plugin for ShieldFxPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "shield_dome.wesl");
        embedded_asset!(app, "shield_warp.wesl");
        app.add_plugins((
            Material2dPlugin::<ShieldDomeMaterial>::default(),
            FullscreenMaterialPlugin::<ShieldWarp>::default(),
        ))
        .add_systems(OnEnter(AppState::Combat), enable_warp)
        .add_systems(OnExit(AppState::Combat), disable_warp)
        .add_systems(
            Update,
            (attach_domes, feed_ripples, update_domes, update_warp)
                .chain()
                .run_if(in_state(AppState::Combat)),
        );
        #[cfg(feature = "dev-bridge")]
        app.add_systems(Update, test_hit.run_if(in_state(AppState::Combat)));
    }
}

// --------------------------------------------------------------------------
// Ripples
// --------------------------------------------------------------------------

/// Ripples one dome shows at once.
const RIPPLES: usize = 4;
/// Seconds a ripple takes to cross the dome and fade.
const RIPPLE_LIFE: f32 = 1.0;
/// Seconds a dome takes to form when its shield comes up without a charge-up
/// (after a breach has recharged).
const BUILD_TIME: f32 = 0.5;

/// One ripple spreading across a dome from where a shot hit it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ripple {
    /// Where it started, on the rim, in dome coordinates (the dome is the unit
    /// disc, x forward in the ship's own frame).
    pub origin: Vec2,
    /// 0 when it starts, 1 when it is gone.
    pub age: f32,
    pub strength: f32,
}

impl Ripple {
    const GONE: Self = Self {
        origin: Vec2::ZERO,
        age: 1.0,
        strength: 0.0,
    };
}

/// A ship's shield dome. A child of the ship.
#[derive(Component, Debug)]
pub struct ShieldDome {
    material: Handle<ShieldDomeMaterial>,
    radius: f32,
    ripples: [Ripple; RIPPLES],
    /// The slot the next ripple takes.
    next: usize,
    /// How far the dome has formed: 0 when it has just started, 1 when whole.
    build: f32,
}

impl ShieldDome {
    /// Start a ripple at `origin` (on the rim, in dome coordinates). The
    /// oldest slot is reused when all are busy.
    pub fn ripple(&mut self, origin: Vec2, strength: f32) {
        let slot = self
            .ripples
            .iter()
            .position(|ripple| ripple.age >= 1.0)
            .unwrap_or(self.next);
        self.ripples[slot] = Ripple {
            origin: origin.normalize_or_zero(),
            age: 0.0,
            strength,
        };
        self.next = (slot + 1) % RIPPLES;
    }

    /// Age the ripples by `dt` seconds.
    pub fn advance(&mut self, dt: f32) {
        for ripple in &mut self.ripples {
            if ripple.age < 1.0 {
                ripple.age = (ripple.age + dt / RIPPLE_LIFE).min(1.0);
            }
        }
    }
}

/// How strong a ripple a hit of `damage` makes.
#[must_use]
pub fn ripple_strength(damage: f32) -> f32 {
    (damage / 45.0).clamp(0.35, 1.3)
}

// --------------------------------------------------------------------------
// The dome material
// --------------------------------------------------------------------------

/// What `shield_dome.wesl` is given.
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct DomeParams {
    /// Emissive colour and overall opacity.
    pub color: Vec4,
    pub flash: f32,
    pub time: f32,
    pub heading: f32,
    /// How far the dome has formed, from 0 to 1.
    pub build: f32,
    /// Origin (xy), age and strength of each ripple.
    pub ripples: [Vec4; RIPPLES],
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct ShieldDomeMaterial {
    #[uniform(0)]
    pub params: DomeParams,
}

impl Material2d for ShieldDomeMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("shield_dome.wesl")).with_source("embedded"),
        )
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

impl ShieldDomeMaterial {
    fn hidden() -> Self {
        Self {
            params: DomeParams {
                color: Vec4::ZERO,
                flash: 0.0,
                time: 0.0,
                heading: 0.0,
                build: 0.0,
                ripples: [Vec4::new(0.0, 0.0, 1.0, 0.0); RIPPLES],
            },
        }
    }
}

/// A quad over the unit disc whose UV runs from 0 to 1 across it.
fn dome_mesh() -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ],
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 4])
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    )
    .with_inserted_indices(bevy::mesh::Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

/// Give every ship with a shield a dome, when its visuals appear.
fn attach_domes(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ShieldDomeMaterial>>,
    ships: Query<(Entity, &ShipBody, &Health), Added<HullStyle>>,
) {
    let mut mesh = None;
    for (entity, body, health) in &ships {
        if !health
            .shield
            .as_ref()
            .is_some_and(alpha_sim::shield::ShieldState::present)
        {
            continue;
        }
        let mesh = mesh.get_or_insert_with(|| meshes.add(dome_mesh())).clone();
        let radius = shield_radius(&body.hull);
        let material = materials.add(ShieldDomeMaterial::hidden());
        commands.entity(entity).with_children(|parent| {
            parent.spawn((
                Name::new("shield dome"),
                Mesh2d(mesh),
                MeshMaterial2d(material.clone()),
                Transform::from_xyz(0.0, 0.0, 0.5).with_scale(Vec3::ZERO),
                ShieldDome {
                    material,
                    radius,
                    ripples: [Ripple::GONE; RIPPLES],
                    next: 0,
                    build: 0.0,
                },
            ));
        });
    }
}

/// `F8` in a bridge build: a shield hit on the player's ship from the upper
/// right, to look at the ripple without waiting for a fight.
#[cfg(feature = "dev-bridge")]
fn test_hit(
    keys: Res<ButtonInput<KeyCode>>,
    mut events: MessageWriter<FxEvent>,
    player: Query<(Entity, &ShipBody), With<crate::ship::PlayerShip>>,
) {
    use alpha_sim::damage::DamageType;
    if !keys.just_pressed(KeyCode::F8) {
        return;
    }
    let Ok((target, body)) = player.single() else {
        return;
    };
    let direction = Vec2::new(0.6, 0.8);
    events.write(FxEvent::Hit {
        target,
        point: body.state.pos + direction * shield_radius(&body.hull),
        direction: -direction,
        damage: 60.0,
        damage_type: DamageType::Kinetic,
        shield: true,
        stripped: false,
        player: true,
    });
}

/// Start a ripple on the dome of the ship a shield hit landed on.
fn feed_ripples(
    mut events: MessageReader<FxEvent>,
    ships: Query<&ShipBody>,
    mut domes: Query<(&mut ShieldDome, &ChildOf)>,
) {
    for event in events.read() {
        let FxEvent::Hit {
            point,
            damage,
            shield: true,
            target,
            ..
        } = *event
        else {
            continue;
        };
        let Ok(body) = ships.get(target) else {
            continue;
        };
        // Into the ship's own frame, so the ripple rotates with it.
        let local = Vec2::from_angle(-body.state.heading).rotate(point - body.state.pos);
        for (mut dome, parent) in &mut domes {
            if parent.parent() == target {
                let origin = local / dome.radius.max(f32::EPSILON);
                dome.ripple(origin, ripple_strength(damage));
            }
        }
    }
}

/// What a dome looks like right now.
#[derive(Debug, Clone, Copy, PartialEq)]
struct DomeLook {
    opacity: f32,
    /// Brightening after a hit, 1 down to 0.
    flash: f32,
    /// How far the shield's charge-up has got, while it has one. A dome that
    /// is simply up forms on its own clock.
    charge: Option<f32>,
}

/// The dome's look, or `None` when it should not be seen: a shield that is
/// down for any reason (breached, recharging, switched off) shows nothing. A
/// raised shield is a faint glass, brightening where it is hit, and while it
/// charges up the dome forms.
fn dome_look(health: &Health) -> Option<DomeLook> {
    let shield = health.shield.as_ref().filter(|shield| shield.present())?;
    let opacity = 0.38 + 0.12 * shield.fraction();
    match shield.status {
        ShieldStatus::Up => Some(DomeLook {
            opacity,
            flash: (1.0 - shield.since_last_damage / 0.45)
                .clamp(0.0, 1.0)
                .powi(2),
            charge: None,
        }),
        ShieldStatus::ChargingUp => Some(DomeLook {
            opacity,
            flash: 0.0,
            charge: Some(
                (1.0 - shield.chargeup_remaining / shield.chargeup_time.max(f32::EPSILON))
                    .clamp(0.0, 1.0),
            ),
        }),
        _ => None,
    }
}

/// How much of its final size a dome has at `build`: it leaps out and settles.
#[must_use]
pub fn formed(build: f32) -> f32 {
    let remaining = 1.0 - build.clamp(0.0, 1.0);
    1.0 - remaining * remaining
}

/// The dome's colour, the same in every state it is shown in.
fn dome_color() -> Color {
    glow(style::SHIELD, 1.1)
}

fn update_domes(
    time: Res<Time<Real>>,
    mut materials: ResMut<Assets<ShieldDomeMaterial>>,
    ships: Query<(&Health, &ShipBody)>,
    mut domes: Query<(&mut ShieldDome, &mut Transform, &ChildOf)>,
) {
    let (dt, seconds) = (time.delta_secs(), time.elapsed_secs());
    for (mut dome, mut transform, parent) in &mut domes {
        dome.advance(dt);
        let Ok((health, body)) = ships.get(parent.parent()) else {
            continue;
        };
        let Some(look) = dome_look(health) else {
            dome.build = 0.0;
            transform.scale = Vec3::ZERO;
            continue;
        };
        dome.build = match look.charge {
            Some(progress) => progress,
            None => (dome.build + dt / BUILD_TIME).min(1.0),
        };
        transform.scale = Vec3::new(dome.radius, dome.radius, 1.0);
        let Some(mut material) = materials.get_mut(&dome.material) else {
            continue;
        };
        let linear = dome_color().to_linear();
        material.params.color = Vec4::new(linear.red, linear.green, linear.blue, look.opacity);
        material.params.flash = look.flash;
        material.params.build = dome.build;
        material.params.time = seconds;
        material.params.heading = body.state.heading;
        for (slot, ripple) in dome.ripples.iter().enumerate() {
            material.params.ripples[slot] = Vec4::new(
                ripple.origin.x,
                ripple.origin.y,
                ripple.age,
                ripple.strength,
            );
        }
    }
}

// --------------------------------------------------------------------------
// The warp pass
// --------------------------------------------------------------------------

/// Domes the warp pass can bend at once.
const WARP_DOMES: usize = 12;

/// One dome, in logical pixels, y down.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct WarpDome {
    pub center: Vec2,
    pub radius: f32,
    pub strength: f32,
    /// Origin in pixels (xy), age and strength of each ripple.
    pub ripples: [Vec4; RIPPLES],
}

/// The warp pass's settings, on the camera while it is wanted.
#[derive(Component, Clone, Copy, Debug, ShaderType, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ShieldWarp {
    pub resolution: Vec2,
    pub time: f32,
    pub count: u32,
    pub domes: [WarpDome; WARP_DOMES],
}

impl Default for ShieldWarp {
    fn default() -> Self {
        Self {
            resolution: Vec2::ONE,
            time: 0.0,
            count: 0,
            domes: [WarpDome::default(); WARP_DOMES],
        }
    }
}

impl FullscreenMaterial for ShieldWarp {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("shield_warp.wesl")).with_source("embedded"),
        )
    }

    fn schedule() -> impl ScheduleLabel + Clone {
        Core2d
    }

    fn schedule_configs(system: ScheduleConfigs<BoxedSystem>) -> ScheduleConfigs<BoxedSystem> {
        system
            .in_set(Core2dSystems::PostProcess)
            .before(tonemapping)
    }
}

fn enable_warp(mut commands: Commands, cameras: Query<Entity, With<Camera2d>>) {
    for camera in &cameras {
        commands.entity(camera).insert(ShieldWarp::default());
    }
}

fn disable_warp(mut commands: Commands, cameras: Query<Entity, With<Camera2d>>) {
    for camera in &cameras {
        commands.entity(camera).remove::<ShieldWarp>();
    }
}

/// Where a point in the world falls on screen, in logical pixels (y down).
fn to_screen(camera: &Camera, transform: &GlobalTransform, point: Vec2) -> Option<Vec2> {
    camera.world_to_viewport(transform, point.extend(0.0)).ok()
}

/// Feed the warp pass from the live domes: where each is on screen, how big,
/// and its ripples.
#[allow(clippy::cast_possible_truncation)]
fn update_warp(
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(&Camera, &GlobalTransform, &Projection, &mut ShieldWarp)>,
    ships: Query<(&Health, &ShipBody, &Transform)>,
    domes: Query<(&ShieldDome, &ChildOf)>,
) {
    let (Ok(window), Ok((camera, camera_transform, projection, mut warp))) =
        (window.single(), cameras.single_mut())
    else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let seconds = time.elapsed_secs();
    warp.resolution = Vec2::new(window.width(), window.height());
    warp.time = seconds;

    // The domes nearest the middle of the screen first, if there are more
    // than the pass can take.
    let center = camera_transform.translation().truncate();
    let mut live: Vec<(f32, &ShieldDome, &ShipBody, Vec2, f32)> = domes
        .iter()
        .filter_map(|(dome, parent)| {
            let (health, body, transform) = ships.get(parent.parent()).ok()?;
            let look = dome_look(health)?;
            let position = transform.translation.truncate();
            Some((
                position.distance(center),
                dome,
                body,
                position,
                look.opacity,
            ))
        })
        .collect();
    live.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut count = 0;
    for (_, dome, body, position, opacity) in live.into_iter().take(WARP_DOMES) {
        let Some(on_screen) = to_screen(camera, camera_transform, position) else {
            continue;
        };
        // Only as big as the dome has formed.
        let radius = dome.radius * formed(dome.build) / ortho.scale.max(f32::EPSILON);
        let mut entry = WarpDome {
            center: on_screen,
            radius,
            // A raised shield is a lens; a lowered one bends nothing.
            strength: opacity.clamp(0.0, 1.0) * dome.build,
            ripples: [Vec4::new(0.0, 0.0, 1.0, 0.0); RIPPLES],
        };
        for (slot, ripple) in dome.ripples.iter().enumerate() {
            let world =
                position + Vec2::from_angle(body.state.heading).rotate(ripple.origin * dome.radius);
            if let Some(point) = to_screen(camera, camera_transform, world) {
                entry.ripples[slot] = Vec4::new(point.x, point.y, ripple.age, ripple.strength);
            }
        }
        warp.domes[count] = entry;
        count += 1;
    }
    warp.count = count as u32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::damage::{ShipHealth, Structure};
    use alpha_sim::shield::ShieldState;

    fn dome() -> ShieldDome {
        ShieldDome {
            material: Handle::default(),
            radius: 50.0,
            ripples: [Ripple::GONE; RIPPLES],
            next: 0,
            build: 1.0,
        }
    }

    #[test]
    fn a_ripple_starts_on_the_rim_and_ages_out() {
        let mut dome = dome();
        dome.ripple(Vec2::new(3.0, 4.0), 0.8);
        let ripple = dome.ripples[0];
        assert!((ripple.origin.length() - 1.0).abs() < 1e-5, "on the rim");
        assert_eq!(ripple.age, 0.0);
        dome.advance(RIPPLE_LIFE * 0.5);
        assert!((dome.ripples[0].age - 0.5).abs() < 1e-5);
        dome.advance(RIPPLE_LIFE);
        assert_eq!(dome.ripples[0].age, 1.0, "and is gone");
    }

    #[test]
    fn busy_slots_are_kept_and_the_oldest_is_reused_when_all_are_busy() {
        let mut dome = dome();
        for index in 0..RIPPLES {
            dome.ripple(Vec2::X, 0.5);
            dome.advance(0.1);
            assert!(dome.ripples[index].age < 1.0);
        }
        // All four are in flight; a fifth takes the next slot in turn.
        dome.ripple(Vec2::Y, 1.0);
        assert_eq!(dome.ripples[0].origin, Vec2::Y);
        assert_eq!(dome.ripples[0].age, 0.0);
        assert!(dome.ripples[1].age > 0.0, "the others carry on");
    }

    #[test]
    fn a_free_slot_is_preferred_over_the_rotation() {
        let mut dome = dome();
        dome.ripple(Vec2::X, 0.5);
        dome.advance(RIPPLE_LIFE);
        dome.ripple(Vec2::Y, 0.5);
        assert_eq!(
            dome.ripples[0].origin,
            Vec2::Y,
            "the finished slot is reused"
        );
    }

    #[test]
    fn heavier_hits_make_stronger_ripples_within_bounds() {
        assert!(ripple_strength(100.0) > ripple_strength(10.0));
        assert!((ripple_strength(0.0) - 0.35).abs() < 1e-6);
        assert!((ripple_strength(10_000.0) - 1.3).abs() < 1e-6);
    }

    #[test]
    fn the_dome_mesh_is_a_quad_with_uv_from_zero_to_one() {
        let mesh = dome_mesh();
        assert_eq!(mesh.count_vertices(), 4);
        let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) =
            mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("uvs");
        };
        assert_eq!(uvs[0], [0.0, 0.0]);
        assert_eq!(uvs[2], [1.0, 1.0]);
    }

    fn shielded(status: ShieldStatus) -> Health {
        let mut shield = ShieldState::new(40.0, 5.0, 4.0);
        shield.status = status;
        Health(ShipHealth::with_shield(
            Structure::new(100.0),
            Vec::new(),
            Some(shield),
        ))
    }

    #[test]
    fn a_raised_shield_shows_a_faint_dome_and_a_charging_one_forms_it() {
        let up = dome_look(&shielded(ShieldStatus::Up)).expect("up is visible");
        assert!(
            up.opacity > 0.0 && up.opacity < 0.6,
            "faint glass: {}",
            up.opacity
        );
        assert!((0.0..=1.0).contains(&up.flash));
        assert_eq!(up.charge, None);

        let mut health = shielded(ShieldStatus::ChargingUp);
        let shield = health.shield.as_mut().unwrap();
        shield.chargeup_time = 0.5;
        shield.chargeup_remaining = 0.5;
        assert_eq!(dome_look(&health).unwrap().charge, Some(0.0));
        health.shield.as_mut().unwrap().chargeup_remaining = 0.125;
        assert!((dome_look(&health).unwrap().charge.unwrap() - 0.75).abs() < 1e-5);
    }

    #[test]
    fn every_off_state_shows_no_dome() {
        for status in [
            ShieldStatus::ManuallyDisabled,
            ShieldStatus::Overloaded,
            ShieldStatus::Recharging,
        ] {
            assert!(
                dome_look(&shielded(status)).is_none(),
                "{status:?} shows nothing"
            );
        }
        let bare = Health(ShipHealth::new(Structure::new(100.0), Vec::new()));
        assert!(dome_look(&bare).is_none(), "no shield, no dome");
    }

    #[test]
    fn a_hit_brightens_the_dome_without_changing_its_colour() {
        let mut health = shielded(ShieldStatus::Up);
        health.shield.as_mut().unwrap().since_last_damage = 0.0;
        let fresh = dome_look(&health).unwrap().flash;
        health.shield.as_mut().unwrap().since_last_damage = 5.0;
        let settled = dome_look(&health).unwrap().flash;
        assert!(fresh > settled);
        assert!(settled.abs() < 1e-6);
    }

    #[test]
    fn a_dome_leaps_out_as_it_forms_and_is_whole_at_the_end() {
        assert_eq!(formed(0.0), 0.0);
        assert!((formed(1.0) - 1.0).abs() < 1e-6);
        assert!(formed(0.5) > 0.7, "most of the size comes early");
        assert!(formed(0.2) < formed(0.6));
    }

    #[test]
    fn the_warp_settings_start_empty() {
        let warp = ShieldWarp::default();
        assert_eq!(warp.count, 0);
        assert_eq!(warp.domes.len(), WARP_DOMES);
    }
}
