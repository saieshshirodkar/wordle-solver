use wordle_solver::cli::{Opt, parse};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn defaults_point_at_the_shipped_data() {
    let o = parse(args(&[]).into_iter()).unwrap_or_default();
    assert_eq!(o.list, "data/answers.txt");
    assert_eq!(o.allowed, "data/guesses.txt");
    assert_eq!(o.cache, "wordle-tree.bin");
    assert!(o.benchmark);
    assert!(!o.no_cache);
    assert!(!o.help);
    assert!(!o.answers_only);
    assert!(o.root.is_none());
    assert!(o.rounds.is_none());
    assert_eq!(o.feedback.as_str(), "");
}

#[test]
fn every_flag_is_parsed() {
    let o = parse(
        args(&[
            "--list",
            "a.txt",
            "--allowed",
            "b.txt",
            "--cache",
            "c.bin",
            "--root",
            "trace",
            "--rounds",
            "3",
            "--no-cache",
            "--no-bench",
            "--answers-only",
        ])
        .into_iter(),
    )
    .unwrap_or_default();
    assert_eq!(o.list, "a.txt");
    assert_eq!(o.allowed, "b.txt");
    assert_eq!(o.cache, "c.bin");
    assert_eq!(o.root.as_deref(), Some("trace"));
    assert_eq!(o.rounds, Some(3));
    assert!(o.no_cache);
    assert!(!o.benchmark);
    assert!(o.answers_only);
}

#[test]
fn help_is_recognised() {
    assert!(
        parse(args(&["--help"]).into_iter())
            .unwrap_or_default()
            .help
    );
    assert!(parse(args(&["-h"]).into_iter()).unwrap_or_default().help);
}

#[test]
fn an_unknown_flag_is_rejected() {
    let e = parse(args(&["--frobnicate"]).into_iter())
        .err()
        .unwrap_or_default();
    assert!(e.contains("--frobnicate"), "{e}");
}

#[test]
fn the_old_answers_flag_is_rejected() {
    let e = parse(args(&["--answers", "data/answers.txt"]).into_iter())
        .err()
        .unwrap_or_default();
    assert!(e.contains("--answers"), "{e}");
}

#[test]
fn a_flag_without_a_value_is_rejected() {
    for flag in ["--list", "--allowed", "--cache", "--root", "--rounds"] {
        let e = parse(args(&[flag]).into_iter()).err().unwrap_or_default();
        assert!(e.contains("needs a value"), "{flag}: {e}");
    }
}

#[test]
fn a_non_numeric_round_count_is_rejected() {
    let e = parse(args(&["--rounds", "many"]).into_iter())
        .err()
        .unwrap_or_default();
    assert!(e.contains("many"), "{e}");
}

#[test]
fn a_feedback_string_turns_off_the_benchmark() {
    let o = parse(args(&["bbbyb"]).into_iter()).unwrap_or_default();
    assert_eq!(o.feedback, "bbbyb");
    assert!(!o.benchmark);
}

#[test]
fn a_bad_feedback_string_is_rejected() {
    for fb in ["bgb", "bgbybx", "xxxxx", "bgbgbgb"] {
        let e = parse(args(&[fb]).into_iter()).err().unwrap_or_default();
        assert!(e.contains("5 characters"), "{fb}: {e}");
    }
}

#[test]
fn two_feedback_strings_are_rejected() {
    let e = parse(args(&["bbbyb", "ggggg"]).into_iter())
        .err()
        .unwrap_or_default();
    assert!(e.contains("only one"), "{e}");
}

#[test]
fn feedback_is_case_insensitive() {
    let o = parse(args(&["GGGGG"]).into_iter()).unwrap_or_default();
    assert_eq!(o.feedback, "GGGGG");
}

#[test]
fn the_default_opt_matches_a_fresh_parse() {
    let o = parse(args(&[]).into_iter()).unwrap_or_default();
    assert_eq!(
        format!("{o:?}"),
        format!("{:?}", Opt::default()),
        "the defaults must be what an empty command line produces"
    );
}
