use std::io::{BufRead, Write};

use crate::error::{Error, Result};
use crate::fmt::{fixed, push_fixed, scaled};
use crate::pattern::parse_feedback;
use crate::solver::Bench;
use crate::tree::{NONE, Tree};
use crate::types::ALL_GREEN;

pub const USAGE: &str = "\
usage: wordle-solver [--list PATH] [--allowed PATH] [--cache PATH]
                     [--root WORD] [--rounds N] [--no-cache] [--no-bench]
                     [--answers-only] [FEEDBACK]

  --list PATH      answer list (default data/answers.txt)
  --allowed PATH   extra guess list (default data/guesses.txt)
  --cache PATH     tree cache file (default wordle-tree.bin)
  --root WORD      fixed first guess, or auto for the entropy pick
  --rounds N       optimizer rounds (default 6)
  --no-cache       ignore any cached tree
  --no-bench       skip the benchmark
  --answers-only   ignore the extra guess list
  FEEDBACK         5 chars of g/y/b for the first guess, prints the next one
";

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "cli flags are independent switches"
)]
pub struct Opt {
    pub list: String,
    pub allowed: String,
    pub cache: String,
    pub root: Option<String>,
    pub rounds: Option<usize>,
    pub benchmark: bool,
    pub no_cache: bool,
    pub help: bool,
    pub answers_only: bool,
    pub feedback: String,
}

impl Default for Opt {
    fn default() -> Self {
        Self {
            list: "data/answers.txt".into(),
            allowed: "data/guesses.txt".into(),
            cache: "wordle-tree.bin".into(),
            root: None,
            rounds: None,
            benchmark: true,
            no_cache: false,
            help: false,
            answers_only: false,
            feedback: String::new(),
        }
    }
}

pub fn parse<I: Iterator<Item = String>>(args: I) -> std::result::Result<Opt, String> {
    let mut o = Opt::default();
    let mut it = args.peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--no-bench" => o.benchmark = false,
            "--no-cache" => o.no_cache = true,
            "--answers-only" => o.answers_only = true,
            "-h" | "--help" => o.help = true,
            "--rounds" => o.rounds = Some(number(&mut it, "--rounds")?),
            "--cache" => o.cache = value(&mut it, "--cache")?,
            "--list" => o.list = value(&mut it, "--list")?,
            "--allowed" => o.allowed = value(&mut it, "--allowed")?,
            "--root" => o.root = Some(value(&mut it, "--root")?),
            s if s.starts_with('-') => return Err(format!("unknown option '{s}'")),
            s => {
                if !o.feedback.is_empty() {
                    return Err("only one feedback string is accepted".into());
                }
                o.feedback.push_str(s);
            }
        }
    }
    if !o.feedback.is_empty() {
        if parse_feedback(&o.feedback).is_none() {
            return Err("feedback must be exactly 5 characters of g, y or b".into());
        }
        o.benchmark = false;
    }
    Ok(o)
}

fn value<I: Iterator<Item = String>>(
    it: &mut I,
    name: &str,
) -> std::result::Result<String, String> {
    it.next()
        .ok_or_else(|| format!("option {name} needs a value"))
}

fn number<I: Iterator<Item = String>>(
    it: &mut I,
    name: &str,
) -> std::result::Result<usize, String> {
    let raw = value(it, name)?;
    raw.parse::<usize>()
        .map_err(|_| format!("option {name} wants a number, got '{raw}'"))
}

pub fn report<W: Write>(b: &Bench, n: usize, secs: f64, w: &mut W) -> Result<()> {
    let mut hist = [0u32; 17];
    for &c in &b.counts {
        if let Ok(i) = usize::try_from(c)
            && i < hist.len()
        {
            hist[i] += 1;
        }
    }

    write!(w, "\ndistribution:")?;
    for (i, &h) in hist.iter().enumerate().skip(1) {
        if h > 0 {
            write!(w, " {i}:{h}")?;
        }
    }
    writeln!(w)?;

    let avg4 = if b.failed == 0 {
        let d = i64::try_from(n).unwrap_or(1).max(1);
        (b.total * 10_000 + d / 2) / d
    } else {
        scaled(b.avg, 1e4)
    };

    let mut solve = String::from("  solve all: ");
    push_fixed::<3>(&mut solve, scaled(secs, 1e6));
    solve.push_str(" ms");

    writeln!(
        w,
        "\nresults\n  average:  {}\n  stddev:   {}\n  worst:    {}\n  sum:      {}{solve}",
        fixed::<4>(avg4),
        fixed::<4>(scaled(b.stddev, 1e4)),
        b.worst,
        b.total
    )?;

    if b.failed > 0 {
        writeln!(w, "  unsolved: {} (walk failed)", b.failed)?;
    }
    Ok(())
}

pub fn answer_feedback<W: Write>(fb: &str, tree: &Tree, guesses: &[u64], w: &mut W) -> Result<()> {
    let Some(pat) = parse_feedback(fb) else {
        return Err(Error::BadFeedback(fb.to_owned()));
    };
    if pat == ALL_GREEN {
        let g = tree.guess_at(0);
        writeln!(w, "{}", crate::encode::decode(guesses[g as usize]))?;
        return Ok(());
    }
    let next = tree.lookup(0, pat);
    if next == NONE {
        return Err(Error::NoMatch);
    }
    writeln!(
        w,
        "{}",
        crate::encode::decode(guesses[tree.guess_at(next) as usize])
    )?;
    Ok(())
}

pub fn interactive<W: Write>(tree: &Tree, guesses: &[u64], w: &mut W) -> Result<()> {
    writeln!(
        w,
        "\n=== interactive ===\nfeedback: 5 chars, g=green y=yellow b=gray (q quits)"
    )?;

    let mut node: u16 = 0;
    let mut line = String::new();
    let mut input = std::io::stdin().lock();

    loop {
        if tree.terminal(node) {
            writeln!(
                w,
                "\n  guess: {}  <- answer",
                crate::encode::decode(guesses[tree.guess_at(node) as usize])
            )?;
            break;
        }

        write!(
            w,
            "  guess: {}\n  feedback: ",
            crate::encode::decode(guesses[tree.guess_at(node) as usize])
        )?;
        w.flush()?;

        line.clear();
        if input.read_line(&mut line)? == 0 {
            break;
        }
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if matches!(t, "q" | "Q" | "quit") {
            break;
        }

        let Some(pat) = parse_feedback(t) else {
            writeln!(w, "  need exactly 5 chars of g/y/b")?;
            continue;
        };
        if pat == ALL_GREEN {
            writeln!(w, "  solved")?;
            break;
        }

        let next = tree.lookup(node, pat);
        if next == NONE {
            writeln!(w, "  no word matches that feedback")?;
            break;
        }
        node = next;
    }
    Ok(())
}
