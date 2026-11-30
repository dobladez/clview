# ADR-0046: The place of `import` sets which wins, and clv never edits the config

- **Status:** Accepted
- **Date:** 2026-11-29

## Context

A reader changes settings in the pager: the theme with `D`, a width with `]`, a list's zoom. When
clv quits, all of it is lost. [Spec-0017](../specs/0017-save-pager-settings-to-an-autosave-file.md)
lets clv keep those changes from one run to the next.

The config is the reader's file
([ADR-0043](0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md)). It is often a
link into a dotfiles repository, or read-only, as Nix's home-manager makes it. A reader writes
comments in it and keeps it in an order of their own. So clv must keep its saved values somewhere
that the reader can see and turn off. For each option, the reader must be able to choose whether
a saved value or the config wins.

## Decision

- **clv never edits the config.** It writes `--generate-config` once, and its own autosave file,
  which it rewrites when the pager quits. The config names that file in two visible lines. This is
  how kitty's themes kitten writes `current-theme.conf` beside the line in `kitty.conf` that includes
  it. clv writes over the file only when its first line says that clv wrote it.
- **`import` reads files at its place.** `import = ["config-autosave.toml"]` is a line of the config's
  top level. clv reads each file at the place of that line, in the order of the array. An option above
  the line gives way to the same option in a file, and an option below the line wins over it. Of two
  files, the later wins. The command line wins over all of them. This is git's `[include]`: the
  place decides. TOML gives its keys no order, so clv reads the top level in the order of the file,
  by where each key is, as it already did. This extends ADR-0043, whose top-level keys were only the
  names of the catalogs.
- **An imported file holds options only.** clv refuses `import`, `autosave-to` and any table in an
  imported file. So an import never leads to another, and there is no cycle to look for. A file that
  is not there sets nothing, since the autosave file is not there before the first save.
- **A flag set to `false` turns it off.** It wins over a `true` read before it, and gives way to a
  value read after it, as any option does. One file cannot set a key twice, so a config without an
  import means what it meant before. `pager` and `no-pager` stay one option: of the two, the one read
  later wins, and one file that sets both to `true` is refused.
- **`--print-config` prints two groups**, above and below the `import` line. Below it go the values
  typed on the command line and the values of the config below the line, so that the files imported
  don't win over them when the output is read back. A value from an imported file has a comment that
  names the file and what the config gives without it.

## Evidence

No measurement: a choice of how the files relate. The tests check what it rests on:

- `cargo test -j 2 --bin clv config::`: the place of `import` above and below an option, two
  imports, a missing one, an imported file's errors with its file and line, `pager` with `no-pager`
  across two files, and a flag set to `false` in an import.
- `cargo test -j 2 --test it config_import`: `--print-config` read back with the same files beside
  it, with a value typed, a value pinned below `import`, a value imported, `import = []`, a count
  and a tile width in both orders, and a width that yields to a typed count while an import sets one.

## Alternatives considered

- **Edit the config in place**, with `toml_edit`, which keeps comments. A config can be a link into a
  dotfiles repository, or read-only. A program that rewrites the reader's file also surprises the
  reader in a diff.
- **An explicit save**, a key that writes the settings. Then clv might as well edit the config, and
  a reader who forgets the key loses the changes.
- **The autosave file in `$XDG_STATE_HOME`**, read with no line in the config. It is hidden: a reader
  who edits the config and sees no change has nowhere to look.
- **Imports always give way** to the file that imports them, as in Alacritty, or **always win**, as
  Ghostty's `config-file` does. Emacs's `custom-file` and Firefox's `user.js` over `prefs.js` each fix
  one order too. A fixed order chooses for every option at once. A place lets the reader choose for
  each option: above the line to let the saved value win, below it to pin it.
- **A missing `import` line meaning no import.** A config written before this release would then
  never save, and clv could not tell such a config from one whose reader removed the lines. So a line
  that the config leaves out has its default, as an option has.
- **A version number at the top of the config**, for a later release to check. Nothing needs it
  yet. It can come in the release that first needs one, with no version meaning the oldest, as
  Cargo's `edition` does.

## Consequences

- **Positive:** the reader's config stays as they wrote it. Each option can be left to the saved
  value or pinned.
- **Accepted:** a later edit of the config wins only for an option below the `import` line.
  `--print-config`'s comment shows where each value comes from. The top level of a config has an
  order, which TOML itself does not give.
- **Follow-ups:** the autosave file itself, and the defaults of the two lines, are Spec-0017's later
  tasks.
- **Revisit when:** a reader needs an import within an imported file, or keys in one.
