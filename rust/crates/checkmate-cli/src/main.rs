//! Point d'entree du binaire `checkmate`.
//!
//! Sans argument, le binaire affiche son identite. Les commandes de service T3
//! (`config`, `state`, `update`, `run --once`, `notes`, `analytics`,
//! `broadcast`, `selectors`, `support-bundle`, `credentials`) sont decrites par
//! `checkmate help`. La boucle de surveillance reste Python jusqu'en T4.
//!
//! `--bench-hold-ms` retient le processus le temps de mesurer son pic memoire.
//! Ce drapeau interne au harnais disparaitra avec le vrai mode daemon.

use std::time::Duration;

const HOLD_FLAG: &str = "--bench-hold-ms=";

fn bench_hold() -> Option<u64> {
    std::env::args().find_map(|argument| argument.strip_prefix(HOLD_FLAG)?.parse().ok())
}

fn main() {
    let arguments: Vec<String> = std::env::args()
        .filter(|argument| !argument.starts_with(HOLD_FLAG))
        .collect();
    let code = checkmate_cli::args::run(arguments);
    if let Some(milliseconds) = bench_hold() {
        std::thread::sleep(Duration::from_millis(milliseconds));
    }
    std::process::exit(code);
}
