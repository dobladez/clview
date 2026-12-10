# clview — instructions for agents

A terminal viewer: pages drawn through the kitty graphics protocol, a pager over them.
`docs/usage.md` says what it does, and `docs/architecture.md` how it works. When a change needs
documenting, `CONTRIBUTING.md`'s "Where a fact goes" says which doc it belongs in. Write every
doc, and every commit message, to `CONTRIBUTING.md`'s "Writing" rules.

## Layout
- `src/view/`: the viewer. It knows what it shows only through the traits in `src/source.rs`
  (`Source`, `Render`, `Pool`, `Frame`, `Container`), never a backend, and takes the backends built
  from `main.rs`, which alone names `source::BACKENDS`; `the_viewer_names_no_backend` checks it
  (`CONTRIBUTING.md`'s rule "The core never depends on an extension"; `docs/architecture.md`'s "Layers" has the three layers and what each may depend on).
- `src/source/<backend>.rs`: one backend each, behind a cargo feature, listed in
  `source::BACKENDS`. A backend makes a claim on a file (from its first bytes and its name), and
  says which options it takes; the strongest claim on a file wins. Options that belong to one kind of file
  (a PDF's `--password`) are the backend's, never the viewer's. `docs/architecture.md` has their
  table: the order they are asked in and why, how each tells its files, and what each keeps.
- `src/source/`'s other files serve them: `dir.rs` (a directory as a `Container`), `joined.rs`,
  `later.rs` and `folder.rs` (a list's tiles, a file not opened until its tile is wanted, and its
  folders), `picture.rs` (the pictures a document refers to, and the fenced blocks it shows as pictures, drawn by the backends), `convert/card.rs` (the notice cards the external tools show in place of a file), `svg/html.rs`
  (an SVG's HTML labels, through Blitz, for `svg.rs`), `worker.rs` (a worker process of clv's own,
  `clv --worker <name>`, for a backend's work that can only be bounded as it is spent: its CPU
  time and heap capped, killed past them; `source::WORKERS` lists them, as `BACKENDS` does
  backends), `threads.rs` (render threads for a backend with nothing better), `head.rs` and
  `tree.rs` (what a zip's first files say, and the directories an archive's names make),
  `zipped.rs` (a zip read within its limits, for the zip backend and the epub's), `markup.rs`
  (HTML cut into tags and text as the Word backend's importer cuts it, for the passes over HTML
  of that backend and the epub's) and `slug.rs` (a heading's id as GitHub gives it, for the Word
  backend's Markdown and the Org backend's headings).

## Specs
A change larger than a commit goes through a spec in `docs/specs/` (its README has the lifecycle,
`project.md` this project's commands): the `spec-*` skills in `.agents/skills/` write, review,
list and implement them.

@CONTRIBUTING.md
