# wordle-solver

Solves Wordle optimally from a precomputed decision tree, written in Blood.

The tree is built once (~1.4 s on this machine), then any game is answered by
following indexed children, with no computation per guess. The shipped
`wordle-tree.bin` cache (built from the default lists and knobs) makes the
first run instant; delete it or pass `--no-cache` to rebuild.

## Build

```bash
blood build --lto full wordle_solver.main -o wordle-solver
blood build wordle_solver.genlist.main -o genlist
```

Needs Clang 16+ and `blood` on PATH. Run from the project root:

```bash
./wordle-solver
```

## How to use

### Benchmark (default)

Shows the stats for all 2315 possible answers:

```
answers:   2315
probes:    10657
first:     salet

distribution: 2:96 3:1203 4:961 5:55

results
  average:  3.4212
  stddev:   0.6118
  worst:    5
  sum:      7920  solve all: 0.300 ms
```

### Interactive mode

After the benchmark output, type 5-char feedback (g=green, y=yellow, b=gray):

```
  guess: salet
  feedback: bbgyg
  guess: crane
```

### CLI mode (one-shot)

Pass feedback for the first guess to get the next one:

```bash
./wordle-solver bbbyb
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
`WORDLE_STAT`, `WORDLE_THREADS`, `WORDLE_VERBOSE`. Command line flags win
over the environment.

`WORDLE_STAT` picks the statistic used to fit the value function from the
previous tree: `mean`, `median` or `min` (the default). The tree keeps the
cheapest observed cost-to-go for each remaining-answer count.

## How it works

A greedy pass builds the tree by Shannon entropy: at each node, try every
candidate word and keep the one whose feedback splits the remaining answers
most evenly.

The solver then runs policy iteration: measure the exact cost-to-go at every
node, fit a value function from those measurements keyed on the
remaining-answer count, rebuild against it, and keep the best tree seen.

Finally, a lookahead pass rebuilds once more scoring depth-1 candidates by
the exact cost of the subtree each one actually builds (shortlist of 8 by
the fitted score), which is what closes the remaining gap: 3.4268 from
policy iteration alone, 3.4212 (7920 total, worst case 5) with lookahead,
matching the published optimum for these lists.

The first guess is pinned to `salet`: the entropy-optimal opener splits the
answer list best in bits, yet the tree below it ends up worse, because the
greedy pass fragments the larger buckets.

Probes are only considered while at least four answers remain. Below that
the node scores its own remaining answers directly, which is both exact and
much cheaper.

## Stats

Measured on the development laptop (16 threads) with a `--lto full` Blood build:

| Metric | With probes | Answers only |
|---|---|---|
| Tree build | ~1.5 s wall | ~0.6 s wall |
| Tree nodes | 2415 | 2424 |
| Average guesses | 3.4212 | 3.4449 |
| Worst case | 5 | 6 |
| Solve all 2315 games | ~0.6 ms | ~0.7 ms |
| Cache load | ~1 ms | ~1 ms |
| Peak memory (build) | ≤32 MiB | ≤32 MiB |

The tree is cached to `wordle-tree.bin` on first run (a copy is shipped).
The cache key covers both word lists and every build knob, so editing a
word list, changing the root word or changing the round count rebuilds
automatically instead of serving a stale tree. The cache format is the
same v7 layout the Rust solver used.

## Tests

```bash
blood test --release
```

70 tests, mirroring the module layout (`tests/*_tests.blood`).

## Data

- `data/answers.txt` — 2315 possible answers (official original list)
- `data/guesses.txt` — 10657 additional valid guesses (12972 total)

Newer NYT lists (2309 answers, 14855 guesses) work unchanged via
`--list`/`--allowed`; the optimum on those lists is a different number.

`genlist` builds a list from any number of dictionaries:

```bash
./genlist /usr/share/dict/words data/guesses.txt
```

## Implementation notes

No dependencies beyond the Blood standard library, and no `unsafe` (Blood
has none). The build keeps a precomputed pattern matrix, one byte per
(guess, answer) pair, laid out answer-major so that a scan reads contiguous
rows. Scans run on Blood's structured task pool (`std.tasks.PoolTasks`),
chunked exactly so results do not depend on the thread count; small nodes
run inline.

Layout: `app/` holds the entry points and I/O modules (`main`, `genlist`,
`cli`, `config`, `cache`), `core/` holds the pure logic (`types`, `error`,
`encode`, `fmt`, `pattern`, `scoring`, `tree`, `wordlist`, `solver`),
`builder/` holds the tree builder (`builder`, `candidate`, `partition`,
`scan`, `value`), and `tests/` holds the test suite.
