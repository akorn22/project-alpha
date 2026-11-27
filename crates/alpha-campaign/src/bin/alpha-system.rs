//! Print a generated system: `alpha-system <mods-dir> [seed]`.

use alpha_campaign::{BodyKind, generate};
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
