//! Run a system's economy with no player and print what happens:
//! `alpha-economy <mods-dir> [seed] [days]`.

use alpha_campaign::{Economy, StationId, generate};
use alpha_content::load_mods;

fn main() {
    let mut args = std::env::args().skip(1);
    let root = args
        .next()
        .unwrap_or_else(|| "crates/alpha-game/assets/mods".into());
    let seed: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let days: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(365);
    let report = load_mods(std::path::Path::new(&root));
    let system = generate(&report.db, seed).expect("generation");
    let mut economy = Economy::new(&report.db, &system).expect("economy");
    for _ in 0..days * 24 {
        economy.tick();
    }
    println!("{} seed {seed}, after {days} days", system.name);
    for (index, station) in system.stations.iter().enumerate() {
        let id = StationId(u16::try_from(index).expect("few stations"));
        let state = economy.station(id);
        println!(
            "{:<38} size {:>6.1} pop {:>3.0}% eff {:>3.0}% owner {}{}",
            station.name,
            state.size,
            state.population * 100.0,
            state.efficiency * 100.0,
            state.owner,
            if state.abandoned { "  ABANDONED" } else { "" }
        );
        let line: Vec<String> = state
            .stock
            .keys()
            .filter(|good| economy.buy_price(id, good).is_ok())
            .filter_map(|good| {
                let ratio = state.ratio(good)?;
                let name = good.as_str().rsplit('.').next().unwrap_or("?");
                Some(format!("{name} {ratio:.2}"))
            })
            .collect();
        println!("    stock/target: {}", line.join(", "));
    }
}
