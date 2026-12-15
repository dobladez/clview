# ADR-0053: CI runs the tests on a thread a core

- **Status:** Accepted
- **Date:** 2026-12-14

## Context

The integration tests are the longest step of a push with a cache: about 200 s on Linux and
330 s on macOS ([Quality gates](../../CONTRIBUTING.md#quality-gates)). They wait on a
pseudo-terminal for about half of their time. libtest starts one thread for each core, and
GitHub's runners have 4 cores on Linux and 3 on macOS. More threads than cores would fill the
time that the tests wait.

Some tests hold a worker to a time: the costliest diagrams that merman accepts must be drawn
within its deadline ([ADR-0031](0031-mermaid-diagrams-through-merman-in-a-worker-process.md)).

## Decision

CI runs `cargo test` with libtest's own count of threads, one for each core.

## Evidence

On an Apple M3 Max (14 cores), macOS 26.7.3, the test binary run by itself, without the tmux
tests:

```sh
target/debug/.../it-<hash> --skip view_tmux:: --test-threads=<n>
```

| Threads | 481 tests took | CPU time |
|---|---|---|
| 4 | 120 s | 258 s |
| 14 | 47 s | 278 s |
| 28 | 37 s | 295 s |

All tests passed each time.

On GitHub's runners, with Rust 1.95.0, `cargo test --locked -- --test-threads=8` against
`cargo test --locked`, the integration tests took:

| Runner | A thread a core | 8 threads |
|---|---|---|
| Linux, 4 cores | 192 s and 213 s (runs 49411465235, 49401241881) | 150 s, 1 test failed (run 49417603493) |
| macOS, 3 cores | 322 s, 335 s and 338 s (the same runs, and a second attempt) | 224 s, 2 tests failed (run 49417603493) |

With 8 threads, `mermaid::the_costliest_diagrams_merman_accepts_are_drawn_under_the_caps` failed
on both runners: merman said `deadline_exceeded` for `nodes-15000.mmd` on Linux and for
`class-15000.mmd` on macOS. It passed in every run with a thread a core. On macOS,
`convert::convert_run_capped_names_a_program_it_cant_run_printable` failed too, with nothing on
stderr. That failure came from the test, not from the count of threads. The test gave the
supervisor a lifeline that ended at once. When the supervisor saw that end before it started the
program, it exited without a word. The test now holds the lifeline open, as clv does. Under load
on 14 cores, the test failed once in 500 runs before that change, and never in 500 after it.

## Alternatives considered

- **8 threads**: 40 to 110 s less a push, and a test of a worker's caps that fails. A worker that
  shares its core no longer does within its deadline what it does alone.
- **A count between** (5 or 6): not measured. Any count past the cores takes a core from a
  worker with a deadline, less often.
- **Two runs of the tests**, the tests that hold a worker to a time on a thread a core, and the
  others on more: someone must list the first kind by name, and a new test of that kind that is
  not listed fails only sometimes.

## Consequences

- **Accepted:** the integration tests take 3 to 6 minutes of a push.
- **Revisit when:** the runners have more cores, or the tests that hold a worker to a time run
  apart from the others.
