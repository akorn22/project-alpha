//! How a ship looks in combat: shaded hull regions with dark panel seams and a
//! glowing trim along the outside, turrets, nozzles and status lights for the
//! modules, scorching and cracks as armour wears away, smoke when the hull is
//! failing, and debris when it breaks up.
//!
//! The simulation owns the state; everything here reads it (`Health`,
//! `ShipSystems`) and never writes back. A ship entity is a parent with child
//! entities for every visual part, so the interpolated transform of the ship
//! moves them all. The mesh builders live in [`geometry`].

use alpha_content::defs::{ModuleDef, ModuleKind, MountDef, MountSize, ShipDef, WeaponClass};
use alpha_content::registry::ShipBuild;
use bevy::color::Mix;
use bevy::prelude::*;

use crate::render::fx::{FxAssets, FxRng, Particle, spawn_particle};
use crate::render::glyphs::{self, Glyph, class_color, glyph_color, glyph_of, plating_tier};
use crate::render::style::{self, glow, z};
use crate::ship::{Health, ModuleRuntime, ShipBody, ShipSystems, Team, hull_polygons};
use crate::state::{AppState, playing};
use geometry::{
    SEAM_WIDTH, TRIM_WIDTH, crack_segments, fill_mesh, polygon_centroid, split_edges, unit_barrel,
    unit_disc, unit_nozzle, unit_plume,
};

mod geometry;

pub(crate) use geometry::mesh_from;
pub use geometry::strip_mesh;

pub struct HullVisualsPlugin;

impl Plugin for HullVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(spawn_debris_on_removal).add_systems(
            Update,
            (
                update_region_visuals,
                update_module_visuals,
                update_engine_plumes,
                rotate_barrels,
                damage_smoke,
            )
                .run_if(playing),
        );
        app.add_systems(Update, update_debris.run_if(in_state(AppState::Combat)));
    }
}

// --------------------------------------------------------------------------
// Colours
// --------------------------------------------------------------------------

/// The colours of one hull, derived from its faction colour.
#[derive(Debug, Clone, Copy)]
pub struct HullColors {
    /// Plating at the rim of a region.
    pub edge: Color,
    /// Plating in the middle of a region: the shading is a dome.
    pub center: Color,
    /// The emissive trim along the outside of the hull.
    pub trim: Color,
}

/// Dark plating tinted by the faction, a glowing trim in the faction colour.
#[must_use]
pub fn hull_colors(faction: Color) -> HullColors {
    HullColors {
        edge: Color::srgb(0.06, 0.07, 0.09).mix(&faction, 0.2),
        center: Color::srgb(0.2, 0.22, 0.26).mix(&faction, 0.36),
        trim: glow(faction.mix(&Color::WHITE, 0.2), 1.5),
    }
}

// --------------------------------------------------------------------------
// Geometry
// --------------------------------------------------------------------------

#[derive(Component, Debug)]
struct EnginePlume {
    /// Index of the engine module in `ShipSystems`.
    index: usize,
    length: f32,
    width: f32,
    /// The inner, white-hot layer: shorter and narrower.
    core: bool,
}

/// What a module looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKindLook {
    Weapon,
    Engine,
    Equipment,
}

/// A module's place and size, enough to build its visual.
#[derive(Debug, Clone, Copy)]
pub struct ModuleLook {
    pub index: usize,
    pub offset: Vec2,
    pub angle: f32,
    pub radius: f32,
    pub kind: ModuleKindLook,
    /// Tint of an equipment module's body.
    pub accent: Color,
    /// The shape family of the module.
    pub glyph: Glyph,
    /// The class of a weapon, which tints its turret.
    pub class: Option<WeaponClass>,
}

/// Plating tier (0 none, 1 light, 2 medium, 3 heavy) of each armour region of
/// `hull`, from the plates fitted to `build`.
#[must_use]
pub fn plating_tiers(hull: &ShipDef, build: &ShipBuild) -> Vec<u8> {
    tiers_of(
        hull,
        build
            .fitted
            .iter()
            .map(|fitted| (&fitted.mount, &fitted.module)),
    )
}

/// The same from any list of fitted `(mount, module)` pairs.
#[must_use]
pub fn tiers_of<'a>(
    hull: &ShipDef,
    fitted: impl Iterator<Item = (&'a MountDef, &'a ModuleDef)> + Clone,
) -> Vec<u8> {
    hull.armor_regions
        .iter()
        .map(|region| {
            fitted
                .clone()
                .filter(|(mount, module)| module.armor_region(mount) == Some(region.id.as_str()))
                .map(|(_, module)| plating_tier(module.size))
                .max()
                .unwrap_or(0)
        })
        .collect()
}

/// The shaded hull of a ship as static child entities (region fills, seams
/// and trim), for screens that show a hull without a combat ship.
pub fn spawn_static_hull(
    parent: &mut ChildSpawnerCommands,
    hull: &ShipDef,
    faction: Color,
    plating: &[u8],
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
) {
    let colors = hull_colors(faction);
    let polygons = hull_polygons(hull);
    let splits = split_edges(&polygons);
    let seam_material = materials.add(ColorMaterial::from_color(Color::srgba(
        0.01, 0.012, 0.016, 1.0,
    )));
    let fill_material = materials.add(ColorMaterial::from_color(Color::WHITE));
    // Calmer than in combat, where the trim is meant to bloom.
    let trim_material = materials.add(ColorMaterial::from_color(
        colors.trim.mix(&Color::BLACK, 0.45),
    ));
    for (index, polygon) in polygons.iter().enumerate() {
        let tier = f32::from(plating.get(index).copied().unwrap_or(0));
        parent.spawn((
            Name::new("hull region"),
            Mesh2d(meshes.add(fill_mesh(polygon, colors.center, colors.edge))),
            MeshMaterial2d(fill_material.clone()),
            Pickable::IGNORE,
        ));
        parent.spawn((
            Name::new("hull seams"),
            Mesh2d(meshes.add(strip_mesh(&splits[index].seams, SEAM_WIDTH))),
            MeshMaterial2d(seam_material.clone()),
            Transform::from_xyz(0.0, 0.0, 0.01),
            Pickable::IGNORE,
        ));
        parent.spawn((
            Name::new("hull trim"),
            Mesh2d(meshes.add(strip_mesh(
                &splits[index].outer,
                TRIM_WIDTH * (0.6 + 0.3 * tier),
            ))),
            MeshMaterial2d(trim_material.clone()),
            Transform::from_xyz(0.0, 0.0, 0.03),
            Pickable::IGNORE,
        ));
    }
}

/// The visuals of the modules of a ship. Armour plating is not drawn: the
/// region shows it.
#[must_use]
pub fn module_looks(modules: &[ModuleRuntime], classes: &[Option<WeaponClass>]) -> Vec<ModuleLook> {
    let radius = |size: MountSize| match size {
        MountSize::Small => 2.4,
        MountSize::Medium => 3.4,
        MountSize::Large => 5.0,
    };
    modules
        .iter()
        .enumerate()
        .filter_map(|(index, module)| {
            let class = classes.get(index).copied().flatten();
            let glyph = glyph_of(&module.module, class)?;
            let kind = match &module.module.effect {
                ModuleKind::Weapon { .. } => ModuleKindLook::Weapon,
                ModuleKind::Thruster { .. } => ModuleKindLook::Engine,
                _ => ModuleKindLook::Equipment,
            };
            Some(ModuleLook {
                index,
                offset: module.mount.offset,
                angle: module.mount.angle,
                radius: radius(module.mount.size),
                kind,
                accent: glyph_color(glyph),
                glyph,
                class,
            })
        })
        .collect()
}

/// The state of a module as the lights show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModuleLight {
    Online,
    /// Knocked out by a shield breach for a while; the light blinks.
    Disrupted(bool),
    Offline,
}

#[derive(Component, Debug)]
struct ModuleVisual {
    index: usize,
    last: ModuleLight,
}

/// The barrel of a turret, turned to the weapon's current angle.
#[derive(Component, Debug)]
struct Barrel {
    index: usize,
}

/// The visual of one armour region.
#[derive(Component, Debug)]
struct RegionVisual {
    index: usize,
    last: (u8, bool),
    fill: Handle<ColorMaterial>,
    trim: Handle<ColorMaterial>,
    cracks: Handle<ColorMaterial>,
    colors: HullColors,
}

/// Everything about a hull's look that the debris needs when it breaks up.
#[derive(Component, Debug)]
pub struct HullStyle {
    regions: Vec<RegionStyle>,
}

#[derive(Debug)]
struct RegionStyle {
    polygon: Vec<Vec2>,
    mesh: Handle<Mesh>,
    material: Handle<ColorMaterial>,
}

/// Materials every module visual picks from by state.
struct ModuleMaterials {
    metal: Handle<ColorMaterial>,
    metal_off: Handle<ColorMaterial>,
    light_on: Handle<ColorMaterial>,
    light_blink: Handle<ColorMaterial>,
    light_off: Handle<ColorMaterial>,
}

// --------------------------------------------------------------------------
// Spawning
// --------------------------------------------------------------------------

/// Add the visual children and the [`HullStyle`] to a freshly spawned ship.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
pub fn spawn_hull_visuals(
    ship: &mut EntityCommands,
    hull: &ShipDef,
    looks: &[ModuleLook],
    plating: &[u8],
    faction: Color,
    team: Team,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
) {
    let colors = hull_colors(faction);
    let polygons = hull_polygons(hull);
    let splits = split_edges(&polygons);
    let seam_material = materials.add(ColorMaterial::from_color(Color::srgba(
        0.01, 0.012, 0.016, 1.0,
    )));
    let regions: Vec<(Handle<Mesh>, Handle<ColorMaterial>)> = polygons
        .iter()
        .map(|polygon| {
            (
                meshes.add(fill_mesh(polygon, colors.center, colors.edge)),
                materials.add(ColorMaterial::from_color(Color::WHITE)),
            )
        })
        .collect();

    let module_materials = ModuleMaterials {
        metal: materials.add(ColorMaterial::from_color(Color::srgb(0.3, 0.32, 0.36))),
        metal_off: materials.add(ColorMaterial::from_color(Color::srgb(0.07, 0.06, 0.06))),
        light_on: materials.add(ColorMaterial::from_color(glow(team.bullet_color(), 1.8))),
        light_blink: materials.add(ColorMaterial::from_color(glow(style::WARNING, 2.2))),
        light_off: materials.add(ColorMaterial::from_color(Color::srgba(0.0, 0.0, 0.0, 0.0))),
    };
    let disc = meshes.add(unit_disc());
    let quad = meshes.add(Rectangle::new(1.0, 1.0));
    let barrel = meshes.add(unit_barrel());
    let nozzle = meshes.add(unit_nozzle());
    let plume = meshes.add(unit_plume());
    let plume_materials = PlumeMaterials {
        glow: materials.add(ColorMaterial::from_color(
            glow(team.bullet_color(), 2.2).with_alpha(0.85),
        )),
        core: materials.add(ColorMaterial::from_color(
            glow(team.bullet_color().mix(&Color::WHITE, 0.7), 3.0).with_alpha(0.95),
        )),
    };

    let style_regions: Vec<RegionStyle> = polygons
        .iter()
        .zip(&regions)
        .map(|(polygon, (mesh, material))| RegionStyle {
            polygon: polygon.clone(),
            mesh: mesh.clone(),
            material: material.clone(),
        })
        .collect();

    ship.insert((
        Visibility::default(),
        HullStyle {
            regions: style_regions,
        },
    ));
    ship.with_children(|parent| {
        for (index, polygon) in polygons.iter().enumerate() {
            let split = &splits[index];
            let (fill_mesh_handle, fill_material) = &regions[index];
            let trim_material = materials.add(ColorMaterial::from_color(colors.trim));
            let crack_material = materials.add(ColorMaterial::from_color(
                glow(style::EMBER, 2.0).with_alpha(0.0),
            ));
            parent.spawn((
                Name::new("hull region"),
                Mesh2d(fill_mesh_handle.clone()),
                MeshMaterial2d(fill_material.clone()),
                Transform::from_xyz(0.0, 0.0, 0.0),
                RegionVisual {
                    index,
                    last: (u8::MAX, false),
                    fill: fill_material.clone(),
                    trim: trim_material.clone(),
                    cracks: crack_material.clone(),
                    colors,
                },
            ));
            parent.spawn((
                Name::new("hull seams"),
                Mesh2d(meshes.add(strip_mesh(&split.seams, SEAM_WIDTH))),
                MeshMaterial2d(seam_material.clone()),
                Transform::from_xyz(0.0, 0.0, 0.01),
            ));
            parent.spawn((
                Name::new("hull cracks"),
                Mesh2d(meshes.add(strip_mesh(
                    &crack_segments(polygon, index as u64 + 1, 5),
                    0.9,
                ))),
                MeshMaterial2d(crack_material),
                Transform::from_xyz(0.0, 0.0, 0.02),
            ));
            parent.spawn((
                Name::new("hull trim"),
                Mesh2d(meshes.add(strip_mesh(
                    &split.outer,
                    TRIM_WIDTH * (0.6 + 0.3 * f32::from(plating.get(index).copied().unwrap_or(0))),
                ))),
                MeshMaterial2d(trim_material),
                Transform::from_xyz(0.0, 0.0, 0.03),
            ));
        }

        for look in looks {
            let place = Vec3::new(look.offset.x, look.offset.y, 0.1);
            match look.kind {
                ModuleKindLook::Weapon => {
                    // Emitters are slim and long, guns thick, missile pods short
                    // and wide.
                    let (length, width) = match look.glyph {
                        Glyph::Emitter => (look.radius * 2.6, look.radius * 0.5),
                        Glyph::Pod => (look.radius * 1.5, look.radius * 1.3),
                        _ => (look.radius * 2.0, look.radius * 0.8),
                    };
                    let turret_material = materials.add(ColorMaterial::from_color(
                        class_color(look.class).mix(&Color::BLACK, 0.55),
                    ));
                    parent.spawn((
                        Name::new("barrel"),
                        Mesh2d(barrel.clone()),
                        MeshMaterial2d(module_materials.metal.clone()),
                        Transform::from_translation(place)
                            .with_rotation(Quat::from_rotation_z(look.angle))
                            .with_scale(Vec3::new(length, width, 1.0)),
                        ModuleVisual {
                            index: look.index,
                            last: ModuleLight::Online,
                        },
                        Barrel { index: look.index },
                    ));
                    parent.spawn((
                        Name::new("turret"),
                        Mesh2d(disc.clone()),
                        MeshMaterial2d(turret_material),
                        Transform::from_translation(place + Vec3::Z * 0.01).with_scale(Vec3::new(
                            look.radius,
                            look.radius,
                            1.0,
                        )),
                        ModuleVisual {
                            index: look.index,
                            last: ModuleLight::Online,
                        },
                    ));
                }
                ModuleKindLook::Engine => {
                    parent.spawn((
                        Name::new("nozzle"),
                        Mesh2d(nozzle.clone()),
                        MeshMaterial2d(module_materials.metal.clone()),
                        Transform::from_translation(place)
                            .with_rotation(Quat::from_rotation_z(look.angle))
                            .with_scale(Vec3::new(look.radius * 1.8, look.radius * 1.6, 1.0)),
                        ModuleVisual {
                            index: look.index,
                            last: ModuleLight::Online,
                        },
                    ));
                    // The plume starts at the flared exit of the nozzle and
                    // points away from the thrust.
                    let exhaust = look.angle + std::f32::consts::PI;
                    let exit = look.offset + Vec2::from_angle(exhaust) * look.radius * 1.8;
                    for (core, material) in [
                        (false, plume_materials.glow.clone()),
                        (true, plume_materials.core.clone()),
                    ] {
                        parent.spawn((
                            Name::new("engine plume"),
                            Mesh2d(plume.clone()),
                            MeshMaterial2d(material),
                            Transform::from_xyz(exit.x, exit.y, if core { 0.09 } else { 0.08 })
                                .with_rotation(Quat::from_rotation_z(exhaust))
                                .with_scale(Vec3::ZERO),
                            EnginePlume {
                                index: look.index,
                                length: look.radius * 3.8,
                                width: look.radius * 1.7,
                                core,
                            },
                        ));
                    }
                }
                ModuleKindLook::Equipment => {
                    // The module's glyph, lying flat on the hull.
                    let scale = look.radius * 2.0;
                    let mut depth = 0.0_f32;
                    for part in glyphs::parts(look.glyph) {
                        depth += 0.001;
                        parent.spawn((
                            Name::new("equipment"),
                            Mesh2d(quad.clone()),
                            MeshMaterial2d(materials.add(ColorMaterial::from_color(
                                look.accent.mix(&Color::BLACK, 0.65 - 0.5 * part.shade),
                            ))),
                            Transform::from_translation(place + Vec3::Z * depth)
                                .with_rotation(Quat::from_rotation_z(look.angle + part.rotation))
                                .with_scale(Vec3::new(
                                    part.size.x * scale,
                                    part.size.y * scale,
                                    1.0,
                                )),
                        ));
                    }
                }
            }
            // The status light sits on top of every working module.
            if look.kind != ModuleKindLook::Equipment {
                parent.spawn((
                    Name::new("status light"),
                    Mesh2d(disc.clone()),
                    MeshMaterial2d(module_materials.light_on.clone()),
                    Transform::from_translation(place + Vec3::Z * 0.05).with_scale(Vec3::new(
                        look.radius * 0.38,
                        look.radius * 0.38,
                        1.0,
                    )),
                    StatusLight {
                        index: look.index,
                        on: module_materials.light_on.clone(),
                        blink: module_materials.light_blink.clone(),
                        off: module_materials.light_off.clone(),
                        last: ModuleLight::Online,
                    },
                ));
            }
        }
    });
    ship.insert(ModuleMetals {
        online: module_materials.metal,
        offline: module_materials.metal_off,
    });
}

struct PlumeMaterials {
    glow: Handle<ColorMaterial>,
    core: Handle<ColorMaterial>,
}

#[derive(Component, Debug)]
struct StatusLight {
    index: usize,
    on: Handle<ColorMaterial>,
    blink: Handle<ColorMaterial>,
    off: Handle<ColorMaterial>,
    last: ModuleLight,
}

/// The metal materials a ship's module bodies switch between.
#[derive(Component, Debug)]
struct ModuleMetals {
    online: Handle<ColorMaterial>,
    offline: Handle<ColorMaterial>,
}

// --------------------------------------------------------------------------
// Updates
// --------------------------------------------------------------------------

/// Scorch and cracks follow the armour, and a stripped region glows.
#[allow(clippy::cast_precision_loss)]
fn update_region_visuals(
    time: Res<Time<Real>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    ships: Query<&Health>,
    mut regions: Query<(&mut RegionVisual, &ChildOf)>,
) {
    let seconds = time.elapsed_secs();
    for (mut region, parent) in &mut regions {
        let Ok(health) = ships.get(parent.parent()) else {
            continue;
        };
        let Some(armor) = health.armor.get(region.index) else {
            continue;
        };
        let fraction = armor.fraction().clamp(0.0, 1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bucket = (fraction * 16.0).round() as u8;
        let key = (bucket, armor.stripped);
        let flicker = if armor.stripped {
            0.75 + 0.25 * (seconds * 9.0 + region.index as f32 * 1.7).sin()
        } else {
            1.0
        };
        if key == region.last && !armor.stripped {
            continue;
        }
        region.last = key;
        let damage = 1.0 - fraction;
        let (fill, trim, crack_alpha) = if armor.stripped {
            (
                Color::srgb(0.22, 0.2, 0.2),
                glow(style::EMBER, 1.1 * flicker),
                flicker,
            )
        } else {
            let scorch = Color::srgb(0.32, 0.28, 0.26);
            (
                Color::WHITE.mix(&scorch, damage * 0.8),
                region
                    .colors
                    .trim
                    .mix(&glow(style::EMBER, 1.2), damage * 0.7),
                ((damage - 0.35) / 0.65).clamp(0.0, 1.0) * 0.8,
            )
        };
        if let Some(mut material) = materials.get_mut(&region.fill) {
            material.color = fill;
        }
        if let Some(mut material) = materials.get_mut(&region.trim) {
            material.color = trim;
        }
        if let Some(mut material) = materials.get_mut(&region.cracks) {
            material.color = glow(style::EMBER, 2.2).with_alpha(crack_alpha);
        }
    }
}

fn module_light(module: &ModuleRuntime, blink_phase: bool) -> ModuleLight {
    if !module.operational {
        ModuleLight::Offline
    } else if module.disrupted > 0.0 {
        ModuleLight::Disrupted(blink_phase)
    } else {
        ModuleLight::Online
    }
}

/// Status lights and module bodies follow `ShipSystems`: dark when shot out,
/// blinking while a shield breach has the module offline.
fn update_module_visuals(
    time: Res<Time<Real>>,
    ships: Query<(&ShipSystems, &ModuleMetals)>,
    mut bodies: Query<(
        &mut ModuleVisual,
        &mut MeshMaterial2d<ColorMaterial>,
        &ChildOf,
    )>,
    mut lights: Query<
        (
            &mut StatusLight,
            &mut MeshMaterial2d<ColorMaterial>,
            &ChildOf,
        ),
        Without<ModuleVisual>,
    >,
) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let blink_phase = ((time.elapsed_secs() * 6.0) as u32).is_multiple_of(2);
    for (mut body, mut material, parent) in &mut bodies {
        let Ok((systems, metals)) = ships.get(parent.parent()) else {
            continue;
        };
        let Some(module) = systems.modules.get(body.index) else {
            continue;
        };
        let state = if module.operational {
            ModuleLight::Online
        } else {
            ModuleLight::Offline
        };
        if state != body.last {
            body.last = state;
            material.0 = if state == ModuleLight::Online {
                metals.online.clone()
            } else {
                metals.offline.clone()
            };
        }
    }
    for (mut light, mut material, parent) in &mut lights {
        let Ok((systems, _)) = ships.get(parent.parent()) else {
            continue;
        };
        let Some(module) = systems.modules.get(light.index) else {
            continue;
        };
        let state = module_light(module, blink_phase);
        if state != light.last {
            light.last = state;
            material.0 = match state {
                ModuleLight::Online => light.on.clone(),
                ModuleLight::Disrupted(true) => light.blink.clone(),
                ModuleLight::Disrupted(false) | ModuleLight::Offline => light.off.clone(),
            };
        }
    }
}

/// The plumes follow the thrust the engines are producing.
fn update_engine_plumes(
    time: Res<Time<Real>>,
    ships: Query<(&ShipBody, &ShipSystems)>,
    mut plumes: Query<(&EnginePlume, &mut Transform, &ChildOf)>,
) {
    let seconds = time.elapsed_secs();
    for (plume, mut transform, parent) in &mut plumes {
        let Ok((body, systems)) = ships.get(parent.parent()) else {
            continue;
        };
        let amount = systems
            .modules
            .get(plume.index)
            .filter(|module| module.operational)
            .and_then(|module| module.thruster)
            .and_then(|index| body.params.thrusters.get(index))
            .filter(|thruster| thruster.enabled)
            .map_or(0.0, |thruster| {
                let mut amount = thruster.level(body.control, body.params.bonus.turn_thrust);
                if body.control.boost && thruster.boosts() {
                    amount *= body.params.boost_multiplier;
                }
                amount.clamp(0.0, 1.5)
            });
        if amount <= 0.02 {
            transform.scale = Vec3::ZERO;
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let phase = plume.index as f32 * 2.1;
        let flicker = 1.0
            + 0.12 * (seconds * 43.0 + phase).sin()
            + 0.06 * (seconds * 71.0 + phase * 1.7).sin();
        let (length, width) = if plume.core { (0.6, 0.45) } else { (1.0, 1.0) };
        transform.scale = Vec3::new(
            plume.length * (0.3 + 0.9 * amount) * length * flicker,
            plume.width * (0.65 + 0.35 * amount.min(1.0)) * width,
            1.0,
        );
    }
}

fn rotate_barrels(
    ships: Query<&ShipSystems>,
    mut barrels: Query<(&Barrel, &mut Transform, &ChildOf)>,
) {
    for (barrel, mut transform, parent) in &mut barrels {
        let Ok(systems) = ships.get(parent.parent()) else {
            continue;
        };
        let Some(weapon) = systems
            .modules
            .get(barrel.index)
            .and_then(|module| module.weapon.as_ref())
        else {
            continue;
        };
        transform.rotation = Quat::from_rotation_z(weapon.current_angle);
    }
}

/// Smoke and sparks from a hull that is more than half gone.
fn damage_smoke(
    mut commands: Commands,
    time: Res<Time>,
    mut rng: ResMut<FxRng>,
    assets: Option<Res<FxAssets>>,
    ships: Query<(&Transform, &Health, &ShipBody)>,
) {
    let Some(assets) = assets else {
        return;
    };
    let dt = time.delta_secs();
    for (transform, health, body) in &ships {
        let integrity = health.structure.fraction();
        if integrity >= 0.5 || health.is_destroyed() {
            continue;
        }
        let distress = (0.5 - integrity) * 2.0;
        let radius = body.radius();
        let position = transform.translation.truncate();
        if rng.0.chance((distress * 14.0 * dt).clamp(0.0, 1.0)) {
            let offset = Vec2::from_angle(rng.0.range(0.0, std::f32::consts::TAU))
                * radius
                * rng.0.range(0.0, 0.6);
            let ttl = rng.0.range(0.8, 1.5);
            spawn_particle(
                &mut commands,
                &assets,
                position + offset,
                Particle {
                    velocity: body.state.vel * 0.15
                        + Vec2::from_angle(rng.0.range(0.0, std::f32::consts::TAU))
                            * rng.0.range(4.0, 14.0),
                    ttl,
                    max_ttl: ttl,
                    color: Color::srgba(0.35, 0.34, 0.34, 0.45),
                    size: rng.0.range(radius * 0.18, radius * 0.3),
                    end_scale: 2.2,
                },
            );
        }
        if rng.0.chance((distress * 6.0 * dt).clamp(0.0, 1.0)) {
            let offset = Vec2::from_angle(rng.0.range(0.0, std::f32::consts::TAU))
                * radius
                * rng.0.range(0.1, 0.7);
            let ttl = rng.0.range(0.2, 0.45);
            spawn_particle(
                &mut commands,
                &assets,
                position + offset,
                Particle {
                    velocity: Vec2::from_angle(rng.0.range(0.0, std::f32::consts::TAU))
                        * rng.0.range(30.0, 110.0),
                    ttl,
                    max_ttl: ttl,
                    color: glow(style::EMBER, 2.5),
                    size: rng.0.range(2.0, 4.5),
                    end_scale: 0.3,
                },
            );
        }
    }
}

/// A piece of a hull flying apart.
#[derive(Component, Debug)]
struct DebrisChunk {
    velocity: Vec2,
    spin: f32,
    ttl: f32,
    max_ttl: f32,
}

/// When a ship is removed in combat, its regions fly apart as debris.
fn spawn_debris_on_removal(
    removed: On<Remove<HullStyle>>,
    state: Res<State<AppState>>,
    ships: Query<(&Transform, &ShipBody, &HullStyle)>,
    mut rng: ResMut<FxRng>,
    mut commands: Commands,
) {
    // Leaving combat despawns every ship; that is no explosion.
    if *state.get() != AppState::Combat {
        return;
    }
    let Ok((transform, body, style)) = ships.get(removed.entity) else {
        return;
    };
    let rotation = Quat::from_rotation_z(body.state.heading);
    for region in &style.regions {
        let middle = polygon_centroid(&region.polygon);
        let outward = rotation
            .mul_vec3(middle.extend(0.0))
            .truncate()
            .normalize_or_zero();
        let outward = if outward == Vec2::ZERO {
            Vec2::from_angle(rng.0.range(0.0, std::f32::consts::TAU))
        } else {
            outward
        };
        let ttl = rng.0.range(1.0, 1.8);
        commands.spawn((
            Name::new("debris"),
            Mesh2d(region.mesh.clone()),
            MeshMaterial2d(region.material.clone()),
            Transform::from_translation(transform.translation.truncate().extend(z::PARTICLE))
                .with_rotation(rotation),
            DebrisChunk {
                velocity: body.state.vel * 0.5 + outward * rng.0.range(30.0, 90.0),
                spin: rng.0.range(-2.5, 2.5),
                ttl,
                max_ttl: ttl,
            },
            DespawnOnExit(AppState::Combat),
        ));
    }
}

fn update_debris(
    mut commands: Commands,
    time: Res<Time>,
    mut chunks: Query<(Entity, &mut DebrisChunk, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (entity, mut chunk, mut transform) in &mut chunks {
        chunk.ttl -= dt;
        if chunk.ttl <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        transform.translation += (chunk.velocity * dt).extend(0.0);
        transform.rotate_z(chunk.spin * dt);
        let life = (chunk.ttl / chunk.max_ttl).clamp(0.0, 1.0);
        transform.scale = Vec3::splat(0.35 + 0.65 * life);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![
            Vec2::new(x0, y0),
            Vec2::new(x1, y0),
            Vec2::new(x1, y1),
            Vec2::new(x0, y1),
        ]
    }

    #[test]
    fn hull_colours_are_dark_plating_with_a_glowing_trim() {
        let colors = hull_colors(Color::srgb(0.3, 0.7, 1.0));
        let luminance = |color: Color| {
            let linear = color.to_linear();
            linear.red + linear.green + linear.blue
        };
        assert!(luminance(colors.center) > luminance(colors.edge));
        assert!(luminance(colors.center) < 1.5, "the plating stays dark");
        let trim = colors.trim.to_linear();
        assert!(
            trim.red.max(trim.green).max(trim.blue) > 1.0,
            "the trim blooms"
        );
    }
    fn debris_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .init_state::<AppState>()
            .init_resource::<FxRng>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .add_observer(spawn_debris_on_removal)
            .add_systems(Update, update_debris);
        app.update();
        app
    }

    fn two_region_ship(app: &mut App) -> Entity {
        let polygons = vec![rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 0.0, 20.0, 10.0)];
        let regions = polygons
            .into_iter()
            .map(|polygon| {
                let mesh = app
                    .world_mut()
                    .resource_mut::<Assets<Mesh>>()
                    .add(fill_mesh(&polygon, Color::WHITE, Color::BLACK));
                let material = app
                    .world_mut()
                    .resource_mut::<Assets<ColorMaterial>>()
                    .add(ColorMaterial::default());
                RegionStyle {
                    polygon,
                    mesh,
                    material,
                }
            })
            .collect();
        app.world_mut()
            .spawn((
                Transform::from_xyz(5.0, 5.0, 1.0),
                ShipBody {
                    state: alpha_sim::flight::ShipState::default(),
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                HullStyle { regions },
            ))
            .id()
    }

    #[test]
    fn a_ship_destroyed_in_combat_breaks_into_one_chunk_per_region() {
        let mut app = debris_app();
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Combat);
        app.update();
        let ship = two_region_ship(&mut app);
        app.world_mut().entity_mut(ship).despawn();
        app.update();
        let mut chunks = app.world_mut().query::<&DebrisChunk>();
        assert_eq!(chunks.iter(app.world()).count(), 2);
    }

    #[test]
    fn leaving_combat_does_not_make_debris() {
        let mut app = debris_app();
        let ship = two_region_ship(&mut app);
        app.world_mut().entity_mut(ship).despawn();
        app.update();
        let mut chunks = app.world_mut().query::<&DebrisChunk>();
        assert_eq!(chunks.iter(app.world()).count(), 0);
    }
}
