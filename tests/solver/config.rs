use wordle_solver::config::{Config, DEFAULT_ROOT, DEFAULT_ROUNDS, Stat, parse_root};

#[test]
fn the_default_config_pins_the_root_and_six_rounds() {
    let c = Config::default();
    assert_eq!(c.root.as_deref(), Some(DEFAULT_ROOT));
    assert_eq!(c.rounds, DEFAULT_ROUNDS);
    assert_eq!(c.lambda, 0.0);
    assert!(!c.green);
    assert_eq!(c.threads, 0);
}

#[test]
fn an_unset_thread_count_means_auto() {
    let c = Config::default();
    assert!(c.threads() >= 1);
}

#[test]
fn an_explicit_thread_count_is_used_as_is() {
    let c = Config {
        threads: 3,
        ..Config::default()
    };
    assert_eq!(c.threads(), 3);
}

#[test]
fn auto_means_no_fixed_root() {
    assert!(parse_root("auto").is_none());
    assert!(parse_root("AUTO").is_none());
    assert!(parse_root("").is_none());
    assert!(parse_root("  ").is_none());
}

#[test]
fn a_named_root_is_kept() {
    assert_eq!(parse_root("trace").as_deref(), Some("trace"));
    assert_eq!(parse_root(" raise ").as_deref(), Some("raise"));
    assert_eq!(parse_root("SALET").as_deref(), Some("salet"));
}

#[test]
fn the_config_is_read_from_the_environment() {
    let c = Config::from_env();
    assert!(c.rounds > 0);
    assert_eq!(c.root.as_deref(), Some(DEFAULT_ROOT));
}

#[test]
fn the_statistic_defaults_to_the_cheapest_cost() {
    assert_eq!(Config::default().stat, Stat::Min);
}

#[test]
fn the_statistic_is_parsed_by_name() {
    assert_eq!(Stat::parse("mean"), Some(Stat::Mean));
    assert_eq!(Stat::parse("Median"), Some(Stat::Median));
    assert_eq!(Stat::parse(" min "), Some(Stat::Min));
    assert_eq!(Stat::parse("nonsense"), None);
}
