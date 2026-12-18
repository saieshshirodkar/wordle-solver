use std::sync::Arc;

use crate::config::Config;
use crate::error::{Error, Result};
use crate::pattern::{Counts, letter_counts, pattern};
use crate::scoring::ScoreTable;
use crate::tree::Tree;
use crate::types::{ALL_GREEN, MAX_ANSWERS, NUM_PATTERNS, Word};
use crate::wordlist::{ensure_disjoint, ensure_unique};

mod candidate;
mod partition;
mod pool;
mod scan;
mod value;

pub use candidate::{Candidate, NO_INDEX, candidate_better, threads_available};

const MAX_HIST: usize = NUM_PATTERNS;

pub const MAX_DEPTH: u32 = 64;

const MATRIX_CAP: usize = 64 << 20;

#[derive(Debug)]
pub struct ScanData {
    pub guesses: Vec<Word>,
    pub answers: Vec<Word>,
    pub counts: Vec<Counts>,
    pub num_probes: usize,
    pub row_len: usize,
}

#[derive(Debug)]
pub struct Builder {
    matrix: Arc<Vec<u8>>,
    data: Arc<ScanData>,
    scores: Arc<ScoreTable>,
    levels: Vec<Vec<u16>>,
    offsets: Vec<usize>,
    lengths: Vec<usize>,
    forced_root: Option<u16>,
    config: Config,
    tree: Tree,
}

impl Builder {
    pub fn new(answers: Vec<Word>, probes: Vec<Word>) -> Result<Self> {
        Self::with_config(answers, probes, Config::default())
    }

    pub fn with_config(answers: Vec<Word>, probes: Vec<Word>, config: Config) -> Result<Self> {
        let num_answers = answers.len();
        let num_probes = probes.len();

        if num_answers == 0 {
            return Err(Error::Empty {
                path: "answers".to_owned(),
            });
        }
        if num_answers > MAX_ANSWERS {
            return Err(Error::TooManyAnswers(num_answers));
        }
        if num_probes + num_answers > u16::MAX as usize {
            return Err(Error::TooManyGuesses(num_probes + num_answers));
        }
        ensure_unique(&probes, "probes")?;
        ensure_unique(&answers, "answers")?;
        ensure_disjoint(&probes, &answers)?;

        let mut guesses = probes;
        guesses.extend_from_slice(&answers);
        let total = guesses.len();

        let counts: Vec<Counts> = answers.iter().copied().map(letter_counts).collect();
        let depth_cap = MAX_DEPTH as usize + 2;

        Ok(Self {
            matrix: Arc::new(Vec::new()),
            data: Arc::new(ScanData {
                guesses,
                answers,
                counts,
                num_probes,
                row_len: total,
            }),
            scores: Arc::new(ScoreTable::entropy(num_answers)),
            levels: (0..depth_cap)
                .map(|_| Vec::with_capacity(num_answers))
                .collect(),
            offsets: vec![0; depth_cap],
            lengths: vec![0; depth_cap],
            forced_root: None,
            config,
            tree: Tree::default(),
        })
    }

    #[must_use]
    pub fn guesses(&self) -> &[Word] {
        &self.data.guesses
    }

    #[must_use]
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    #[must_use]
    pub fn into_parts(self) -> (Tree, Vec<Word>) {
        (self.tree, self.data.guesses.clone())
    }

    pub fn build(&mut self) -> Result<()> {
        self.scores = Arc::new(ScoreTable::green_aware(
            self.data.answers.len(),
            self.config.lambda,
            self.config.green,
        ));
        self.forced_root = self.resolve_forced_root()?;
        self.rebuild()
    }

    fn resolve_forced_root(&self) -> Result<Option<u16>> {
        match self.config.root.as_deref() {
            None => Ok(None),
            Some(word) => {
                let bad = || Error::BadRoot(word.to_owned());
                let canon = word.trim().to_ascii_lowercase();
                let enc = crate::encode::try_encode(&canon).ok_or_else(bad)?;
                let idx = self
                    .data
                    .guesses
                    .iter()
                    .position(|&g| g == enc)
                    .ok_or_else(bad)?;
                Ok(Some(u16::try_from(idx).map_err(|_| bad())?))
            }
        }
    }

    fn rebuild(&mut self) -> Result<()> {
        self.ensure_matrix();
        self.tree = Tree::default();
        self.tree.guess.reserve(4096);
        self.tree.offset.reserve(4096);
        self.tree.count.reserve(4096);
        self.tree.weight.reserve(4096);
        self.tree.pattern.reserve(1 << 14);
        self.tree.child.reserve(1 << 14);

        self.tree.push_node(0, 0, 0, 0)?;

        let n = self.data.answers.len();
        self.levels[0].clear();
        self.levels[0].extend((0..n).map(|i| i as u16));
        self.offsets[0] = 0;
        self.lengths[0] = n;

        self.build_node(0, 0)
    }

    fn ensure_matrix(&mut self) {
        let row_len = self.data.row_len;
        let need = row_len * self.data.answers.len();
        if self.matrix.len() == need || need > MATRIX_CAP {
            return;
        }
        let mut matrix = vec![0u8; need];
        let answers = &self.data.answers;
        let counts = &self.data.counts;
        let guesses = &self.data.guesses;
        let threads = threads_available().min(answers.len());
        if threads <= 1 {
            for (ai, &a) in answers.iter().enumerate() {
                let row = &mut matrix[ai * row_len..(ai + 1) * row_len];
                for (gi, &g) in guesses.iter().enumerate() {
                    row[gi] = pattern(g, a, &counts[ai]);
                }
            }
        } else {
            let rows_per = answers.len().div_ceil(threads);
            std::thread::scope(|scope| {
                for (t, block) in matrix.chunks_mut(rows_per * row_len).enumerate() {
                    let lo = t * rows_per;
                    scope.spawn(move || {
                        for (k, row) in block.chunks_mut(row_len).enumerate() {
                            let ai = lo + k;
                            let target = answers[ai];
                            let cnt = counts[ai];
                            for (gi, &g) in guesses.iter().enumerate() {
                                row[gi] = pattern(g, target, &cnt);
                            }
                        }
                    });
                }
            });
        }
        self.matrix = Arc::new(matrix);
    }

    #[must_use]
    #[inline]
    fn pattern_at(&self, gi: usize, ai: usize) -> u8 {
        let row = &self.matrix;
        if row.is_empty() {
            pattern(
                self.data.guesses[gi],
                self.data.answers[ai],
                &self.data.counts[ai],
            )
        } else {
            row[ai * self.data.row_len + gi]
        }
    }

    pub fn optimize(&mut self, rounds: usize) -> Result<Vec<f64>> {
        self.forced_root = self.resolve_forced_root()?;
        let mut history = vec![self.expected_guesses()];
        let mut best_tree = self.tree.clone();
        let mut best_avg = history[0];
        for _ in 0..rounds {
            self.scores = Arc::new(Self::fit_value_function(
                &best_tree,
                self.data.answers.len(),
                self.config.lambda,
                self.config.green,
                self.config.stat,
            ));
            self.rebuild()?;
            let avg = self.expected_guesses();
            history.push(avg);
            if avg + 1e-9 < best_avg {
                best_avg = avg;
                best_tree = self.tree.clone();
            } else {
                break;
            }
        }

        self.tree = best_tree;
        Ok(history)
    }

    fn build_node(&mut self, node: u16, depth: u32) -> Result<()> {
        if depth >= MAX_DEPTH {
            return Err(Error::DepthExceeded { node, depth });
        }

        let level = depth as usize;
        let start = self.offsets[level];
        let len = self.lengths[level];

        if len == 1 {
            let ans = self.levels[level][start];
            let answer_guess = self.data.num_probes as u16 + ans;
            if node == 0 {
                if let Some(root) = self.forced_root {
                    if root != answer_guess {
                        return self.split_forced_single(node, root, answer_guess, ans);
                    }
                }
            }
            self.tree.guess[node as usize] = answer_guess;
            self.tree.offset[node as usize] = self.tree.pattern.len() as u32;
            self.tree.count[node as usize] = 0;
            self.tree.weight[node as usize] = 1;
            return Ok(());
        }

        if len == 2 && !(node == 0 && self.forced_root.is_some()) {
            return self.split_last_two(node, level, start);
        }

        let guess = if let (true, Some(root)) = (node == 0, self.forced_root) {
            root
        } else {
            let rem = self.levels[level][start..start + len].to_vec();
            let total = self.data.guesses.len();
            let threads = self.threads_for(total * len);
            let pick = scan::pick(node, &self.matrix, &self.data, &self.scores, &rem, threads);
            pick?
        };

        let (live, nlive) = self.partition(level, start, len, guess);

        let base = self.tree.pattern.len();
        self.tree.pattern.resize(base + nlive, 0);
        self.tree.child.resize(base + nlive, 0);
        for (k, &(p, _, _)) in live.iter().take(nlive).enumerate() {
            self.tree.pattern[base + k] = p;
        }

        let next = level + 1;
        for (k, &(_, c, off)) in live.iter().take(nlive).enumerate() {
            let child = self.tree.push_node(base as u32, 0, 0, c)?;
            self.offsets[next] = off as usize;
            self.lengths[next] = c as usize;
            self.build_node(child, depth + 1)?;
            self.tree.child[base + k] = child;
        }

        self.tree.guess[node as usize] = guess;
        self.tree.offset[node as usize] = base as u32;
        self.tree.count[node as usize] = nlive as u8;
        self.tree.weight[node as usize] = u32::try_from(len).unwrap_or(u32::MAX);

        Ok(())
    }

    fn split_forced_single(
        &mut self,
        node: u16,
        guess: u16,
        answer_guess: u16,
        ans: u16,
    ) -> Result<()> {
        let base = self.tree.pattern.len() as u32;
        self.tree.pattern.push(0);
        self.tree.child.push(0);

        let child = self.tree.push_node(base, 0, answer_guess, 1)?;
        self.tree.offset[child as usize] = base;

        let gw = self.data.guesses[usize::from(guess)];
        let ai = usize::from(ans);
        self.tree.pattern[base as usize] =
            pattern(gw, self.data.answers[ai], &self.data.counts[ai]);
        self.tree.child[base as usize] = child;

        self.tree.guess[node as usize] = guess;
        self.tree.offset[node as usize] = base;
        self.tree.count[node as usize] = 1;
        self.tree.weight[node as usize] = 1;
        Ok(())
    }

    fn split_last_two(&mut self, node: u16, level: usize, start: usize) -> Result<()> {
        let first = self.levels[level][start];
        let second = self.levels[level][start + 1];
        let guess = self.data.num_probes as u16 + first;

        let base = self.tree.pattern.len();
        self.tree.pattern.resize(base + 1, 0);
        self.tree.child.resize(base + 1, 0);

        let child = self.tree.push_node(base as u32, 0, 0, 1)?;
        self.tree.guess[child as usize] = self.data.num_probes as u16 + second;
        self.tree.offset[child as usize] = base as u32;
        self.tree.count[child as usize] = 0;

        let gw = self.data.guesses[usize::from(guess)];
        let i = usize::from(second);
        self.tree.pattern[base] = pattern(gw, self.data.answers[i], &self.data.counts[i]);
        self.tree.child[base] = child;

        self.tree.guess[node as usize] = guess;
        self.tree.offset[node as usize] = base as u32;
        self.tree.count[node as usize] = 1;
        self.tree.weight[node as usize] = 2;
        Ok(())
    }
}

const _: () = assert!(MAX_HIST == NUM_PATTERNS);
const _: () = assert!(ALL_GREEN < NUM_PATTERNS as u8);
