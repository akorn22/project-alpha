//! How many stations are still alive after some days, with the player far away:
//! `cargo run --release -p alpha-campaign --example survey -- [days] [seeds] [single]`.
//! By default each seed is a whole galaxy; `single` makes it one star system.

use alpha_campaign::{Campaign, Location, TimeSpeed, generate};
use alpha_content::load_mods;
use glam::DVec2;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let days: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(600.0);
    let seeds: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let single = args.get(3).is_some();
    let report = load_mods(std::path::Path::new("crates/alpha-game/assets/mods"));
    let (mut alive, mut total) = (0_u32, 0_u32);
    for seed in 0..seeds {
        let mut campaign = if single {
            let system = generate(&report.db, seed).expect("generation");
            Campaign::new(&report.db, system, None).expect("campaign")
        } else {
            Campaign::new_galaxy(&report.db, seed).expect("campaign")
        };
        campaign.speed = TimeSpeed::X100;
        campaign.fleet.position = DVec2::new(1.0e9, 0.0);
        while campaign.day < days {
            campaign.step(DVec2::ZERO);
        }
        let (mut seed_alive, mut seed_total) = (0_u32, 0_u32);
        for state in std::iter::once(&campaign.here).chain(&campaign.away) {
            if matches!(state.location, Location::System(_)) {
                let stations = &state.economy.stations;
                seed_total += u32::try_from(stations.len()).unwrap_or(0);
                seed_alive +=
                    u32::try_from(stations.iter().filter(|s| !s.abandoned).count()).unwrap_or(0);
            }
        }
        println!("seed {seed}: {seed_alive}/{seed_total}");
        alive += seed_alive;
        total += seed_total;
    }
    println!(
        "alive {alive}/{total} = {:.0}%",
        100.0 * f64::from(alive) / f64::from(total.max(1))
    );
}
