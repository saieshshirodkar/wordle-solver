# wordle-solver

Solves Wordle from a precomputed decision tree. `blood` builds the tree once, then each guess is an index lookup with no search at play time. On the shipped lists the tree averages 3.4212 guesses over all 2315 answers, sums to 7920, and never takes more than 5. The first guess is `salet`, and the shipped `wordle-tree.bin` cache makes the first run skip the build; delete that file or pass `--no-cache` to rebuild it (about 1.5 seconds here).

## Build

You need Clang 16 or newer and `blood` on `PATH`. Run from the project root:

```bash
blood build --lto full wordle_solver.main -o wordle-solver
blood build wordle_solver.genlist.main -o genlist
```

## Run it

`./wordle-solver` prints the benchmark for all 2315 answers and then plays interactively: you type five characters per guess, where `g` is green, `y` is yellow, and `b` is gray. Pass feedback for the first guess as an argument when you want one answer and no game:

```bash
./wordle-solver bbbyb
```

That prints the second guess, `drone`. `--help` prints the full option list and `--version` prints the version.

The options you will actually set:

- `--list PATH`: answer list (default `data/answers.txt`)
- `--allowed PATH`: extra guesses beyond the answers (default `data/guesses.txt`)
- `--cache PATH`: tree cache file (default `wordle-tree.bin`), keyed on both lists and every build knob, so edits rebuild instead of serving a stale tree
- `--root WORD`: fix the first guess, or pass `auto` for the entropy pick
- `--rounds N`: policy iteration rounds (default 6)
- `--no-cache`, `--no-bench`, `--answers-only`: skip the cache, skip the benchmark, or play with answers only

Environment variables cover the remaining knobs: `WORDLE_ROOT`, `WORDLE_ROUNDS`, `WORDLE_LAMBDA`, `WORDLE_GREEN`, `WORDLE_STAT` (`mean`, `median`, or `min`, default `min`), `WORDLE_THREADS`, and `WORDLE_VERBOSE`. Flags win over the environment where both exist. A non-finite `WORDLE_LAMBDA` such as `nan` or `inf` is ignored rather than poisoned into the scores.

## How it works

A greedy pass picks each guess by Shannon entropy over the feedback buckets: the guess whose answers split most evenly wins. Policy iteration then measures the exact cost to go at every node in that tree, fits a value function keyed on the remaining-answer count, and rebuilds against it, keeping the best tree seen. A lookahead pass finishes the job at depth 1 and below: it takes the eight best candidates by fitted score, builds the subtree under each one for real, and keeps the guess with the lowest exact total. Greedy alone sums to 7947; lookahead closes the gap to 7920. Nodes with fewer than four answers left score their own answers directly instead of searching probes, which is exact and cheaper.

The build precomputes one pattern byte per (guess, answer) pair, 12972 by 2315 bytes laid out answer-major so scans read contiguous rows. Scans split over Blood's task pool in fixed chunks, so the thread count you run with never changes the tree you get; small nodes run on one thread. Everything sits in Blood's standard library, with no `unsafe` blocks and no other dependencies.

## Word lists and genlist

`data/answers.txt` holds the 2315 original answers and `data/guesses.txt` holds 10657 more valid guesses. Newer NYT lists work through `--list` and `--allowed`; treat any total from them as a different optimum, because the lists differ. `genlist` builds a sorted five-letter list from any number of dictionaries, one word per line:

```bash
./genlist /usr/share/dict/words data/guesses.txt
```

## Tests

```bash
blood test --release
```

74 tests mirror the module layout under `tests/`. They pin the pattern kernel against a slow reference over all five-letter words on a five-letter alphabet, the greedy total of 7947, and the optimized total of 7920 with its 2/3/4/5 distribution (96, 1203, 961, 55).

## Layout

`app/` holds both entry points (`main`, `genlist`) plus CLI parsing, config, and the tree cache. `core/` holds the pure logic: word encoding, feedback patterns, scoring tables, the flat-column tree, word-list loading, and the benchmark walk. `builder/` holds the tree builder: candidate scans over the pattern matrix, bucket partitioning, value-function fitting, and the lookahead pass. `tests/` holds the suite.
