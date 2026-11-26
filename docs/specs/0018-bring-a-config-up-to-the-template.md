# Spec-0018: Bring an existing config up to this release's template, and keep a copy of it

- **Status:** Draft
- **Date:** 2026-11-26
- **Related:** [Spec-0015](0015-read-options-and-keys-from-a-config-file.md), which made
  `--generate-config` and `--print-config`; [Spec-0017](0017-save-pager-settings-to-an-autosave-file.md),
  whose `import` and `autosave-to` lines this keeps in place, and which comes first;
  [ADR-0043](../adr/0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md) (the config
  in TOML); [The config file](../usage.md#the-config-file) in the manual and
  [The config](../architecture.md#the-config-configrs) in the architecture. It delivers none of
  README's Plans.

## Summary

`clv --generate-config` writes a template of every option and key, commented out, and refuses
when a config is there. A reader who wrote a config with one release never sees the options and
help that later releases add, unless they generate a template elsewhere and copy their lines into
it by hand. This spec makes `--generate-config` do that for them. When a config is there, clv
keeps a copy of it beside it, then writes this release's template with the reader's options and
keys set in it, as `--print-config` writes a config in effect:

```
$ clv --generate-config
clv: kept the old config as ~/.config/clv/config-2026-11-26T14-03-22Z.toml
/Users/me/.config/clv/config.toml
```

The reader's values and keys carry over. The reader's own comments and layout don't: the copy
keeps them. clv never asks, since nothing is lost.

## Requirements

- When no config is there, `--generate-config` writes the template, as today.
- When a config is there, `--generate-config` reads it as a run does. When the config is wrong, clv
  refuses with the config's own message (file, line, why) and changes nothing.
- clv writes the **merged config**: the template of this build, with each option and each key that
  the config sets written set, as `--print-config` writes them. These come from the config alone:
  - not the command line (`clv --theme dark --generate-config` does not write `theme`)
  - not the files that the config imports: the autosave file's values stay in the autosave file
  - the `import` and `autosave-to` lines as the config has them, and an option that the config
    sets below `import` stays below it ([Spec-0017](0017-save-pager-settings-to-an-autosave-file.md))
  - an option set to its default (`theme = "auto"`) stays set, since the reader may have written it
    to pin it
- The merged config reads back to the same options, keymaps and lines as the old config. A test
  checks it.
- When the merged config is the same text as the config, clv changes nothing, and says that the
  config is already this release's template.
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
  text plus what the command line and the imports set.
- `--config FILE --generate-config` does the same to `FILE`. `--no-config --generate-config` works
  on the reader's own config, as it does today, and merges it if it is there: `--no-config` says
  which config a run reads, and this run writes one.
- The rule "clv never writes over a config" becomes "clv writes a config only when the reader runs
  `--generate-config`, and keeps the old one as a copy". Usage, the architecture and
  `config::generate`'s comment say so.

## Out of scope

- **The reader's comments and layout kept** (`toml_edit`, a new dependency). The template's
  comments change with each release, and a reader's comments would have to be placed among them.
  The copy keeps them.
- **A version number** in the config ([Spec-0017](0017-save-pager-settings-to-an-autosave-file.md)'s
  Decided says why not yet).
- **A config that a release refuses brought up to date**, such as an old name (`zoom = 2`) written
  as its new one (`per-row = 2`). clv refuses such a config today. To merge it, the reader fixes
  the line that the message names.
- **Copies cleaned up.** Each run that changes the config leaves one; the reader deletes them.
- **A prompt** before the write.

## Approach

**Files:**

- `src/view/mod.rs`: `generate` reads the config (`Config::read`, `configured` on an empty
  `Parsed`, `Keymaps::bound`) when one is there, and calls `config::written` with the config's
  options alone, imports left out. `view` handles `--generate-config` before it reads the config
  today: it now reads it first, for this alone.
- `src/view/config.rs`: `config::generate` takes the place, the old bytes and the text. It refuses
  a link (`symlink_metadata`), writes the copy, writes the new file with `create_new`, sets its
  permissions, and renames it. The time in UTC comes from `SystemTime`, with a small function from
  days to a date: no dependency. A unit test checks it against known dates (the epoch, 2000-02-29,
  2026-11-26).
- `tests/it/view.rs`: beside `generate_config_writes_the_template_once_and_print_config_prints_it`,
  which now checks the merge where it checked the refusal.
- `docs/usage.md` (A config to start from), `docs/architecture.md` (The config), `CHANGELOG.md`,
  and an ADR.

**Patterns to follow:**

- The config in effect written as a config: `config::written`, `view::print_config`, and the test
  `the_config_in_effect_is_written_as_a_config_that_reads_back_as_itself`.
- A temporary file beside the config and a rename: Spec-0017's autosave file
  (`src/view/autosave.rs`, once it is there).

**Decided:**

- clv rewrites the config only when the reader runs `--generate-config`, and keeps the old one as
  a copy, byte for byte. The ADR records the alternatives: refuse, as today; write
  `config.toml.new` beside the config for the reader to merge, as pacman's `.pacnew` does; edit
  the config in place and keep its comments, with `toml_edit`; ask before the write.
- The time in the copy's name is UTC, since local time needs a dependency or `unsafe`, which
  `unsafe_code = "forbid"` refuses. The `Z` says so.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **The copy's name** — the owner suggested the time as a prefix. This spec puts it after the
  name (`config-2026-11-26T14-03-22Z.toml`), so that the copy sorts beside the config and keeps
  `.toml`. Confirm.
- 🟡 **UTC in the name** — a reader in UTC−8 sees a copy named for a time that is not their clock's.
- 🟡 **A build without some backends** — it refuses a config with a name that it does not know
  (`width`), so it never merges such a config, and the config loses nothing. The reader runs
  `--generate-config` with the full build.

## Tasks

- [ ] **The merge** — `--generate-config` over a config: read it, refuse a wrong one or a link,
  the copy, the write and rename with the old permissions, nothing written when it is already the
  template, usage, architecture, the changelog and the ADR. *Files:* `src/view/mod.rs`,
  `src/view/config.rs`, `tests/it/view.rs`, `docs/usage.md`, `docs/architecture.md`,
  `docs/adr/00NN-…`, `docs/adr/README.md`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv
  config::` (the date from a time, the copy's name and its `-2`), `cargo test -j 2 --test it
  generate_config`: a config with options, keys, an `import` line and an option below it merged
  into the template and read back the same; the copy byte for byte the old file; a second run
  changing nothing and writing no copy; a wrong config, a link and an unwritable directory changing
  nothing; `--theme dark --generate-config` not writing `theme`; a config at `0600` staying `0600`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: the `config::` tests of the copy's name
  and the date, and the `generate_config` tests that the task names.
- [ ] Manual: take a config written by `--generate-config`, set two options and a key, and delete
  an option's help lines from it. Run `clv --generate-config`: the copy is the old file, the config
  has the two options and the key set and the help back, and `clv --print-config` prints the same
  before and after.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)), and the ADR
  is written.

## Changelog

- 2026-11-26 — Draft (spec-new-auto, for review).
