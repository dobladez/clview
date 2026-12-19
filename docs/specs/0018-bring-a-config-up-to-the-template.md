# Spec-0018: Bring an existing config up to this release's template

- **Status:** Draft
- **Date:** 2026-11-26
- **Related:** [Spec-0015](0015-read-options-and-keys-from-a-config-file.md), which made
  `--generate-config` and `--print-config`; [Spec-0017](0017-save-pager-settings-to-an-autosave-file.md)
  (Done), whose `import` and `autosave-to` lines this keeps in place;
  [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md) and
  [Spec-0024](0024-ship-more-external-tools-pandoc-and-d2.md) (Done), whose `[tool.<Name>]` tables,
  presets and `approve-tools` a config now holds;
  [ADR-0043](../adr/0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md) (the config
  in TOML); [ADR-0046](../adr/0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md)
  (clv never edits the config); [The config file](../usage.md#the-config-file) and
  [External tools](../usage.md#external-tools) in the manual, and
  [The config](../architecture.md#the-config-configrs) in the architecture. It delivers none of
  README's Plans.

## Summary

`clv --generate-config` writes a template of every option, external tool and key, commented out.
It refuses when a config is there. A reader who wrote a config with one release never sees the
options, commands and external tools that later releases add, with their help. To see them, the
reader generates a template elsewhere and copies their lines into it by hand. This spec makes
`--generate-config` do that for them. When a config is there, clv writes this release's template
with what the config sets set in it, as `config.new.toml` beside the config. clv never writes over
the config: the reader compares the two files and moves the new one over the old.

```
$ clv --generate-config
clv: ~/.config/clv/config.toml is there already: its settings are in this release's template beside it
clv: compare them, then move the new file over it: diff ~/.config/clv/config.toml ~/.config/clv/config.new.toml
/Users/me/.config/clv/config.new.toml
```

The merge also needs a fix to the template itself. Today a config with one `[tool.<Name>]` table of
its own loses the examples of every preset, in `--print-config` too. So such a reader never sees a
preset that a later release adds, such as D2's in 0.8.0.

Whether the merged config goes beside the config or over it, with a copy kept, is the owner's
decision (Open questions). The first draft wrote over it, and its design is kept after
[Done](#done).

## Requirements

### The template's examples beside the config's tables

- `--print-config` and `--generate-config` write each table of the config (`[tool.<Name>]`) as the
  config has it. Then they write the template's tables that the config has no table of, by their
  names in any case, commented out (`# [tool.Graphviz]`). Today a config with a table of its own
  gets none of the template's.
- What they write reads back to the same tables: the examples are comments.

### What `--generate-config` writes

- When nothing is at the place of the config, `--generate-config` writes the template there, as
  today.
- When a config is there, clv reads it as a run reads it. It reads the config, the files that it
  imports, its tables (each handed to its backend) and its keys. When a run would refuse the
  config, clv refuses it with the same message (file, line, why), and writes nothing.
- So a build without some backends refuses a config that names what the build lacks (`width`), as
  a run does. It never writes a merged config that lost the reader's lines. The reader runs
  `--generate-config` with the full build.
- clv writes the **merged config**: this build's template, with each option, table and key of the
  config set in it. clv writes them as `--print-config` writes them (`config::written`). These come
  from the config alone:
  - Not the command line: `clv --theme dark --generate-config` does not write `theme`.
  - Not the files that the config imports. The autosave file's values stay in the autosave file,
    and the approvals that `A` saved there too.
  - The `import` and `autosave-to` lines as the config writes them: set where the config sets them,
    and commented out with their defaults where it leaves them out. An option that the config sets
    below `import` stays below it.
  - An option set to its default (`theme = "auto"`) stays set, since the reader may have written it
    to pin it. A key bound as it is by default is commented out, as `--print-config` writes it,
    since such a binding changes nothing.
  - `approve-tools` as the config sets it, an array of names.
  - The config's tables, and the template's examples, as the first part says.
- The merged config reads back to the same options, keymaps, tables and lines as the config. A test
  checks it.
- The merged config does not have the reader's comments, blank lines and order. The config keeps
  them, and the comparison shows them.
- An untouched template is a fixed point. When `--generate-config` runs over the file that it
  wrote, it writes nothing. The same holds when the reader set values in that file by taking `# `
  away. Today `--print-config` writes `import` set for a config that leaves the line out. So the
  merge takes the line as the config writes it.

### Where it writes

These hold for the answer that this review recommends to the 🔴 question: beside the config.

- clv never writes over the config. It writes the merged config to a new file in the config's
  directory: the config's name with `.new` before its extension. `config.toml` gives
  `config.new.toml`, and `clvrc` gives `clvrc.new`. The name keeps `.toml`, so an editor reads it as
  TOML.
- The directory is that of the path as clv names it. For a config that is a symbolic link (into a
  dotfiles repository, or the Nix store under home-manager), that is the link's directory. clv
  never follows the link to write.
- clv makes the file with `create_new`, with the config's permissions. A config at `0600` gives a
  file at `0600`, since a table's `env` can hold a token.
- When the merged config is the config's text, clv writes nothing. It says on stderr that the
  config is this release's template already.
- When the new file is there with the text that clv would write, clv writes nothing. When it is
  there with other text, clv refuses and names it, since it can be the reader's merge in progress.
- When the write fails, clv removes what it made, and says why with the file's name.
- On stdout, clv prints the path of the file to look at, whole, as today: the new file, or the
  config when clv wrote nothing. So `$EDITOR "$(clv --generate-config)"` opens it. On stderr, clv
  says what it did, with a command that compares the two files. Every path goes through
  `printable`.
- At the place of the config, clv refuses a link that leads nowhere, a directory, and another file
  that is not a regular file, as today.

### Which config

- `--config FILE --generate-config` does the same with `FILE`.
- `--no-config --generate-config` works on the reader's own config, as it does today. It merges
  that config when it is there: `--no-config` says which config a run reads, and this run writes
  one.

### The rule, and the docs

- The rule of [ADR-0046](../adr/0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md)
  stays: clv never edits a config, and never writes over one. The template's first line stays true
  ("never changes it").
- Usage's "This is the only time that clv writes a config" becomes: clv writes a config only where
  none is, and otherwise the new file beside it. `--generate-config`'s line in `--help` says the
  same.

## Out of scope

- **The reader's comments and layout kept** in the merged config, by a format-preserving edit
  (`toml_edit`). It would be a new dependency of clv's, though `Cargo.lock` holds toml_edit
  0.25.17 already, through proc-macro-crate. But every example in the template is a comment, and
  toml_edit keeps a comment as opaque text beside a key. So to put a new option's help among the
  reader's comments is text surgery, with toml_edit or without it. The config keeps the reader's
  comments, and the comparison shows them.
- **A version number** in the config. [Spec-0017](0017-save-pager-settings-to-an-autosave-file.md)'s
  Decided and ADR-0046's alternatives say why not yet.
- **A config that a release refuses brought up to date**, such as an old name (`zoom = 2`) written
  as its new one (`per-row = 2`). clv refuses such a config today. To merge it, the reader fixes the
  line that the message names. A release that renames an option of the config can add it here.
- **A notice when clv runs** that the config is older than options of this release. clv would need
  the release that wrote the config, so a version number, or a scan of each run's config. A scan
  would nag a reader whose short config is short by choice. The changelog says what is new.
- **A diff, or a list of what changed, made by clv.** The reader's `diff`, or their dotfiles
  repository's, shows it, and clv names the command.
- **clv moving the new file over the config**, and a prompt before it. The reader moves it, after
  the comparison.
- **The autosave file's values written into the config.** They stay in the file that clv saves to,
  and the config's `import` line still reads them.

## Approach

**Files:**

- `src/view/config.rs`: `written` writes the template's examples after the config's tables (the
  first part). A function gives the config's own lines: `Config::options` without
  `From::Imported`, and `import` only where the config writes it. (`Config::read_at` fills in the
  default line as `line: 0`.) `config::generate` keeps its place for a config that is not there. A
  function beside it writes the new file: its name from the config's, `create_new`, the mode from
  the config's permissions (`std::os::unix::fs::OpenOptionsExt::mode`), and the text compared first.
- `src/view/mod.rs`: `view` handles `--generate-config` before it reads the config today. It will
  handle it where it handles `--print-config`: after it reads the config, configures the backends
  and binds the keys. The config is that of `config::place`, with `--no-config` or without it.
  `generate` calls `config::written` with `configured(Parsed::default(), &own)`, so that nothing
  of the command line gets in. `--generate-config`'s help line in `OPTIONS` and its test in
  `--help` change.
- `tests/it/view.rs`: `generate_config_writes_the_template_once_and_print_config_prints_it`
  checks the merge where it checks the refusal, and new `generate_config_…` tests beside it.
- `tests/it/convert.rs`: `convert_print_config_writes_the_converters` checks the examples after
  the config's table.
- `docs/usage.md` (A config to start from, The config in effect, External tools),
  `docs/architecture.md` (The config as text, and where `view` handles `--generate-config`),
  `CHANGELOG.md`, and an ADR.

**Patterns to follow:**

- A config read and checked as a run checks it, then written: `view::print_config` and
  `config::written`.
- A config filtered by where its lines are: `Config::without_autosave`.
- A file made only where none is, its directory made, its errors with its name:
  `config::generate`.
- A config written and read back: `the_config_in_effect_is_written_as_a_config_that_reads_back_as_itself`
  and `the_config_in_effect_places_each_value_above_or_below_import_and_reads_back`, in
  `src/view/config.rs`.

**Decided:**

- `--generate-config` stays the verb. Today it refuses in the case that this spec serves, and its
  promise holds: it never writes over a config. A new verb (`--upgrade-config`) would leave
  `--generate-config` refusing there, with a message that names the new verb.
- clv writes a file, not only stdout. With `clv … > ~/.config/clv/config.toml`, the shell empties
  the config before clv reads it, and the reader loses the config.
- The merged config comes from the config alone, as the Requirements say. The command line belongs
  to one run, and the autosave file keeps what clv saves.
- What a run refuses, the merge refuses: a smaller build does not merge a full build's config. A
  smaller build would drop the names that it does not know, and the reader's lines with them.
- The template's examples go beside the config's tables in `--print-config` too, since both use
  `config::written`. `--print-config` writes a default as an example, and a preset is a default.
  The names are compared in any case, since a table of the reader's takes a preset's place in any
  case ([External tools](../usage.md#external-tools)).
- The ADR records the alternatives: refuse, as today; over the config with a copy (the first
  draft); beside it; stdout alone; `toml_edit` in place; a new verb; a notice when clv runs.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🔴 **Beside the config, or over it with a copy?** The first draft (2026-11-26) wrote the merged
  config over the config, and kept the old one as `config-<time>.toml`. The owner then suggested
  the time as a prefix of the copy's name. This review recommends `config.new.toml` beside the
  config, and never over it. The choices:
  - **Beside** (recommended). clv never touches the config, so ADR-0046's rule and the template's
    first line stay true. A link into a dotfiles repository or the Nix store works the same, and the
    first draft refuses it. No copy, no date in UTC, no rename and no `-2` names: no copies to
    clean up. The reader keeps their comments as they merge by hand, with a diff that shows each new
    line. It costs the reader one `mv`.
  - **Over it, with a copy** (the first draft, kept after [Done](#done)). One command does it all,
    and the old file stays byte for byte. But the config loses the reader's comments and order at
    once, and the reader copies them back from the copy. A link is refused. ADR-0046's rule changes.
  - **Stdout alone.** The least code, but `> config.toml` empties the config before clv reads it.

  With the second, the first draft's section takes the place of "Where it writes", and its two 🟡
  questions come back.
- 🟡 **The new file's name.** `config.new.toml`, not `config.toml.new` (pacman's `.pacnew`), so that
  an editor reads it as TOML.

## Tasks

- [ ] **The template's examples beside the config's tables** — `config::written` writes the
  config's tables, then the template's tables that the config has none of by name in any case,
  commented out. It ships alone, before the 🔴 question is settled. *Files:* `src/view/config.rs`,
  `tests/it/convert.rs`, `docs/usage.md`, `docs/architecture.md` (its `# [convert.Graphviz]` is
  `# [tool.Graphviz]` now), `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv config::`: a table
  of the config and the template's others, one named in another case left out, read back the same;
  `cargo test -j 2 --test it convert_print_config_writes_the_converters`: the config's
  `[tool.Sketch]`, then `# [tool.Graphviz]`, read back the same.
- [ ] **The merge beside the config** — `--generate-config` over a config: read it as a run does,
  refuse what a run refuses, write the merged config beside it, nothing over it. Nothing written
  for a config that is the template already, or for a new file already there with that text. The
  usage, the architecture, the changelog and the ADR. *Files:* `src/view/mod.rs`,
  `src/view/config.rs`, `tests/it/view.rs`, `docs/usage.md`, `docs/architecture.md`,
  `docs/adr/00NN-…`, `docs/adr/README.md`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv
  config::`: the new file's name (`config.toml`, `clvrc`, `a.b.toml`), and the config's own lines
  (imported values and the default `import` left out). `cargo test -j 2 --test it
  generate_config`:
  - A config with options (one at its default), keys (one unbound), an `import` line with an option
    below it, `autosave-to`, `approve-tools` and a `[tool.<Name>]` table: merged into
    `config.new.toml`, the config byte for byte as it was. With the same files beside it, the new
    file prints the same `--print-config` as the config.
  - The template that it wrote, and that template with a value set: nothing written, the config's
    path printed.
  - The autosave file's value, and `--theme dark` on the command line: not written.
  - A wrong config, a bad table and an unwritable directory: nothing written, the reason said. A
    new file there with other text: refused, and left as it was. Run twice: the second writes
    nothing.
  - A link: the new file beside the link, the file that it leads to as it was.
  - A config at `0600`: a new file at `0600`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: the `config::` tests of the examples, the
  new file's name and the config's own lines; `convert_print_config_writes_the_converters`; and the
  `generate_config` tests that the second task names.
- [ ] Manual: take a config written by `--generate-config`. Set two options and a key, add a
  `[tool.man]` table, and delete an option's help lines and the `# [tool.D2]` example. Run
  `clv --generate-config`: the config is as it was, and `config.new.toml` has the two options,
  the key and the table set, and the help and `# [tool.D2]` back. `clv --print-config` and
  `clv --config ~/.config/clv/config.new.toml --print-config` print the same. Run it again: it
  writes nothing, and prints the path of `config.new.toml`.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)), and the ADR
  is written.

## The first draft's design: over the config, with a copy (2026-11-26)

The first draft's answer to the 🔴 question, kept whole for the owner to choose. Where this
section and "Where it writes" disagree, the answer to the question says which holds.

The first draft's example:

```
$ clv --generate-config
clv: kept the old config as ~/.config/clv/config-2026-11-26T14-03-22Z.toml
/Users/me/.config/clv/config.toml
```

The reader's values and keys carry over. The reader's own comments and layout don't: the copy
keeps them. clv never asks, since nothing is lost.

**Its requirements:**

- **The copy.** Before it writes, clv writes the old config's bytes, as it read them, to
  `config-<time>.toml` beside it: the config's name without `.toml`, then the time in UTC as
  `YYYY-MM-DDTHH-MM-SSZ` (no `:`, which some file systems refuse), then `.toml`. It writes the copy
  with `create_new`. When that name is there, clv adds `-2`, `-3` and so on, up to 100, then
  refuses. The copy sorts beside the config, and an editor still reads it as TOML.
- **The write.** clv writes the merged config to a new file in the same directory and renames it
  over the config, so that the config is the old one or the new one, never half of one. The new
  config gets the old one's permissions (a config kept at `0600` stays so). When the write fails,
  clv removes the new file, leaves the config as it was, and says where the copy is.
- clv prints the path of the copy on stderr and the path of the config on stdout, whole, as today.
  Both go through `printable`.
- **A link.** When the config is a symbolic link (into a dotfiles repository, or the Nix store
  under home-manager), clv refuses and changes nothing. A rename would put a file in the place of
  the link. The message says to run `clv --print-config > FILE` instead, which writes the same
  text plus what the command line and the imports set. (Review, 2026-12-18: that output pins the
  autosave file's values in the config, `font = 120  # from config-autosave.toml; …`, so the
  message would need another command.)
- The rule "clv never writes over a config" becomes "clv writes a config only when the reader runs
  `--generate-config`, and keeps the old one as a copy". Usage, the architecture and
  `config::generate`'s comment say so. (Review: so does ADR-0046, whose rule this changes, and
  the template's first line.)

**Its approach:**

- `src/view/config.rs`: `config::generate` takes the place, the old bytes and the text. It refuses
  a link (`symlink_metadata`), writes the copy, writes the new file with `create_new`, sets its
  permissions, and renames it. The time in UTC comes from `SystemTime`, with a small function from
  days to a date: no dependency. A unit test checks it against known dates (the epoch, 2000-02-29,
  2026-11-26).
- A temporary file beside the config and a rename: Spec-0017's autosave file, now
  `autosave::write` in `src/view/autosave.rs`.
- Decided there: clv rewrites the config only when the reader runs `--generate-config`, and keeps
  the old one as a copy, byte for byte. The ADR records the alternatives: refuse, as today; write
  `config.toml.new` beside the config for the reader to merge, as pacman's `.pacnew` does; edit the
  config in place and keep its comments, with `toml_edit`; ask before the write.
- Decided there: the time in the copy's name is UTC, since local time needs a dependency or
  `unsafe`, which `unsafe_code = "forbid"` refuses. The `Z` says so.

**Its task's checks**, beyond those of the second task above: the date from a time, the copy's
name and its `-2` (`config::`); the copy byte for byte the old file; a link refused; a config at
`0600` staying `0600`.

**Its open questions:**

- 🟡 **The copy's name** — the owner suggested the time as a prefix. This spec puts it after the
  name (`config-2026-11-26T14-03-22Z.toml`), so that the copy sorts beside the config and keeps
  `.toml`. Confirm.
- 🟡 **UTC in the name** — a reader in UTC−8 sees a copy named for a time that is not their clock's.

**Its out of scope:** copies cleaned up. Each run that changes the config leaves one; the reader
deletes them. A prompt before the write (still out of scope above).

## Changelog

- 2026-11-26 — Draft (spec-new-auto, for review).
- 2026-12-18 — Reconciled with 0.8.0 (tables, presets, `approve-tools`); a task for the template's
  examples beside a config's tables; rewritten for a merged config beside the config, a 🔴 for the
  owner, the first draft's copy moved whole after Done; title shortened (spec-update).
