# Spec-0024: implementation notes (2026-12-10)

Notes made while implementing [Spec-0024](0024-ship-more-external-tools-pandoc-and-d2.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## Where it is built

- The branch `spec-0024` is in a worktree of its own, `../clview-spec-0024`, made from `main` at
  `d1b882b`. The owner asked for it: another session implements Spec-0023 in the main checkout at
  the same time.
- `main` does not have Spec-0023 yet. The two tasks for pictures don't touch a claim, so they
  start here. The presets' tasks wait for a merge of `main` once it has Spec-0023, as the spec's
  Approach says.
- The spec's review (`spec-update`) ran in this session, just before. It wrote the Tasks and Done
  items, with the owner's answers, so step 3 of the recipe wrote none.
- The programs are not installed on this machine (Linux). pandoc 3.14 and d2 v0.11.0 ran from
  their release archives, unpacked in a temporary directory. The tests fake both programs, as the
  tests of Spec-0022 fake `dot`.
