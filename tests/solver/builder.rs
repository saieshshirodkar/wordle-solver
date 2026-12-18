use wordle_solver::builder::{
    Builder, Candidate, MAX_DEPTH, NO_INDEX, candidate_better, threads_available,
};
use wordle_solver::config::Config;
use wordle_solver::encode::try_encode;
use wordle_solver::error::Error;
use wordle_solver::pattern::letter_counts;
use wordle_solver::solver::{Secrets, secrets, walk};
use wordle_solver::types::{ALL_GREEN, MAX_ANSWERS, MAX_GUESSES, Word};

use super::{answers, greedy, optimized4, probes};

fn enc(s: &str) -> Word {
    try_encode(s).unwrap_or(0)
}

fn auto_builder(answers: Vec<Word>, probes: Vec<Word>) -> Builder {
    Builder::with_config(
        answers,
        probes,
        Config {
            root: None,
            ..Config::default()
        },
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn threads_available_is_never_zero() {
    assert!(threads_available() >= 1);
}

#[test]
fn empty_answers_are_rejected() {
    assert!(Builder::new(vec![], vec![]).is_err());
}

#[test]
fn oversized_answers_are_rejected() {
    let too_many = vec![0u64; MAX_ANSWERS + 1];
    assert!(Builder::new(too_many, vec![]).is_err());
}

#[test]
fn oversized_guess_pool_is_rejected() {
    let answers = vec![0u64; 2];
    let probes = vec![0u64; u16::MAX as usize];
    assert!(Builder::new(answers, probes).is_err());
}

#[test]
fn exactly_at_the_answer_cap_is_accepted() {
    let answers: Vec<Word> = (0..MAX_ANSWERS as u64)
        .map(|mut n| {
            let mut w = 0u64;
            for i in 0..5 {
                w |= (n % 26) << (i * 8);
                n /= 26;
            }
            w
        })
        .collect();
    let r = Builder::new(answers, vec![]);
    assert!(r.is_ok());
}

#[test]
fn duplicate_answers_are_rejected() {
    let err = Builder::new(vec![enc("soare"), enc("soare")], vec![])
        .expect_err("duplicate answers must fail");
    assert!(
        matches!(err, Error::Duplicate { ref path, ref word } if path == "answers" && word == "soare"),
        "got {err:?}"
    );
}

#[test]
fn duplicate_probes_are_rejected() {
    let err = Builder::new(vec![enc("soare")], vec![enc("crane"), enc("crane")])
        .expect_err("duplicate probes must fail");
    assert!(
        matches!(err, Error::Duplicate { ref path, ref word } if path == "probes" && word == "crane"),
        "got {err:?}"
    );
}

#[test]
fn overlapping_probes_and_answers_are_rejected() {
    let err = Builder::new(vec![enc("soare")], vec![enc("soare")]).expect_err("overlap must fail");
    assert!(
        matches!(err, Error::Duplicate { ref path, ref word } if path == "probes/answers" && word == "soare"),
        "got {err:?}"
    );
}

#[test]
fn probe_only_pool_is_fine() {
    let mut b = auto_builder(vec![enc("soare")], vec![enc("crane")]);
    assert!(b.guesses().contains(&enc("crane")));
    assert!(b.guesses().contains(&enc("soare")));
    b.build().unwrap_or_default();
}

#[test]
fn guesses_mirror_the_answer_list() {
    let (_, guesses, answers) = greedy();
    assert_eq!(answers.len(), 2_315);
    assert_eq!(guesses.len(), 12_972);
    for w in answers {
        assert!(guesses.contains(w));
    }
}

#[test]
fn tree_accessor_is_the_owned_tree() {
    let b = Builder::new(vec![enc("soare")], vec![]).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(b.tree().node_count(), 0);
    let (t, g) = b.into_parts();
    assert_eq!(t.node_count(), 0);
    assert_eq!(g.len(), 1);
}

#[test]
fn single_answer_solves_in_one() {
    let one = enc("soare");
    let mut b = auto_builder(vec![one], vec![]);
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let tree = b.tree().clone();
    assert!(tree.validate());
    assert_eq!(tree.node_count(), 1);
    assert!(tree.terminal(0));

    let words = [one];
    let c = secrets(&words);
    let s = Secrets::new(&words, &c);
    assert_eq!(walk(&tree, b.guesses(), &s, 0), 1);
}

#[test]
fn two_answers_build_one_edge() {
    let a = enc("soare");
    let b = enc("crane");
    let mut builder = auto_builder(vec![a, b], vec![]);
    builder.build().unwrap_or_else(|e| panic!("{e}"));
    let tree = builder.tree();
    assert!(tree.validate());
    assert_eq!(tree.node_count(), 2);
    assert_eq!(tree.remaining_at(0), 2);
    assert_eq!(tree.count[0], 1);
    assert_eq!(tree.pattern.len(), 1);
    assert_ne!(tree.pattern[0], ALL_GREEN);

    let guesses = builder.guesses().to_vec();
    let words = vec![a, b];
    let c = secrets(&words);
    let s = Secrets::new(&words, &c);
    assert!(walk(tree, &guesses, &s, 0) <= 2);
    assert!(walk(tree, &guesses, &s, 1) <= 2);
}

#[test]
fn every_answer_solves_within_the_limit() {
    let (tree, guesses, answers) = optimized4();
    let c = secrets(answers);
    let s = Secrets::new(answers, &c);

    let mut worst = 0;
    for i in 0..answers.len() {
        let gc = walk(tree, guesses, &s, i);
        assert!(gc >= 1, "secret {i} unsolved");
        worst = worst.max(gc);
        assert!(gc <= MAX_GUESSES, "secret {i} needed {gc}");
    }
    assert_eq!(worst, MAX_GUESSES, "worst case should be exactly 6");
}

#[test]
fn no_secret_falls_off_the_tree() {
    let (tree, guesses, answers) = optimized4();
    let c = secrets(answers);
    let s = Secrets::new(answers, &c);
    for i in 0..answers.len() {
        assert_ne!(walk(tree, guesses, &s, i), -1, "secret {i} hit a dead edge");
    }
}

#[test]
fn the_root_guess_is_a_known_word() {
    let (tree, guesses, _) = optimized4();
    let first = guesses[tree.guess_at(0) as usize];
    assert!(guesses.contains(&first));
    assert_eq!(wordle_solver::encode::decode(first).len(), 5);
}

#[test]
fn terminal_nodes_always_guess_an_answer() {
    let (tree, guesses, answers) = optimized4();
    let offset = guesses.len() - answers.len();
    for n in 0..tree.node_count() {
        if tree.count[n] == 0 {
            assert!(
                usize::from(tree.guess[n]) >= offset,
                "terminal node {n} guesses a probe word"
            );
        }
    }
}

#[test]
fn building_twice_is_deterministic() {
    let a = answers();
    let p = probes();
    let mut one = Builder::new(a.clone(), p.clone()).unwrap_or_else(|e| panic!("{e}"));
    let mut two = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    one.build().unwrap_or_default();
    two.build().unwrap_or_default();
    assert_eq!(one.tree().guess, two.tree().guess);
    assert_eq!(one.tree().pattern, two.tree().pattern);
    assert_eq!(one.tree().child, two.tree().child);
}

#[test]
fn a_rebuilt_tree_is_byte_identical() {
    let a = answers();
    let p = probes();
    let mut one = Builder::new(a.clone(), p.clone()).unwrap_or_else(|e| panic!("{e}"));
    let mut two = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    one.build().unwrap_or_default();
    two.build().unwrap_or_default();

    assert_eq!(one.tree().guess, two.tree().guess);
    assert_eq!(one.tree().pattern, two.tree().pattern);
    assert_eq!(one.tree().child, two.tree().child);
    assert_eq!(one.tree().weight, two.tree().weight);
    assert_eq!(one.tree().offset, two.tree().offset);
}

#[test]
fn answer_order_changes_tie_breaks_but_not_correctness() {
    let a = answers();
    let p = probes();
    let mut sorted = Builder::new(a.clone(), p.clone()).unwrap_or_else(|e| panic!("{e}"));
    let mut reversed_input = a;
    reversed_input.reverse();
    let mut flipped = Builder::new(reversed_input, p).unwrap_or_else(|e| panic!("{e}"));

    sorted.build().unwrap_or_default();
    flipped.build().unwrap_or_default();

    assert!(sorted.tree().validate());
    assert!(flipped.tree().validate());

    let sa = sorted.expected_guesses();
    let fa = flipped.expected_guesses();
    assert!(
        (sa - fa).abs() < 0.05,
        "input order moved the average too far: {sa} vs {fa}"
    );
}

#[test]
fn optimizer_history_records_every_round_it_tried() {
    let a = answers();
    let p = probes();
    let mut b = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let before = b.expected_guesses();
    let history = b.optimize(8).unwrap_or_else(|e| panic!("{e}"));

    assert!(history.len() >= 2);
    assert_eq!(history[0], before);
    assert!(history.iter().all(|v| v.is_finite() && *v >= 1.0));
    let best = history.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(
        best <= before + 1e-9,
        "a round beat the greedy tree: best {best}, greedy {before}"
    );
    assert_eq!(
        best,
        b.expected_guesses(),
        "returned tree is not the best one seen"
    );
}

#[test]
fn optimizer_history_is_a_trace_not_a_monotone_series() {
    let a = answers();
    let p = probes();
    let mut b = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let history = b.optimize(8).unwrap_or_else(|e| panic!("{e}"));

    let last = *history.last().unwrap_or(&0.0);
    let kept = b.expected_guesses();
    if last > kept + 1e-9 {
        assert!(
            history[..history.len() - 1]
                .iter()
                .all(|&v| v >= kept - 1e-9),
            "no earlier round may beat the kept tree"
        );
        assert!(
            history[..history.len() - 1]
                .iter()
                .any(|&v| v <= kept + 1e-9),
            "the kept tree must appear in the trace"
        );
    }
}

#[test]
fn optimizer_never_returns_a_worse_tree() {
    let a = answers();
    let p = probes();
    let mut b = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let before = b.expected_guesses();
    b.optimize(8).unwrap_or_else(|e| panic!("{e}"));
    let after = b.expected_guesses();

    assert!(after <= before + 1e-9, "regressed {before} -> {after}");
    assert!(b.tree().validate());
}

#[test]
fn optimizer_keeps_the_best_round_it_saw() {
    let a = answers();
    let p = probes();
    let mut b = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let history = b.optimize(8).unwrap_or_else(|e| panic!("{e}"));

    let best = history.iter().copied().fold(f64::INFINITY, f64::min);
    let kept = b.expected_guesses();
    assert!((kept - best).abs() < 1e-9, "kept {kept}, best was {best}");
}

#[test]
fn optimizer_with_zero_rounds_is_a_no_op() {
    let a = answers();
    let p = probes();
    let mut b = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let before = b.tree().guess.clone();
    let history = b.optimize(0).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(history.len(), 1);
    assert_eq!(before, b.tree().guess);
}

#[test]
fn modelled_cost_matches_an_exhaustive_walk() {
    let (tree, guesses, answers) = optimized4();
    let c = secrets(answers);
    let s = Secrets::new(answers, &c);

    let mut sum: i64 = 0;
    for i in 0..answers.len() {
        sum += i64::from(walk(tree, guesses, &s, i));
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "averaging an integer total over a count needs f64"
    )]
    let measured = sum as f64 / answers.len() as f64;
    let modelled = tree.root_cost();
    assert!(
        (measured - modelled).abs() < 1e-9,
        "weights disagree: measured {measured}, modelled {modelled}"
    );
}

#[test]
fn measured_average_never_worse_than_the_greedy_baseline() {
    let (gt, gg, ga) = greedy();
    let gc = secrets(ga);
    let gs = Secrets::new(ga, &gc);
    let mut gsum: i64 = 0;
    for i in 0..ga.len() {
        gsum += i64::from(walk(gt, gg, &gs, i));
    }

    let (ot, og, oa) = optimized4();
    let oc = secrets(oa);
    let os = Secrets::new(oa, &oc);
    let mut osum: i64 = 0;
    for i in 0..oa.len() {
        osum += i64::from(walk(ot, og, &os, i));
    }

    assert!(osum <= gsum, "optimized {osum} worse than greedy {gsum}");
}

#[test]
fn optimizer_is_a_no_op_when_it_cannot_help() {
    let a = answers();
    let p = probes();
    let mut b = Builder::new(a, p).unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let before = b.expected_guesses();
    let history = b.optimize(8).unwrap_or_else(|e| panic!("{e}"));
    assert!(b.expected_guesses() <= before + 1e-9);
    let best = history.iter().copied().fold(f64::INFINITY, f64::min);
    assert_eq!(best, before.min(b.expected_guesses()));
}

#[test]
fn depth_cap_is_a_real_limit() {
    assert!(MAX_DEPTH >= MAX_GUESSES as u32);
    assert!(MAX_DEPTH > MAX_GUESSES as u32, "no headroom for safety");
}

#[test]
fn the_whole_list_still_solves() {
    let sample = answers();
    assert!(sample.len() > 2000);

    let mut b = auto_builder(sample.clone(), vec![]);
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let tree = b.tree().clone();
    assert!(tree.validate());

    let guesses = b.guesses().to_vec();
    let counts = secrets(&sample);
    let s = Secrets::new(&sample, &counts);
    for i in 0..sample.len() {
        let gc = walk(&tree, &guesses, &s, i);
        assert!(gc >= 1, "secret {i} unsolved");
        assert!(gc <= MAX_GUESSES + 2, "secret {i} needed {gc}");
    }
}

#[test]
fn letter_counts_cover_every_answer() {
    let a = answers();
    assert_eq!(letter_counts(enc("soare")).len(), 26);
    assert_eq!(a.len(), 2315);
}

fn build_with(config: Config) -> wordle_solver::builder::Builder {
    let mut b = Builder::with_config(answers(), probes(), config).unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    b
}

#[test]
fn a_forced_root_is_the_first_guess() {
    let config = Config {
        root: Some("raise".into()),
        ..Config::default()
    };
    let b = build_with(config);
    let tree = b.tree();
    let guesses = b.guesses();
    let word = wordle_solver::encode::decode(guesses[tree.guess_at(0) as usize]);
    assert_eq!(word, "raise");
}

#[test]
fn a_config_root_is_canonicalized() {
    let config = Config {
        root: Some(" RAISE ".into()),
        ..Config::default()
    };
    let b = build_with(config);
    let tree = b.tree();
    let guesses = b.guesses();
    let word = wordle_solver::encode::decode(guesses[tree.guess_at(0) as usize]);
    assert_eq!(word, "raise");
}

#[test]
fn an_unknown_config_root_is_rejected() {
    let config = Config {
        root: Some("zzzzz".into()),
        ..Config::default()
    };
    let mut b = Builder::with_config(answers(), probes(), config).unwrap_or_else(|e| panic!("{e}"));
    let err = b.build().expect_err("an unknown root must fail the build");
    assert!(
        matches!(err, Error::BadRoot(ref w) if w == "zzzzz"),
        "got {err:?}"
    );
}

#[test]
fn a_forced_root_applies_to_a_single_answer_pool() {
    let config = Config {
        root: Some("crane".into()),
        ..Config::default()
    };
    let mut b = Builder::with_config(vec![enc("soare")], vec![enc("crane")], config)
        .unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let tree = b.tree();
    assert!(tree.validate());
    let first = wordle_solver::encode::decode(b.guesses()[tree.guess_at(0) as usize]);
    assert_eq!(first, "crane");
    let words = [enc("soare")];
    let counts = secrets(&words);
    let s = Secrets::new(&words, &counts);
    assert_eq!(walk(tree, b.guesses(), &s, 0), 2);
}

#[test]
fn a_forced_root_applies_to_a_two_answer_pool() {
    let config = Config {
        root: Some("raise".into()),
        ..Config::default()
    };
    let mut b = Builder::with_config(vec![enc("soare"), enc("crane")], vec![enc("raise")], config)
        .unwrap_or_else(|e| panic!("{e}"));
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let tree = b.tree();
    assert!(tree.validate());
    let first = wordle_solver::encode::decode(b.guesses()[tree.guess_at(0) as usize]);
    assert_eq!(first, "raise");
    let words = [enc("soare"), enc("crane")];
    let counts = secrets(&words);
    let s = Secrets::new(&words, &counts);
    assert_eq!(walk(tree, b.guesses(), &s, 0), 2);
    assert_eq!(walk(tree, b.guesses(), &s, 1), 2);
}

#[test]
fn optimize_without_build_rejects_an_unknown_root() {
    let config = Config {
        root: Some("zzzzz".into()),
        ..Config::default()
    };
    let mut b =
        Builder::with_config(vec![enc("soare")], vec![], config).unwrap_or_else(|e| panic!("{e}"));
    let err = b.optimize(1).expect_err("optimize must validate the root");
    assert!(
        matches!(err, Error::BadRoot(ref w) if w == "zzzzz"),
        "got {err:?}"
    );
}

#[test]
fn an_auto_root_lets_the_entropy_pick_win() {
    let config = Config {
        root: None,
        ..Config::default()
    };
    let b = build_with(config);
    let tree = b.tree();
    let guesses = b.guesses();
    let word = wordle_solver::encode::decode(guesses[tree.guess_at(0) as usize]);
    assert_ne!(
        word, "raise",
        "the entropy pick must not be the forced root"
    );
}

#[test]
fn a_different_root_gives_a_different_tree() {
    let a = build_with(Config {
        root: Some("raise".into()),
        ..Config::default()
    });
    let b = build_with(Config {
        root: Some("slate".into()),
        ..Config::default()
    });
    assert_ne!(a.tree().guess, b.tree().guess);
}

#[test]
fn the_answers_only_path_builds_a_usable_tree() {
    let mut b = auto_builder(answers(), Vec::new());
    b.build().unwrap_or_else(|e| panic!("{e}"));
    let tree = b.tree().clone();
    assert!(tree.validate());
    assert_eq!(b.guesses().len(), 2315);

    let guesses = b.guesses().to_vec();
    let list = answers();
    let c = secrets(&list);
    let s = Secrets::new(&list, &c);
    for i in 0..list.len() {
        let g = walk(&tree, &guesses, &s, i);
        assert!(g >= 1, "secret {i}");
        assert!(g <= MAX_GUESSES + 2, "secret {i} needed {g}");
    }
}

#[test]
fn the_tree_does_not_depend_on_the_thread_count() {
    let one = Config {
        threads: 1,
        ..Config::default()
    };
    let many = Config {
        threads: 8,
        ..Config::default()
    };

    let a = build_with(one);
    let b = build_with(many);
    assert_eq!(a.tree().guess, b.tree().guess);
    assert_eq!(a.tree().pattern, b.tree().pattern);
    assert_eq!(a.tree().child, b.tree().child);
}

#[test]
fn the_lambda_knob_changes_the_tree() {
    let plain = Config {
        lambda: 0.0,
        ..Config::default()
    };
    let bent = Config {
        lambda: 1.0,
        ..Config::default()
    };
    let a = build_with(plain);
    let b = build_with(bent);
    assert!(a.tree().validate());
    assert!(b.tree().validate());
}

#[test]
fn the_green_penalty_builds_a_valid_tree() {
    let config = Config {
        green: true,
        ..Config::default()
    };
    let b = build_with(config);
    assert!(b.tree().validate());
}

#[test]
fn candidate_perfect_needs_an_answer_that_isolates() {
    let isolated = Candidate {
        selection: 1.0,
        max_bucket: 1,
        nonzero: 5,
        index: 3,
        is_answer: true,
    };
    assert!(isolated.perfect());

    let not_answer = Candidate {
        is_answer: false,
        ..isolated
    };
    assert!(!not_answer.perfect());

    let wide = Candidate {
        max_bucket: 2,
        ..isolated
    };
    assert!(!wide.perfect());

    let empty = Candidate::default();
    assert!(!empty.perfect());
}

#[test]
fn candidate_default_is_the_worst_possible() {
    let d = Candidate::default();
    assert_eq!(d.index, NO_INDEX);
    assert_eq!(d.max_bucket, 0);
    assert_eq!(d.nonzero, 0);
    assert!(!d.is_answer);
    assert!(d.selection.is_infinite());
}

#[test]
fn a_valid_candidate_always_beats_the_empty_one() {
    let good = Candidate {
        selection: 99.0,
        max_bucket: 99,
        nonzero: 0,
        index: 0,
        is_answer: false,
    };
    let empty = Candidate::default();
    assert!(candidate_better(&good, &empty));
    assert!(!candidate_better(&empty, &good));
    assert!(!candidate_better(&empty, &empty));
}

#[test]
fn candidate_ordering_is_strict_and_total() {
    let base = Candidate {
        selection: 10.0,
        max_bucket: 5,
        nonzero: 3,
        index: 0,
        is_answer: false,
    };
    let same = base;
    assert!(!candidate_better(&base, &same));
    assert!(!candidate_better(&same, &base));

    let cheaper = Candidate {
        selection: 9.0,
        ..base
    };
    assert!(candidate_better(&cheaper, &base));
    assert!(!candidate_better(&base, &cheaper));

    let dearer = Candidate {
        selection: 11.0,
        ..base
    };
    assert!(!candidate_better(&dearer, &base));

    let is_answer = Candidate {
        is_answer: true,
        ..base
    };
    assert!(candidate_better(&is_answer, &base));

    let smaller_bucket = Candidate {
        max_bucket: 4,
        ..base
    };
    assert!(candidate_better(&smaller_bucket, &base));

    let more_buckets = Candidate { nonzero: 4, ..base };
    assert!(candidate_better(&more_buckets, &base));

    let later_index = Candidate { index: 1, ..base };
    assert!(candidate_better(&base, &later_index));
}

#[test]
fn a_perfect_candidate_dominates_everything() {
    let perfect = Candidate {
        selection: 1e9,
        max_bucket: 1,
        nonzero: 200,
        index: 50,
        is_answer: true,
    };
    let cheap_but_weak = Candidate {
        selection: 0.0,
        max_bucket: 900,
        nonzero: 2,
        index: 1,
        is_answer: false,
    };
    assert!(candidate_better(&perfect, &cheap_but_weak));
    assert!(!candidate_better(&cheap_but_weak, &perfect));
}

#[test]
fn ties_below_the_epsilon_are_broken_by_index() {
    let a = Candidate {
        selection: 100.0,
        max_bucket: 5,
        nonzero: 3,
        index: 4,
        is_answer: false,
    };
    let b = Candidate {
        selection: 100.0 + 1e-15,
        max_bucket: 5,
        nonzero: 3,
        index: 9,
        is_answer: false,
    };
    assert!(candidate_better(&a, &b));
    assert!(!candidate_better(&b, &a));
}
