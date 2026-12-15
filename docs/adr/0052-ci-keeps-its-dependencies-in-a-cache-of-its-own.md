# ADR-0052: CI keeps its dependencies in a cache of its own, pruned to what the run's builds used

- **Status:** Accepted
- **Date:** 2026-12-14

## Context

CI builds about 590 crates before it builds clv, each with `opt-level = 2`
([Quality gates](../../CONTRIBUTING.md#quality-gates)). On a GitHub runner, that takes 20 to 35
minutes. CI kept what it built from one run to the next with `Swatinem/rust-cache` v2.9.3.

rust-cache names a cache by a hash of the dependencies in `Cargo.toml` and `Cargo.lock`. When
the dependencies change, it restores the newest cache of another hash. It then removes from
`target` every artifact that is more than a week old: `restore.ts` calls
`cleanTargetDir(target, [], true)`, and `rmExcept` in `cleanup.ts` compares each time with
`ONE_WEEK`. An artifact keeps the time of its build. So a crate that did not change for a week
goes, and most crates did not. rust-cache has no input that turns this off.

rust-cache also saves nothing after a job that failed, unless `cache-on-failure` is set. So the
push after a failed test built everything again.

Of the 57 push runs before this decision, 15 took 20 minutes or more. Those 15 runs took 58% of
the minutes of all 57.

## Decision

The `gates` job keeps `target` and cargo's downloads with `actions/cache`, a cache for each
system.

- The job restores the newest cache of its system: a cache's key ends with the run's number, and
  the job restores by the key's start.
- Each build of the job (clippy's, and the tests') writes cargo's JSON messages to a file.
  [`.github/prune-target.sh`](../../.github/prune-target.sh) reads them. It removes from `target`
  every artifact of a dependency that no build of the run used, and clv's own artifacts, which
  every run builds again.
- The job saves a cache when a build made a dependency's artifact, and only then. It saves after
  a test or a lint that failed too.
- After a build that stopped, the script removes nothing, since the messages say only part of
  what the build uses.

The nightly job keeps rust-cache, with `cache-on-failure`. Its full builds cost no one a wait.

## Evidence

What rust-cache cost, from the logs of the runs (`gh run view <run> --log`, the lines with
`Compiling` in the `cargo test` step on Linux):

| Run | Date | Cache | Crates built | The run took |
|---|---|---|---|---|
| 48430643259 | 2026-12-09 | another hash, 5 days after a full build | 67 | 18 min |
| 49186636860 | 2026-12-14 | another hash (`p521` moved), 10 days after it | 581 | 43 min |
| 49294066952 | 2026-12-14 | the same, since the run before failed a test | 581 | 27 min |
| 49300522993 | 2026-12-14 | the same hash | 1 (clv) | 6 min on Linux, 11 min on macOS |

In run 49186636860 the first crates built were `serde_core` and `memchr`, which had not changed.

The script, on an Apple M3 Max, macOS 26.7.3, cargo 1.100.1, jq 1.8.2, with a copy of a
`target/debug` that held months of builds:

```sh
cp -c -R target/debug /tmp/copy/debug
CARGO_TARGET_DIR=/tmp/copy cargo test --no-run --message-format=json-render-diagnostics > build.json
CARGO_TARGET_DIR=/tmp/copy sh .github/prune-target.sh build.json
CARGO_TARGET_DIR=/tmp/copy cargo test --no-run
```

The script removed 1,665 entries: 31,375 MiB became 2,321 MiB. The last command then built clv
alone, 6 units, and no dependency.

On GitHub's runners, with Rust 1.95.0 (`gh workflow run CI --ref ci-faster`, twice):

| Run | Cache | Linux | macOS |
|---|---|---|---|
| 49401241881 | none | 26 min: everything built, 1,405 units kept, a cache of 1,268 MB saved | 42 min: 1,417 units kept, a cache of 1,238 MB saved after a test that failed |
| 49411465235 | the cache of the run before | 6 min: clv alone built, nothing saved | 12 min, and 10 min at a second attempt: clv alone built, nothing saved |

rust-cache's caches of the same builds were 1,474 to 1,624 MB. No run has yet met a dependency
that changed: the first one on `main` will show what it builds.

## Alternatives considered

- **rust-cache with `cache-on-failure` alone**: it saves after a failed test, and still removes
  everything on most changes of a dependency.
- **rust-cache with a key that never changes** (`add-rust-environment-hash-key: false`): it never
  removes, and never saves again either. GitHub does not write a cache twice under one key, and
  rust-cache does not save where the key matched.
- **New times on the artifacts before rust-cache saves**: rust-cache saves only when the
  dependencies change. Two changes more than a week apart still lose everything.
- **`actions/cache` with nothing removed**: each change leaves the artifacts of the crates before
  it. The 67 crates of run 48430643259 took 11 minutes to build, so a cache would grow by much
  with every change. Not measured.
- **A key that changes every month, with nothing removed**: the first push of each month builds
  everything, and the cache grows until then.
- **A job for the lints beside the job for the tests**, each with its cache: the tests would not
  wait for clippy, 13 to 38 s with a cache and 4 to 8 minutes without. It doubles the macOS jobs
  of a push, and the macOS job is the one a push waits for. In run 49397043482, GitHub cancelled
  two of three macOS jobs after 15 minutes without a runner ("capacity constraints" for macOS
  arm64), and the third waited 10 minutes.
- **sccache with GitHub's cache**: each run asks for every crate, one request each, and build
  scripts and links are not kept. Not measured.

## Consequences

- **Positive:** a change of a dependency builds that crate and the crates that depend on it, and
  no more. A failed test costs the next push nothing.
- **Accepted:** the script rests on what cargo writes: its JSON messages, and the 16 hex digits of
  a unit's hash in the names under `target/debug/deps` and `target/debug/build`. A cargo that
  names them otherwise makes the script remove too little, and the cache grows, or too much, and
  the next run builds it again. `.fingerprint` is never pruned. The caches of earlier runs stay
  until GitHub removes them: after 7 days without use, or past 10 GB in all.
- **Follow-ups:** the first run on `main` builds everything once, since `main` has no cache of
  these kinds yet.
- **Revisit when:** the `rust-version` moves. Check then that a run with nothing changed builds
  clv alone, and that the script's line in the log still says what it removed. Revisit also if
  rust-cache gets an input that keeps the artifacts older than a week.
