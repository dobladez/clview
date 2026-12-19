# ADR-0054: A config brought up to the template is written beside it, never over it

- **Status:** Accepted
- **Date:** 2026-12-19

## Context

`clv --generate-config` writes a template of every option, external tool and key, commented out.
Each setting has its help lines above it. Until this change, clv refused when a config was there.
So a reader who wrote a config with one release never saw the options, commands and external tools
that later releases added. To see them, the reader generated a template elsewhere and copied
their own lines into it by hand.
[Spec-0018](../specs/0018-bring-a-config-up-to-the-template.md) has clv do that merge.

The forces:

- The config is the reader's file. It is often a link into a dotfiles repository, or into the Nix
  store, where it is read-only. The reader keeps comments in it and an order of their own.
  [ADR-0046](0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md) decided
  that clv never edits it, and the template's first line says so.
- clv can write a config as text already: `config::written`, which `--print-config` uses. That
  text reads back to the same options, keys and tables, but it has none of the reader's comments.
- The project's rules: Rust only, no `unsafe`, and no new dependency without the owner's word.

## Decision

- **`--generate-config` writes the merged config beside the config**, as `config.new.toml`: the
  config's name with `.new` before its extension. clv never writes over the config, and never
  follows a link to write. The reader compares the two files and moves the new one over the old.
- **The merged config is this build's template with the config's own lines set**: its options,
  keys and tables, and its `import` and `autosave-to` lines as it writes them. The command line and
  the files that the config imports stay out.
- **`--generate-config` stays the verb.** Where no config is, it writes the template, as before.
- **clv reads the config as a run does, and refuses what a run refuses.** So a build without some
  backends never writes a merged config that lost the reader's lines.
- **clv writes nothing when nothing would change**: the config is the template already, or the new
  file is there with the same text. A new file there with other text is refused, since it can be
  the reader's merge in progress.

## Evidence

No measurement: a choice of where a file goes. The tests check what it rests on:

- `cargo test -j 2 --test it generate_config`: the merge beside the config, the config byte for
  byte as it was, and the new file read back to the same `--print-config`. Also a link, the
  config's permissions, and what is written nothing for or refused.
- `cargo test -j 2 --bin clv config::`: the new file's name, and the config's own lines.
- `Cargo.lock` holds toml_edit 0.25.17 already, through proc-macro-crate (`cargo tree -i
  toml_edit`), so a format-preserving edit would have added no crate. It was rejected for what it
  is, not for its cost (below).

## Alternatives considered

- **Refuse, as before.** The reader merges by hand, and never learns that there is anything to
  merge.
- **Over the config, with a copy** (`config-<time>.toml` beside it, then a rename over the
  config): the first draft of Spec-0018. One command does it all, and the copy keeps the old file
  byte for byte. But the config loses the reader's comments and order at once, and the reader
  copies them back from the copy. A link would be replaced by a file, so clv would refuse one. The
  copy's name needs a date in UTC, since local time needs a dependency or `unsafe`, and copies
  pile up. It also undoes ADR-0046's rule.
- **Stdout alone.** The least code. But `clv … > ~/.config/clv/config.toml` empties the config
  before clv reads it, and the reader loses it.
- **Edit the config in place with `toml_edit`**, which keeps comments. Every example in the template
  is a comment, and toml_edit keeps a comment as opaque text beside a key. So to put a new
  option's help among the reader's comments is text surgery, with toml_edit or without it. ADR-0046's
  reasons hold too: a link, a read-only file, and a diff that surprises the reader.
- **A new verb** (`--upgrade-config`). `--generate-config` refused in exactly this case, and its
  promise still holds: it never writes over a config. A new verb would leave it refusing there,
  with a message that names the other verb.
- **`config.toml.new`**, as pacman's `.pacnew`. An editor would not read it as TOML.
- **A notice when clv runs** that the config is older than this release's options. clv would need
  the release that wrote the config: a version number, or a scan of each run's config that would
  nag a reader whose short config is short by choice.

## Consequences

- **Positive:** the config stays as the reader wrote it, a link and a read-only file included. The
  reader sees each new line in a diff, and keeps their comments.
- **Accepted:** the reader moves the new file with one more command. The merged config has none of
  the reader's comments, blank lines or order.
- **Follow-ups:** a release that renames an option of the config can have the merge write the new
  name, where today it refuses the old one.
- **Revisit when:** a version number comes into the config, or readers ask for the merge to keep
  their comments.
