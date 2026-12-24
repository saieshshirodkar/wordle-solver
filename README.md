# wordle-solver

A Wordle solver written in Blood. It precomputes an optimal decision tree (average 3.4212 guesses, worst case 5, over all 2315 answers), then answers each guess by lookup.

## Build

Needs Clang 16+ and `blood` on `PATH`, run from the project root:

```bash
blood build --lto full wordle_solver.main -o wordle-solver
```

## Use

```bash
./wordle-solver        # benchmark all answers, then play interactively (g/y/b feedback)
./wordle-solver bbbyb  # print the next guess after the first one
```

## Test

```bash
blood test --release
```
