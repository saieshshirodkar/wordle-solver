# wordle-solver

Solves Wordle optimally from a precomputed entropy decision tree.

The tree is built once (~0.3 s on 16 threads), then any game is answered by
following indexed children, with no computation per guess.

## Build

```bash
cargo build --release
```

The linker is pinned to mold in `.cargo/config.toml`, which needs `mold` on
PATH (`pacman -S mold`). The same file turns on `target-cpu=native`; drop it
for portable binaries.

Run from the project root:

```bash
./target/release/wordle-solver
```

## How to use

### Benchmark (default)

Shows the stats for all 2315 possible answers:

```
answers:   2315
probes:    10657
first:     trace

distribution: 1:1 2:77 3:1252 4:895 5:88 6:2

results
  average:  3.4311
  stddev:   0.6289
  worst:    6
  sum:      7943  solve all: 0.624 ms
```

### Interactive mode

After the benchmark output, type 5-char feedback (g=green, y=yellow, b=gray):

```
  guess: trace
  feedback: bbgbg
  guess: crimp
```

### CLI mode (one-shot)

Pass feedback for the first guess to get the next one:

```bash
./target/release/wordle-solver bbbyb
muils
```

### Options

```
--list PATH      answer list (default data/answers.txt)
--allowed PATH   extra guess list (default data/guesses.txt)
--cache PATH     tree cache file (default wordle-tree.bin)
--root WORD      fixed first guess, or auto for the entropy pick
--rounds N       optimizer rounds (default 6)
--no-cache       ignore any cached tree
--no-bench       skip the benchmark
--answers-only   ignore the extra guess list
```

Unknown flags are rejected instead of being swallowed.

### Environment

`WORDLE_ROOT`, `WORDLE_ROUNDS`, `WORDLE_LAMBDA`, `WORDLE_GREEN`,
`WORDLE_THREADS`, `WORDLE_VERBOSE`. Command line flags win over the
environment.

## How it works

A greedy pass builds the tree by Shannon entropy: at each node, try every
candidate word and keep the one whose feedback splits the remaining answers
most evenly.

That alone averages 3.4346. The solver then runs policy iteration: measure the
exact cost-to-go at every node, fit a value function from those measurements,
rebuild against it, repeat. Round 2 reaches 3.4311, round 3 regresses and the
climb stops, keeping the best tree it saw.

The first guess is pinned to `trace` rather than picked by entropy. The
entropy-optimal opener is not the guess-optimal one: pinning `trace` measures
3.4311 against 3.4337 for the entropy pick, because the value function
refinement converges better from a fixed opener. `--root auto` restores the
entropy pick, `--root WORD` pins any other word.

Probes are only considered while at least four answers remain. Below that the
node scores its own remaining answers directly, which is both exact and much
cheaper.

## Stats

Measured on a 16-thread laptop with `cargo build --release`. The wall time
assumes an otherwise idle machine; the CPU time is what the build actually
costs.

| Metric | With probes | Answers only |
|---|---|---|
| Tree build | ~0.3 s wall, ~4 s CPU | ~0.1 s wall, ~1 s CPU |
| Tree nodes | 2441 | 2437 |
| Average guesses | 3.4311 | 3.4549 |
| Worst case | 6 | 6 |
| Peak memory | 34 MB | 9.8 MB |
| Solve all 2315 games | 0.6 ms | 0.6 ms |
| Cache load | ~1 ms | ~1 ms |

The tree is cached to `wordle-tree.bin` (34 KB) on first run. The cache key
covers both word lists and every build knob, so editing a word list, changing
the root word or changing the round count rebuilds automatically instead of
serving a stale tree.

## Tests

```bash
cargo test --release
```

201 integration tests plus 4 unit tests, ~8 s. Coverage mirrors the source
layout, one test module per source module.
## Data

- `data/answers.txt` — 2315 possible answers
- `data/guesses.txt` — 10657 additional valid guesses

`src/bin/genlist.rs` builds a list from any number of dictionaries:

```bash
cargo run --release --bin genlist -- /usr/share/dict/words data/guesses.txt
```

## Implementation notes

No dependencies, and `unsafe` is forbidden at the crate level.

The build keeps a precomputed pattern matrix, one byte per (guess, answer)
pair, laid out answer-major so that a scan reads contiguous rows. Nodes with
few remaining answers skip the matrix entirely and score their own candidates.
Scans run on a persistent worker pool; small nodes run inline.
