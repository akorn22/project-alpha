//! Run a campaign's economy with the player idle and print what happens:
//! `alpha-economy <mods-dir> [seed] [days] [nofleets]`.

use alpha_campaign::{Campaign, StationId, TimeSpeed, generate};
use alpha_content::load_mods;
use glam::DVec2;

fn main() {
    let mut args = std::env::args().skip(1);
    let root = args
        .next()
        .unwrap_or_else(|| "crates/alpha-game/assets/mods".into());
    let seed: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let days: f64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(365.0);
    let fleets = args.next().as_deref() != Some("nofleets");
    let report = load_mods(std::path::Path::new(&root));
    let system = generate(&report.db, seed).expect("generation");
    let mut campaign = Campaign::new(&report.db, system, None).expect("campaign");
    if !fleets {
        campaign.here.fleets.clear();
    }
    campaign.speed = TimeSpeed::X100;
    // Nobody can catch a player this far away, so no fight stops the clock.
    campaign.fleet.position = DVec2::new(1.0e7, 0.0);
    while campaign.day < days {
        campaign.step(DVec2::ZERO);
    }

    let system = &campaign.here.system;
    println!(
        "{} seed {seed}, day {:.0}, {} fleet(s)",
        system.name,
        campaign.day,
        campaign.here.fleets.len()
    );
    let alive = campaign
        .here
        .economy
        .stations
        .iter()
        .filter(|s| !s.abandoned)
        .count();
    println!(
        "stations alive {alive} of {}",
        campaign.here.economy.stations.len()
    );
    for (index, station) in system.stations.iter().enumerate() {
        let id = StationId(u16::try_from(index).expect("few stations"));
        let state = campaign.here.economy.station(id);
        let line: Vec<String> = state
            .stock
            .keys()
            .filter_map(|good| {
                let ratio = state.ratio(good)?;
                let name = good.as_str().rsplit('.').next().unwrap_or("?");
                Some(format!("{name} {ratio:.1}"))
            })
            .collect();
        println!(
            "{:<36} size {:>5.1} pop {:>3.0}% eff {:>3.0}%{}  {}",
            station.name,
            state.size,
            state.population * 100.0,
            state.efficiency * 100.0,
            if state.abandoned { " ABANDONED" } else { "" },
            line.join(" ")
        );
    }
    for fleet in &campaign.here.fleets {
        println!(
            "fleet {:>2} {:<16} {:?} at ({:.0}, {:.0}): {} trips, {:.0} volume delivered, {:?}",
            fleet.id.0,
            fleet.name,
            fleet.role,
            fleet.position.x,
            fleet.position.y,
            fleet.trips,
            fleet.delivered,
            fleet.plan
        );
    }
}
