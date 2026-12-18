use std::env;

pub const DEFAULT_ROOT: &str = "salet";
pub const DEFAULT_ROUNDS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    Mean,
    Median,
    Min,
}

impl Stat {
    #[must_use]
    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "mean" => Some(Self::Mean),
            "median" => Some(Self::Median),
            "min" => Some(Self::Min),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub root: Option<String>,
    pub rounds: usize,
    pub lambda: f64,
    pub green: bool,
    pub threads: usize,
    pub stat: Stat,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            root: Some(DEFAULT_ROOT.to_owned()),
            rounds: DEFAULT_ROUNDS,
            lambda: 0.0,
            green: false,
            threads: 0,
            stat: Stat::Min,
        }
    }
}

impl Config {
    #[must_use]
    pub fn from_env() -> Self {
        let mut c = Self::default();
        if let Ok(v) = env::var("WORDLE_ROOT") {
            c.root = parse_root(&v);
        }
        if let Ok(v) = env::var("WORDLE_ROUNDS") {
            if let Ok(n) = v.parse::<usize>() {
                c.rounds = n;
            }
        }
        if let Ok(v) = env::var("WORDLE_LAMBDA") {
            if let Ok(f) = v.parse::<f64>() {
                c.lambda = f;
            }
        }
        if let Ok(v) = env::var("WORDLE_GREEN") {
            c.green = v != "0";
        }
        if let Ok(v) = env::var("WORDLE_THREADS") {
            if let Ok(n) = v.parse::<usize>() {
                c.threads = n.max(1);
            }
        }
        if let Ok(v) = env::var("WORDLE_STAT") {
            if let Some(s) = Stat::parse(&v) {
                c.stat = s;
            }
        }
        c
    }

    #[must_use]
    pub fn threads(&self) -> usize {
        if self.threads > 0 {
            self.threads
        } else {
            crate::builder::threads_available()
        }
    }
}

#[must_use]
pub fn parse_root(v: &str) -> Option<String> {
    let v = v.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("auto") {
        None
    } else {
        Some(v.to_ascii_lowercase())
    }
}
