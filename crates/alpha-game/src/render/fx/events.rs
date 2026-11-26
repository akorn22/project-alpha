//! Turning an [`FxEvent`] into particles, beams, fades and shockwaves.

use alpha_sim::damage::DamageType;
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use super::particles::{Fading, spawn_particle, spawn_shockwave};
use super::{FxAssets, FxBudget, FxEvent, FxQuality, FxRng, Particle};
use crate::render::style::{self, glow};
use crate::ship::Team;
use crate::state::AppState;

/// Spawns the pieces of an effect, drawing on a particle budget.
struct Spawner<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    assets: &'a FxAssets,
    rng: &'a mut Rng,
    /// Particles still allowed this frame.
    room: usize,
    spark_share: f32,
}

impl Spawner<'_, '_, '_> {
    /// A bright speck that swells and fades where it stands.
    fn flash(&mut self, position: Vec2, color: Color, size: f32, ttl: f32) {
        if self.room == 0 {
            return;
        }
        self.room -= 1;
        spawn_particle(
            self.commands,
            self.assets,
            position,
            Particle {
                velocity: Vec2::ZERO,
                ttl,
                max_ttl: ttl,
                color: glow(color, 3.5),
                size,
                end_scale: 1.6,
            },
        );
    }

    /// Sparks leaving `position`: spread over `spread` radians either side of
    /// `axis`, or in every direction when `axis` is zero.
    #[allow(clippy::too_many_arguments)]
    fn sparks(
        &mut self,
        position: Vec2,
        axis: Vec2,
        spread: f32,
        color: Color,
        count: usize,
        speed: (f32, f32),
        ttl: (f32, f32),
    ) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let count = ((count as f32 * self.spark_share).ceil() as usize).min(self.room);
        let base = if axis == Vec2::ZERO {
            0.0
        } else {
            axis.to_angle()
        };
        let cone = if axis == Vec2::ZERO {
            std::f32::consts::PI
        } else {
            spread
        };
        self.room -= count;
        for _ in 0..count {
            let life = self.rng.range(ttl.0, ttl.1);
            let direction = Vec2::from_angle(base + self.rng.range(-cone, cone));
            spawn_particle(
                self.commands,
                self.assets,
                position,
                Particle {
                    velocity: direction * self.rng.range(speed.0, speed.1),
                    ttl: life,
                    max_ttl: life,
                    color: glow(color, 2.5),
                    size: self.rng.range(2.5, 6.5),
                    end_scale: 0.4,
                },
            );
        }
    }

    fn ring(&mut self, position: Vec2, color: Color, start: f32, end: f32, ttl: f32) {
        spawn_shockwave(
            self.commands,
            self.assets,
            position,
            glow(color, 2.0),
            start,
            end,
            ttl,
        );
    }

    /// A fading streak from `from` to `to`, `width` wide.
    fn streak(
        &mut self,
        image: &Handle<Image>,
        from: Vec2,
        to: Vec2,
        width: f32,
        color: Color,
        ttl: f32,
    ) {
        let delta = to - from;
        let length = delta.length();
        if length <= 0.1 {
            return;
        }
        self.commands.spawn((
            Name::new("streak"),
            Fading {
                ttl,
                max_ttl: ttl,
                color,
            },
            Sprite {
                image: image.clone(),
                color,
                custom_size: Some(Vec2::new(length, width)),
                ..default()
            },
            Transform::from_xyz(
                f32::midpoint(from.x, to.x),
                f32::midpoint(from.y, to.y),
                style::z::PARTICLE - 0.1,
            )
            .with_rotation(Quat::from_rotation_z(delta.to_angle())),
            DespawnOnExit(AppState::Combat),
        ));
    }
}
/// How many sparks a ram of the given closing speed throws.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn collision_sparks(closing: f32) -> usize {
    ((closing / 25.0) as usize).clamp(4, 18)
}

/// How many sparks a hit of the given damage throws.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn hit_sparks(damage: f32) -> usize {
    ((2.0 + damage / 12.0) as usize).clamp(3, 10)
}

/// The colour a weapon's beam or bolt glows: ion is violet, everything else
/// shows the firing team.
fn beam_color(team: Team, ion: bool) -> Color {
    if ion {
        style::damage_color(DamageType::Ion)
    } else {
        team.bullet_color()
    }
}
#[allow(clippy::too_many_lines)]
pub(super) fn render_fx_events(
    mut commands: Commands,
    mut events: MessageReader<FxEvent>,
    mut rng: ResMut<FxRng>,
    budget: Res<FxBudget>,
    quality: Res<FxQuality>,
    assets: Option<Res<FxAssets>>,
) {
    let Some(assets) = assets else {
        events.clear();
        return;
    };
    let mut fx = Spawner {
        commands: &mut commands,
        assets: &assets,
        rng: &mut rng.0,
        room: budget.room(),
        spark_share: quality.spark_share(),
    };
    for event in events.read() {
        match *event {
            FxEvent::Hit {
                point,
                direction,
                damage,
                damage_type,
                shield,
                stripped,
                ..
            } => {
                let size = (6.0 + damage * 0.12).clamp(6.0, 18.0);
                // Sparks spray back the way the shot came from.
                let back = -direction.normalize_or_zero();
                if shield {
                    fx.flash(point, style::SHIELD, size, 0.1);
                    fx.ring(point, style::SHIELD, 2.0, 10.0 + size, 0.25);
                    fx.sparks(
                        point,
                        back,
                        1.2,
                        style::SHIELD,
                        3,
                        (40.0, 140.0),
                        (0.1, 0.25),
                    );
                    continue;
                }
                let color = style::damage_color(damage_type);
                match damage_type {
                    DamageType::Kinetic => {
                        fx.flash(point, color, size, 0.08);
                        fx.sparks(
                            point,
                            back,
                            0.9,
                            color,
                            hit_sparks(damage),
                            (80.0, 260.0),
                            (0.15, 0.4),
                        );
                    }
                    DamageType::Thermal => {
                        fx.flash(point, color, size * 1.6, 0.14);
                        fx.sparks(point, Vec2::ZERO, 0.0, color, 3, (20.0, 80.0), (0.25, 0.5));
                    }
                    DamageType::Explosive => {
                        fx.flash(point, color, size * 1.3, 0.1);
                        fx.ring(point, color, 3.0, size * 1.8, 0.22);
                        fx.sparks(
                            point,
                            Vec2::ZERO,
                            0.0,
                            color,
                            hit_sparks(damage),
                            (60.0, 220.0),
                            (0.15, 0.4),
                        );
                    }
                    DamageType::Ion => {
                        fx.flash(point, color, size, 0.1);
                        fx.ring(point, color, 2.0, size * 1.3, 0.2);
                        fx.sparks(
                            point,
                            Vec2::ZERO,
                            0.0,
                            color,
                            5,
                            (120.0, 280.0),
                            (0.06, 0.16),
                        );
                    }
                }
                if stripped {
                    fx.sparks(
                        point,
                        Vec2::ZERO,
                        0.0,
                        style::WARNING,
                        8,
                        (40.0, 160.0),
                        (0.2, 0.5),
                    );
                    fx.ring(point, style::WARNING, 3.0, size * 1.6, 0.3);
                }
            }
            FxEvent::Muzzle {
                position,
                direction,
                team,
                heavy,
            } => {
                let color = team.bullet_color();
                let (size, length, width) = if heavy {
                    (16.0, 30.0, 12.0)
                } else {
                    (9.0, 16.0, 6.0)
                };
                fx.flash(position, color, size, 0.06);
                let forward = direction.normalize_or_zero();
                let streak = fx.assets.streak.clone();
                fx.streak(
                    &streak,
                    position,
                    position + forward * length,
                    width,
                    glow(color, 3.0),
                    0.05,
                );
            }
            FxEvent::Beam {
                from,
                to,
                team,
                thick,
                ion,
                hit,
            } => {
                let color = beam_color(team, ion);
                let (glow_width, core_width, ttl) = if thick {
                    (7.0, 1.8, 0.1)
                } else {
                    (4.0, 1.1, 0.12)
                };
                let beam = fx.assets.beam.clone();
                fx.streak(
                    &beam,
                    from,
                    to,
                    glow_width,
                    glow(color, 1.8).with_alpha(0.7),
                    ttl,
                );
                fx.streak(
                    &beam,
                    from,
                    to,
                    core_width,
                    glow(color.mix(&Color::WHITE, 0.6), 3.0),
                    ttl,
                );
                if hit {
                    fx.flash(to, color, if thick { 14.0 } else { 9.0 }, 0.12);
                }
            }
            FxEvent::Blast { point, radius } => {
                let color = style::damage_color(DamageType::Explosive);
                fx.flash(point, color, radius * 0.7, 0.14);
                fx.ring(point, color, radius * 0.1, radius, 0.35);
                fx.sparks(
                    point,
                    Vec2::ZERO,
                    0.0,
                    style::EMBER,
                    14,
                    (60.0, 260.0),
                    (0.2, 0.5),
                );
            }
            FxEvent::Breach { point } => {
                fx.sparks(
                    point,
                    Vec2::ZERO,
                    0.0,
                    style::SHIELD,
                    14,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(point, style::SHIELD, 22.0, 0.16);
                fx.ring(point, style::SHIELD, 4.0, 38.0, 0.35);
            }
            FxEvent::ModuleLost { position } => {
                fx.sparks(
                    position,
                    Vec2::ZERO,
                    0.0,
                    style::EMBER,
                    10,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(position, style::EMBER, 12.0, 0.12);
            }
            FxEvent::Collision { point, closing } => {
                fx.sparks(
                    point,
                    Vec2::ZERO,
                    0.0,
                    Color::srgb(1.0, 0.8, 0.45),
                    collision_sparks(closing),
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(point, Color::srgb(1.0, 0.85, 0.5), 14.0, 0.1);
            }
            FxEvent::Destroyed { position, radius } => {
                fx.sparks(
                    position,
                    Vec2::ZERO,
                    0.0,
                    style::EMBER,
                    36,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.sparks(
                    position,
                    Vec2::ZERO,
                    0.0,
                    Color::srgb(1.0, 0.92, 0.7),
                    14,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(position, Color::srgb(1.0, 0.9, 0.7), radius * 2.2, 0.25);
                fx.ring(position, style::EMBER, radius * 0.3, radius * 3.2, 0.6);
                fx.ring(
                    position,
                    Color::srgb(1.0, 0.95, 0.8),
                    radius * 0.2,
                    radius * 1.6,
                    0.3,
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::particles::Shockwave;
    use super::*;
    use crate::render::fx::FxPlugin;

    #[test]
    fn spark_counts_grow_with_the_hit_and_stay_bounded() {
        assert!(hit_sparks(120.0) > hit_sparks(5.0));
        assert_eq!(hit_sparks(10_000.0), 10);
        assert_eq!(collision_sparks(10.0), 4);
        assert_eq!(collision_sparks(10_000.0), 18);
    }
    fn effects_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .init_state::<AppState>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_plugins(FxPlugin);
        // `build_fx_assets` needs an image store; the app has none, so add it.
        app.init_resource::<Assets<Image>>();
        app.update();
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Combat);
        app.update();
        app
    }

    fn count<T: Component>(app: &mut App) -> usize {
        let mut query = app.world_mut().query::<&T>();
        query.iter(app.world()).count()
    }

    #[test]
    fn events_become_particles_and_shockwaves_that_expire() {
        let mut app = effects_app();
        app.world_mut().write_message(FxEvent::Destroyed {
            position: Vec2::ZERO,
            radius: 20.0,
        });
        app.world_mut().write_message(FxEvent::Hit {
            target: Entity::PLACEHOLDER,
            point: Vec2::new(5.0, 5.0),
            direction: Vec2::X,
            damage: 30.0,
            damage_type: DamageType::Kinetic,
            shield: false,
            stripped: false,
            player: false,
        });
        app.update();
        assert!(count::<Particle>(&mut app) >= 40);
        assert_eq!(count::<Shockwave>(&mut app), 2);
    }

    #[test]
    fn a_beam_draws_two_layers_and_a_flare_where_it_hits() {
        let mut app = effects_app();
        app.world_mut().write_message(FxEvent::Beam {
            from: Vec2::ZERO,
            to: Vec2::new(100.0, 0.0),
            team: Team::Player,
            thick: true,
            ion: false,
            hit: true,
        });
        app.update();
        assert_eq!(count::<Fading>(&mut app), 2);
        assert_eq!(count::<Particle>(&mut app), 1, "the impact flare");

        app.world_mut().write_message(FxEvent::Beam {
            from: Vec2::ZERO,
            to: Vec2::new(100.0, 0.0),
            team: Team::Hostile,
            thick: false,
            ion: false,
            hit: false,
        });
        app.update();
        assert_eq!(count::<Particle>(&mut app), 1, "no flare when it missed");
    }

    #[test]
    fn a_muzzle_flash_and_a_blast_have_their_own_shapes() {
        let mut app = effects_app();
        app.world_mut().write_message(FxEvent::Muzzle {
            position: Vec2::ZERO,
            direction: Vec2::X,
            team: Team::Player,
            heavy: false,
        });
        app.world_mut().write_message(FxEvent::Blast {
            point: Vec2::new(30.0, 0.0),
            radius: 60.0,
        });
        app.update();
        assert_eq!(count::<Fading>(&mut app), 1, "the muzzle streak");
        assert_eq!(count::<Shockwave>(&mut app), 1, "the blast ring");
    }

    #[test]
    fn sparks_stop_at_the_particle_cap() {
        let mut app = effects_app();
        for _ in 0..200 {
            app.world_mut().write_message(FxEvent::Destroyed {
                position: Vec2::ZERO,
                radius: 20.0,
            });
        }
        app.update();
        let cap = FxQuality::High.particle_cap();
        assert!(count::<Particle>(&mut app) <= cap);
        assert!(
            count::<Particle>(&mut app) >= cap - 5,
            "it fills up to the cap"
        );
    }
}
