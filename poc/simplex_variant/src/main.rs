use simplex_variant::{config::Config, protocol};

fn main() {
    let cfg = Config::parse(std::env::args().skip(1)).unwrap_or_else(|error| {
        eprintln!("{error}\n{}", Config::USAGE);
        std::process::exit(2);
    });
    println!("{}", protocol::simulate(cfg));
}
