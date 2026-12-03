//! Print a generated system: `alpha-system <mods-dir> [seed]`, or a galaxy:
//! `alpha-system <mods-dir> [seed] galaxy`.

use alpha_campaign::{BodyId, BodyKind, generate, generate_galaxy};
use alpha_content::load_mods;

fn main() {
    let mut args = std::env::args().skip(1);
    let root = args
        .next()
        .unwrap_or_else(|| "crates/alpha-game/assets/mods".into());
    let seed: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let report = load_mods(std::path::Path::new(&root));
    for error in &report.errors {
        eprintln!("content error: {error}");
    }
    if args.next().as_deref() == Some("galaxy") {
        print_galaxy(&report.db, seed);
        return;
    }
    let system = match generate(&report.db, seed) {
        Ok(system) => system,
        Err(error) => {
            eprintln!("generation failed: {error}");
            std::process::exit(1);
        }
    };
    println!(
        "{} ({}), seed {seed}, edge {:.0}, darkening span {:.0}",
        system.name, system.well.class, system.edge_radius, system.darkening_span
    );
    for body in &system.bodies {
        let kind = match body.kind {
            BodyKind::Rocky => "rocky",
            BodyKind::Giant => "giant",
            BodyKind::Belt { .. } => "belt",
            BodyKind::Anomaly => "anomaly",
            BodyKind::StarSystem(_) => "system",
        };
        let indent = if body.parent.is_some() { "    " } else { "  " };
        println!(
            "{indent}{:<18} {kind:<6} a={:>7.0} e={:.2} P={:>8.1}d r={:>4.1} [{}]",
            body.name,
            body.orbit.semi_major,
            body.orbit.eccentricity,
            body.orbit.period_days,
            body.radius,
            body.tags.join(", ")
        );
    }
    for station in &system.stations {
        println!(
            "  station {:<40} {:<28} size {:>6.1}  {}",
            station.name, station.archetype, station.size, station.faction
        );
    }
}

/// The galaxy's systems, their galactic orbits, and how far each is from the
/// first system now and in 100 days.
fn print_galaxy(db: &alpha_content::ContentDb, seed: u64) {
    let galaxy = match generate_galaxy(db, seed) {
        Ok(galaxy) => galaxy,
        Err(error) => {
            eprintln!("generation failed: {error}");
            std::process::exit(1);
        }
    };
    let space = &galaxy.interstellar;
    println!("galaxy seed {seed}: {} systems", galaxy.systems.len());
    for (system, body) in galaxy.systems.iter().zip(&space.bodies) {
        let from_home = |day: f64| {
            space
                .body_position(BodyId(0), day)
                .distance(space.body_position(body.id, day))
        };
        println!(
            "  {:<14} {:<3} stations {:>2}  r={:>6.0} P={:>6.0}d  from home now {:>6.0}, in 100 days {:>6.0}",
            system.name,
            system.well.class,
            system.stations.len(),
            body.orbit.semi_major,
            body.orbit.period_days,
            from_home(0.0),
            from_home(100.0)
        );
    }
}
