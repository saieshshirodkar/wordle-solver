use std::io::Write;
use std::time::Instant;

use wordle_solver::builder::Builder;
use wordle_solver::cache::{self, Meta};
use wordle_solver::cli::{self, Opt, USAGE, answer_feedback, interactive, report};
use wordle_solver::config::{Config, DEFAULT_ROOT};
use wordle_solver::encode::{decode, try_encode};
use wordle_solver::error::{Error, Result};
use wordle_solver::fmt::{push_fixed, scaled};
use wordle_solver::solver::{self, Secrets};
use wordle_solver::tree::Tree;
use wordle_solver::types::Word;
use wordle_solver::wordlist::{ensure_disjoint, load_words};

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let opt = match cli::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            eprint!("{USAGE}");
            std::process::exit(2);
        }
    };
    if opt.help {
        print!("{USAGE}");
        return Ok(());
    }

    let answers = load_words(&opt.list)?;
    if answers.len() > u16::MAX as usize {
        return Err(Error::TooManyAnswers(answers.len()));
    }

    let probes = if opt.answers_only {
        Vec::new()
    } else {
        load_words(&opt.allowed)?
    };

    let mut guesses = probes.clone();
    guesses.extend_from_slice(&answers);
    if guesses.len() > u16::MAX as usize {
        return Err(Error::TooManyGuesses(guesses.len()));
    }
    ensure_disjoint(&probes, &answers)?;

    let mut config = Config::from_env();
    let env_root_set = std::env::var_os("WORDLE_ROOT").is_some();
    let resolved_root = resolve_root(
        opt.root.as_deref(),
        config.root.as_deref(),
        env_root_set,
        &guesses,
    )?;
    config.root = resolved_root;
    if let Some(r) = opt.rounds {
        config.rounds = r;
    }

    let out = std::io::stdout();
    let mut w = out.lock();

    let (tree, from_cache) = resolve_tree(&opt, &config, &probes, &answers, &mut w)?;

    writeln!(
        w,
        "answers:   {}\nprobes:    {}\nfirst:     {}",
        answers.len(),
        probes.len(),
        decode(guesses[tree.guess_at(0) as usize])
    )?;

    let save = !opt.no_cache && !from_cache;
    if opt.benchmark || save {
        let counts = solver::secrets(&answers);
        let s = Secrets::new(&answers, &counts);
        let t0 = Instant::now();
        let b = solver::run_bench(&tree, &guesses, &s, 1);
        if opt.benchmark {
            report(&b, answers.len(), t0.elapsed().as_secs_f64(), &mut w)?;
        }
        if save {
            let mut meta = Meta::new(probes.len(), answers.len(), b.worst, b.total);
            meta.input_hash = cache::hash_inputs(&probes, &answers, &config);
            let result = cache::save(&opt.cache, &tree, &meta);
            if opt.benchmark {
                match result {
                    Ok(()) => writeln!(w, "  cached to {}", opt.cache)?,
                    Err(e) => writeln!(w, "  cache write failed: {e}")?,
                }
            }
        }
    }

    if !opt.feedback.is_empty() {
        return answer_feedback(&opt.feedback, &tree, &guesses, &mut w);
    }

    interactive(&tree, &guesses, &mut w)
}

fn resolve_root(
    requested: Option<&str>,
    configured: Option<&str>,
    env_root_set: bool,
    guesses: &[Word],
) -> Result<Option<String>> {
    if let Some(word) = requested {
        if word.trim().eq_ignore_ascii_case("auto") {
            return Ok(None);
        }
        return resolve_canonical(word, guesses);
    }
    if env_root_set {
        return match configured {
            None => Ok(None),
            Some(word) => resolve_canonical(word, guesses),
        };
    }
    let enc = try_encode(DEFAULT_ROOT);
    Ok(enc
        .filter(|e| guesses.contains(e))
        .map(|_| DEFAULT_ROOT.to_owned()))
}

fn resolve_canonical(word: &str, guesses: &[Word]) -> Result<Option<String>> {
    let canon = word.trim().to_ascii_lowercase();
    let enc = try_encode(&canon).ok_or_else(|| Error::BadRoot(word.to_owned()))?;
    if guesses.contains(&enc) {
        Ok(Some(canon))
    } else {
        Err(Error::BadRoot(word.to_owned()))
    }
}

fn resolve_tree<W: Write>(
    opt: &Opt,
    config: &Config,
    probes: &[Word],
    answers: &[Word],
    w: &mut W,
) -> Result<(Tree, bool)> {
    let t0 = Instant::now();

    if !opt.no_cache {
        let hash = cache::hash_inputs(probes, answers, config);
        if let Some((tree, _)) = cache::load(&opt.cache, hash, probes.len(), answers.len())? {
            let mut line = format!("tree:      cached, {} nodes (", tree.node_count());
            push_fixed::<1>(&mut line, scaled(t0.elapsed().as_secs_f64(), 1e4));
            line.push_str(" ms)");
            writeln!(w, "{line}")?;
            return Ok((tree, true));
        }
    }

    let tree = build_optimized(answers, probes, config)?;
    let mut line = format!("tree:      built, {} nodes (", tree.node_count());
    push_fixed::<0>(&mut line, scaled(t0.elapsed().as_secs_f64(), 1e3));
    line.push_str(" ms)");
    writeln!(w, "{line}")?;
    Ok((tree, false))
}

fn build_optimized(answers: &[Word], probes: &[Word], config: &Config) -> Result<Tree> {
    let mut b = Builder::with_config(answers.to_vec(), probes.to_vec(), config.clone())?;
    b.build()?;
    let history = b.optimize(config.rounds)?;
    if std::env::var("WORDLE_VERBOSE").is_ok_and(|v| v != "0") {
        let mut line = String::from("refine:");
        for v in &history {
            line.push(' ');
            push_fixed::<4>(&mut line, scaled(*v, 1e4));
        }
        eprintln!("{line}");
    }
    Ok(b.into_parts().0)
}
