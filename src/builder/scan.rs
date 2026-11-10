use std::sync::Arc;

use crate::error::{Error, Result};
use crate::pattern::pattern;
use crate::scoring::{Histogram, ScoreTable};
use crate::types::ALL_GREEN;

use super::Builder;
use super::NO_INDEX;
use super::ScanData;
use super::candidate::{Candidate, candidate_better};
use super::pool::{Task, pool};

const BLOCK: usize = 32;
const PAT: usize = 256;
const MIN_WORK_PER_THREAD: usize = 14_000;

pub(super) struct Scratch {
    counts: Vec<u16>,
    dirty: Vec<u8>,
    len: Vec<u32>,
    max: Vec<u16>,
}

impl Scratch {
    fn new() -> Self {
        Self {
            counts: vec![0; BLOCK * PAT],
            dirty: vec![0; BLOCK * PAT],
            len: vec![0; BLOCK],
            max: vec![0; BLOCK],
        }
    }

    #[inline]
    fn reset(&mut self, n: usize) {
        for i in 0..n {
            let base = i * PAT;
            for j in 0..self.len[i] as usize {
                self.counts[base + self.dirty[base + j] as usize] = 0;
            }
            self.len[i] = 0;
            self.max[i] = 0;
        }
    }

    fn score(&self, i: usize, table: &ScoreTable) -> f64 {
        let base = i * PAT;
        let mut s = 0.0f64;
        for j in 0..self.len[i] as usize {
            let p = self.dirty[base + j] as usize;
            let c = self.counts[base + p];
            s += table.bucket(usize::from(c));
            if c == 1 && p != ALL_GREEN as usize {
                s += table.singleton_penalty();
            }
        }
        s
    }
}

#[inline]
fn is_answer(data: &ScanData, rem: &[u16], gi: usize) -> bool {
    if gi < data.num_probes {
        return false;
    }
    let ai = u16::try_from(gi - data.num_probes).unwrap_or(u16::MAX);
    rem.binary_search(&ai).is_ok()
}

fn run_range(
    matrix: &Arc<Vec<u8>>,
    data: &Arc<ScanData>,
    scores: &Arc<ScoreTable>,
    rem: &[u16],
    lo: u16,
    hi: u16,
) -> Candidate {
    let mut best = Candidate::default();
    if lo >= hi {
        return best;
    }
    let mut scratch = Scratch::new();
    let mut block_start = lo;
    while block_start < hi {
        let block_end = block_start.saturating_add(BLOCK as u16).min(hi);
        let width = usize::from(block_end - block_start);
        scratch.reset(width);
        fill(&mut scratch, matrix, data, rem, block_start, width);
        for i in 0..width {
            let guess_index = usize::from(block_start) + i;
            let cand = Candidate {
                selection: scratch.score(i, scores),
                max_bucket: scratch.max[i],
                nonzero: u16::try_from(scratch.len[i]).unwrap_or(u16::MAX),
                index: u16::try_from(guess_index).unwrap_or(NO_INDEX),
                is_answer: is_answer(data, rem, guess_index),
            };
            if candidate_better(&cand, &best) {
                best = cand;
            }
        }
        block_start = block_end;
    }
    best
}

fn scan_candidates(data: &Arc<ScanData>, scores: &Arc<ScoreTable>, rem: &[u16]) -> Candidate {
    let mut best = Candidate::default();
    let mut hist = Histogram::new();
    for &candidate in rem {
        let candidate_idx = usize::from(candidate);
        let guess = data.guesses[data.num_probes + candidate_idx];
        hist.reset();
        for &answer in rem {
            let answer_idx = usize::from(answer);
            hist.add(pattern(
                guess,
                data.answers[answer_idx],
                &data.counts[answer_idx],
            ));
        }
        let cand = Candidate {
            selection: hist.score(scores),
            max_bucket: hist.max_bucket(),
            nonzero: hist.nonzero(),
            index: data.num_probes as u16 + candidate,
            is_answer: true,
        };
        if candidate_better(&cand, &best) {
            best = cand;
        }
    }
    best
}

#[inline]
fn fill(
    scratch: &mut Scratch,
    matrix: &Arc<Vec<u8>>,
    data: &Arc<ScanData>,
    rem: &[u16],
    base_guess: u16,
    width: usize,
) {
    let Scratch {
        counts,
        dirty,
        len,
        max,
    } = scratch;
    if matrix.is_empty() {
        for &ai in rem {
            let ai = usize::from(ai);
            let target = data.answers[ai];
            let cnt = data.counts[ai];
            for i in 0..width {
                let g = data.guesses[usize::from(base_guess) + i];
                let p = pattern(g, target, &cnt);
                let base = i * PAT;
                let c = &mut counts[base + p as usize];
                *c += 1;
                if *c == 1 {
                    let l = len[i] as usize;
                    dirty[base + l] = p;
                    len[i] = l as u32 + 1;
                }
                if *c > max[i] {
                    max[i] = *c;
                }
            }
        }
    } else {
        let row_len = data.row_len;
        for &ai in rem {
            let base = usize::from(ai) * row_len + usize::from(base_guess);
            let row = &matrix[base..base + width];
            for (i, &p) in row.iter().enumerate() {
                let off = i * PAT + p as usize;
                let c = &mut counts[off];
                *c += 1;
                if *c == 1 {
                    let l = len[i] as usize;
                    dirty[i * PAT + l] = p;
                    len[i] = l as u32 + 1;
                }
                if *c > max[i] {
                    max[i] = *c;
                }
            }
        }
    }
}

pub(super) fn pick(
    node: u16,
    matrix: &Arc<Vec<u8>>,
    data: &Arc<ScanData>,
    scores: &Arc<ScoreTable>,
    rem: &[u16],
    threads: usize,
) -> Result<u16> {
    let hi = u16::try_from(data.guesses.len()).unwrap_or(u16::MAX);
    let best = if rem.len() < 4 {
        scan_candidates(data, scores, rem)
    } else {
        let span = usize::from(hi);
        let chunk = span.div_ceil(threads) as u16;
        let mut tasks: Vec<Task> = Vec::with_capacity(threads);
        for t in 0..threads {
            let shift = usize::from(chunk) * t;
            let lo = u16::try_from(shift).unwrap_or(u16::MAX).min(hi);
            let hi = lo.saturating_add(chunk).min(hi);
            let matrix = Arc::clone(matrix);
            let data = Arc::clone(data);
            let scores = Arc::clone(scores);
            let rem = rem.to_vec();
            tasks.push(Box::new(move || {
                run_range(&matrix, &data, &scores, &rem, lo, hi)
            }));
        }
        let mut best = Candidate::default();
        let mut results = pool().run(tasks);
        results.sort_by_key(|c| c.index);
        for c in results {
            if candidate_better(&c, &best) {
                best = c;
            }
        }
        best
    };
    if best.index == NO_INDEX {
        return Err(Error::NoCandidate { node });
    }
    Ok(best.index)
}

impl Builder {
    pub(super) fn threads_for(&self, work: usize) -> usize {
        let hw = self.config.threads();
        hw.min((work / MIN_WORK_PER_THREAD).max(1))
    }
}
