# Spec-0024: implementation notes (2026-12-10)

Notes made while implementing [Spec-0024](0024-ship-more-external-tools-pandoc-and-d2.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## Where it is built

- The branch `spec-0024` is in a worktree of its own, `../clview-spec-0024`, made from `main` at
  `d1b882b`. The owner asked for it: another session implements Spec-0023 in the main checkout at
  the same time.
- `main` does not have Spec-0023 yet. The task for pictures doesn't touch a claim, so it
  starts here. The presets' tasks wait for a merge of `main` once it has Spec-0023, as the spec's
  Approach says.
- The spec's review (`spec-update`) ran in this session, just before. It wrote the Tasks and Done
  items, with the owner's answers, so step 3 of the recipe wrote none.
- The programs are not installed on this machine (Linux). pandoc 3.14 and d2 v0.11.0 ran from
  their release archives, unpacked in a temporary directory. The tests fake both programs, as the
  tests of Spec-0022 fake `dot`.

## The review's mistake about `data:` pictures

- The review told the owner that a document refuses a picture in a `data:` URL. It read that from
  `picture.rs`'s `a_url_or_an_absolute_path_is_not_read`, which is about paths: `local()` gives
  no path for a `data:` URL, and wordcraft's importer reads the URL itself. Nobody ran it.
- The owner added a task for `data:` pictures on that word. While this task's docs were written,
  the manual's Documents section said that such a picture is drawn (PNG, JPEG, GIF, WebP, BMP).
  The 14 plots of the samples' `pandoc/ipynb/pdsh-simple-line-plots.ipynb` then showed in clv,
  from pandoc's HTML with `--embed-resources`.
- The task came out of the spec, with its requirement, its open question and its Done item. The
  Jupyter preset keeps `--embed-resources`.

## The samples

- The owner pushed the samples' repository during this session. It has `tools/` (Graphviz,
  PlantUML, Typst, man, Markdown with blocks) and `pandoc/` (17 formats), so the spec's line that
  asked for a folder for each format at the top was wrong, and changed.
- The presets' command, run over the 24 files of the eight formats in `pandoc/`, wrote 21. The
  spec's Evidence lists the three that failed, and why.
- `pandoc/README.md` speaks of a `pandoc` backend on a `spike/weavon` branch, which read these
  files through weavon as a library. That branch was not read here.

## Task 1: pictures beside a tool's input

- `Input::beside` is new in `src/source.rs`: what is beside a file, in its holder or on disk. It
  is the Org backend's `on_disk` moved there, with the `near()` that came before it. `org.rs` now
  asks it, and lost its own copy: that file is not in the task's *Files:*, and two copies of the
  function would have drifted.
- `converted` asks it before `made` consumes the input, and `shown` hands it on with
  `held_near`. The output keeps its name, `<path> (converted)`, so no backend goes by the input's
  name. What is beside it is the input's, with the input's own path from the top.
- `docs/architecture.md` is not in *Files:* either. It names `shown` and
  `Input::made_by_a_program`, so it says this too.
- The CHANGELOG has no line of its own: external tools are new in this release, so their bullet
  under Added says it.
- **The tests, each seen failing.** With `shown` handing nothing on (`held_near` not called),
  `convert_a_document_a_tool_wrote_draws_the_pictures_beside_its_input` fails on the picture
  beside the input, and `convert_a_document_a_tool_wrote_from_a_pipe_draws_no_picture_and_in_a_zip_the_zips`
  fails on the zip's picture. The pipe's half of the second test passes either way: it guards
  against a fix that would read a pipe's directory. With the output not marked as made by a
  program (`made_by_a_program(false)`), the first test fails on the picture that only a tool
  could draw, as three tests of Spec-0022 do.
- **A mistake in the test, found by running it.** The picture that "only a tool could draw" was
  first an SVG named `.sketch`. The SVG backend opens that by its first bytes, without a tool,
  so the test failed with the fix in place. The file now starts with a line that the tool takes
  off (`sketched`).

## The builds

- The machine has two cores, and another session builds on it at the same time. The owner asked
  for the quickest builds. clv's own crate is built with `opt-level = 0` and no debug info,
  through `cargo --config <file>` with a `[profile.dev]` of the session's own: no tracked file
  changed. The dependencies keep the manifest's `opt-level = 2`, because `Cargo.toml` says that
  rendering a page unoptimized times the tests out.
- So the gates ran on that build, not on the manifest's dev profile (`opt-level = 1`, line
  tables). The tests' results don't depend on clv's own optimization. A panic's backtrace has no
  lines.
