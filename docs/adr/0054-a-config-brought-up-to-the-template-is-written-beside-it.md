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
- **The new file is there whole, or not at all.** clv writes it to a hidden file beside it, then
  gives that file the new file's name with a hard link. The link fails where something is there.
- **The new file opens to no one that the config does not.** It gets the config's mode with read
  and write for its owner, and the config's group. Where clv can't give it that group, only its
  owner can read it.

## Evidence

No measurement: a choice of where a file goes. The tests check what it rests on:

- `cargo test -j 2 --test it generate_config`: the merge beside the config, the config byte for
  byte as it was, and the new file read back to the same `--print-config`. Also a link, the
  config's permissions, and what is written nothing for or refused.
- `cargo test -j 2 --bin clv config::`: the new file's name, the config's own lines, the hidden
  file and the link, and the access when clv can't give the config's group.
- A review on 2026-12-19 saw both failures that the last two rules answer, on macOS 26 with the
  first build of the merge. `(ulimit -f 1; exec clv --generate-config)` was killed by `SIGXFSZ` and
  left a `config.new.toml` of 1 KiB, which the next run refused as a merge in progress. A config at
  `0640` in the group `admin` gave a new file at `0640` in `staff`, its directory's group.
  `generate_config_cut_short_leaves_nothing_at_the_new_files_name` and the group's lines of
  `generate_config_writes_beside_the_config_a_link_too_with_its_permissions` check them.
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
- **The new file written in place, with `create_new`**, the first build. A write cut short by a
  signal leaves part of the file at its name (Evidence).
- **A rename to give the hidden file its name.** `rename` writes over a file that is there. A rename
  that refuses one (`renameat2` with `RENAME_NOREPLACE` on Linux, `renamex_np` on macOS) is not in
  `std`. Through `libc` it needs `unsafe`, which clv forbids. `rustix` offers it without `unsafe`,
  but as a new direct dependency, which is the owner's decision. A hard link fails where something
  is there, in `std::fs::hard_link`. It does fail on a file system without hard links, such as FAT
  on Linux: clv then writes nothing, and says that the file system refused a hard link.
- **The umask, as for any new file.** The config's own mode says who may read the reader's settings.
  The new file is to take the config's place, so it takes that mode, and no more.
- **A notice when clv runs** that the config is older than this release's options. clv would need
  the release that wrote the config: a version number, or a scan of each run's config that would
  nag a reader whose short config is short by choice.

## Consequences

- **Positive:** the config stays as the reader wrote it, a link and a read-only file included. The
  reader sees each new line in a diff, and keeps their comments.
- **Accepted:** the reader moves the new file with one more command. The merged config has none of
  the reader's comments, blank lines or order.
- **Accepted, the limits of "opens to no one that the config does not":** a review on 2026-12-19
  raised three, and the lead kept clv as it is.
  - An inheritable ACL of the directory reaches the new file, on macOS. That ACL is the policy of
    the directory's owner, and every program that writes there gets it. To take it away would undo
    the reader's choice, and would need a new dependency or calls to the platform.
  - Another writer who swaps the staging file or the links in the config's directory while clv
    writes. Such a writer can already write over the config itself: that is outside what clv
    defends against.
  - clv reads the config's mode by its path, apart from its text. The two differ only where the
    reader's editor replaces the config within milliseconds, and then the file gets the mode that
    the reader just chose.
- **Accepted, a limit of the refusal of a file that the config imports:** clv compares the name of
  an import that is not there with the new file's in any case, for APFS (`config::names`). It does
  not compare two Unicode spellings of one name. With `café.toml` as the config,
  `import = ["cafe\u0301.new.toml"]` (an `é` written as `e` and an accent) names the new file on
  APFS, and clv writes it. A review on 2026-12-19 raised it, and the lead kept clv as it is. Only a
  config that imports a file that it does not have, under another spelling of the new file's own
  name, meets it. The check would need Unicode normalization, a new dependency, for a refusal that
  is a cheap extra.
- **Follow-ups:**
  - A release that renames an option of the config can have the merge write the new name, where
    today it refuses the old one.
  - A file system without hard links: a rename that refuses a file there, through `rustix`, would
    write the new file there too, if the owner takes the dependency.
- **Revisit when:** a version number comes into the config, or readers ask for the merge to keep
  their comments.
