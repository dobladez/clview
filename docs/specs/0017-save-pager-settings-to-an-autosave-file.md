# Spec-0017: Save the settings changed in the pager to a file that the config imports

- **Status:** Done
- **Date:** 2026-11-26
- **Related:** [Spec-0015](0015-read-options-and-keys-from-a-config-file.md), which this builds
  on, and which left out "Settings saved from the pager" and includes;
  [ADR-0043](../adr/0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md) (the config
  in TOML, flat); [ADR-0024](../adr/0024-pages-to-a-row-of-markdown-and-html-are-columns-and-the-last-key-wins.md)
  (a count to a row against a width); [ADR-0010](../adr/0010-a-filtered-list-keeps-the-whole-lists-tile-size.md)
  (a filtered list keeps the whole list's tile size);
  [The config file](../usage.md#the-config-file) and [Several files](../usage.md#several-files) in
  the manual; [The config](../architecture.md#the-config-configrs) and
  [Zoom and the grid](../architecture.md#zoom-and-the-grid-fitrs-pagerrs) in the architecture; the
  backlog's [A config file](../backlog.md#a-config-file), whose bullet "Settings saved from the
  pager" this delivers. It delivers none of README's Plans.

## Summary

A reader turns the theme with `D`, sets a width with `]`, or makes a list's tiles bigger. When clv
quits, all of it is lost. This spec lets clv keep those changes, and never edits the config to do
it. Two new lines in the config say where the changes go:

```toml
width = 72                                # above the import: the saved value wins over it
import = ["config-autosave.toml"]         # read here, as if its lines were written here
autosave-to = "config-autosave.toml"      # clv writes here when the pager quits
theme = "dark"                            # below the import: it always wins
```

`import` reads other config files at its place in the file: an option above it gives way to the
imported files, and an option below it wins over them. `autosave-to` names the file that clv
rewrites when the pager quits. clv writes into it only the settings that the reader changed in
the pager, and only where they differ from what the config gives.

Each of the two lines has a default, as every option has one: a config that leaves them out, or
no config at all, saves to `config-autosave.toml` beside the config and reads it after the config's
last option. So every reader keeps their settings, a config written before this release too.
`autosave-to = false` turns it off. The template shows both lines commented out, with their
defaults, as it shows every option, and `--print-config` shows them in effect.

A list's tiles get a size that holds across windows. The new option `tile-width` gives a list's
tiles a width in columns: a wider window shows more tiles to a row, up to 8, not bigger ones. clv
saves a list's zoom as a `tile-width`, so a list in a bigger window next time shows more columns.

## Requirements

### `import`

- `import` is a top-level key of the config. Its value is an array of paths, each a string:
  `import = ["config-autosave.toml"]`. clv refuses a value that is not an array of strings, and
  more than 16 paths.
- When the config has no `import` line, clv reads the file that `autosave-to` names, after the
  config's last option: `import = ["config-autosave.toml"]` by default, `import = []` when
  `autosave-to = false`. So the saved values win over every option of such a config. To pin an
  option, a reader writes the `import` line and puts the option below it.
- A relative path is relative to the directory of the config that names it, as clv opened it: the
  reader's own config, or the file of `--config FILE`. When the config is a link, that is the
  link's directory. clv does not expand `~` or variables.
- clv reads each file at the place of the `import` line, in the order of the array. An option
  that the files set is read as if it were written there. So these rules hold:
  - An option of the config above the line gives way to the same option in an imported file.
  - An option of the config below the line wins over it.
  - Of two imported files, the later one wins.
  - The command line wins over all of them, as it wins over the config today.
- An imported file that is not there is no error, and clv says nothing: `config-autosave.toml`
  is not there before the first save.
- clv reads an imported file as it reads a config: at most 1 MiB, a regular file only, the same
  parser, and the same messages with the file and the line (`~/.config/clv/extra.toml:2: width:
  expected window or 20–200, got 300`). Every message about an option names the file that set it,
  the refusal of `pager` with `no-pager` too.
- An imported file holds options only. clv refuses `import`, `autosave-to` and a table (`[keys]`)
  in an imported file, whatever its value (`import = []` too), and names the file and the line.
  So an import never leads to another, and there is no cycle to look for.
- An error in an imported file stops clv, as an error in the config does. The one exception is
  the file that `autosave-to` names ([`autosave-to`](#autosave-to)).

### A flag set to `false`

- In the config and the files that it imports, a flag set to `false` turns the flag off. It wins
  over a `true` read before it, and gives way to a value read after it, by the same order as any
  other option. So an autosave file's `auto-reload = false` turns off an `auto-reload = true` above
  the `import` line.
- Today a flag set to `false` is a flag that is not given. One file cannot set a key twice, so a
  config with no import means what it meant before: `false` is the default of every flag, `off`.
- The command line still has no opposite of a flag (`--no-recurse`): that stays in the backlog. A
  flag typed on the command line wins over a `false` in the config, as it wins over any value there.
- `pager` and `no-pager` stay one option. Of the two, the value read later wins. clv still refuses
  both set to `true` in one file.

### `autosave-to`

- `autosave-to` is a top-level key of the config. Its value is one path, a string, relative to the
  directory of the config as `import`'s are, or `false`, which saves nothing. clv refuses `true`.
- When the config has no `autosave-to` line, it is `autosave-to = "config-autosave.toml"`.
- clv refuses, and stops with the file and the line, an `autosave-to` that names the config
  itself, or a file that the config imports other than the autosave file. Two paths name the same
  file when they have the same device and inode; a file that is not there yet is compared by its
  path, made absolute.
- clv writes the file only when it is not there, or when its first line is clv's own comment
  (below). A file there without that comment is the reader's: clv does not write it, and says so on
  stderr at quit, with the path.
- When the pager quits with `quit` (`q`), `ctrl-c`, or `Esc` from the top level, clv writes the
  file. It does not write it when the pager stops on an error, such as a terminal that closed. It
  never writes it when clv prints without the pager. When nothing was saved in the run, clv does
  not touch the file, so a directory that clv cannot write gives no message at every quit. A line
  to drop or a broken file ([When the file is wrong](#when-the-file-is-wrong)) is not a reason to
  write it: clv cleans the file only in a run that saves something.

#### What clv saves

- **A setting** (`theme`, `width`, `font`, `margin`, `fences`, and any setting a backend declares
  later) that the reader set with that setting's own command in this run: `cycle-theme`,
  `increase-width`, a number and `]`, `+` and `-` on a document's font. clv saves the last value
  that such a command set and that held:
  - A count to a row that makes a document's width give way (`Nav::width_gives_way`) sets the
    width, as the last key wins: the reader sees it go. clv saves the width's default then, which
    holds once the count is laid out, as any width does: the line goes where the config gives
    `window`, and `width = "window"` is written over a config's number.
  - A value put back after a failed layout (`Pager::put_back`) did not hold. clv saves the value
    that the reader set before it, or nothing when there was none.
  - A setting whose effect is a new layout (`Effect::Relayout`: a width, a font, a margin) holds
    once its layout is done. When the reader quits before that (`72]` then `q`, or `q` while the
    document is laid out), the value has not held: clv saves the one that held before it, or
    nothing. A setting that only redraws (the theme) holds at once.
- **A list's zoom**, when a key changed it in this run ([`tile-width`](#tile-width)).
- **Auto-reload**, when the reader turned it with `toggle-auto-reload` (`R`) in this run:
  `auto-reload = true` or `auto-reload = false`, as it was at quit
  ([A flag set to `false`](#a-flag-set-to-false)). Its base is what the config gives, `false` when
  it sets nothing.

#### What clv writes

- For each such value, clv works out the **base**. The base is the value that the config gives,
  with its other imports and the defaults, but without the autosave file and without the command
  line. A setting whose base is `auto` (the theme) has the base that `auto` gave in this run. A
  list's zoom has the base that the config's `per-row` and `tile-width` give a list together.
  - When the value equals the base, clv removes the option from the file.
  - When it differs, clv writes it.
  - An option that clv did not save in this run stays in the file as it was.
- A value typed on the command line is saved only when the reader changed it in the pager. So
  `clv --theme dark` and `q` writes nothing.
- clv does not save an option that something read after the autosave file sets: the config below
  the `import` line, or a file later in the array. The saved value could never take effect.
- A `tile-width` that clv saves is 8 at least, the option's least.
- clv reads the file again just before it writes it, so that two `clv` processes keep each other's
  changes: the one that quits last wins on an option that both changed. Two processes that quit
  within the same few milliseconds, between one's read and its rename, can still lose the first
  one's changes. clv takes no lock for this: it is a viewer that a reader quits by hand, and a lock
  would need code to clean up a lock that a killed process left. clv keeps a line that it
  cannot read (a name that this build does not know, such as `fences` in a build without
  documents) as it is. It drops only the lines of the options that this run saves.
- clv writes a new file in the same directory, `.<name>-<pid>-<n>` with `create_new`, then renames
  it over the old one, and removes it when the write fails. It makes the directory when there is
  none.
- The file starts with a comment: clv writes it, and a reader edits `config.toml` instead. Each
  value is written as `--print-config` writes it (`config::value_written`). The options are in the
  order of the catalog.
- When clv cannot write the file, it says so on stderr after the pager quits, with the path, and
  exits with success.
- When the text to write is larger than a config may be (1 MiB, `config::MAX_SIZE`), clv does not
  write it, since the next run would refuse it. It leaves the old file and says so. Only lines kept
  from a file that something else wrote can make it that large.

#### When the file is wrong

- clv reads the autosave file one option at a time. An option that it cannot read (a name that
  this build does not know, a bad value) is left out, with a warning on stderr when clv starts that
  names the file and the line. clv uses the other options. clv wrote the file, so it never stops
  the reader. A config written by a full build and read by a build without some backends meets
  this case ([The config file](../usage.md#the-config-file) says such a name stops the config).
- `import`, `autosave-to` or a table in the autosave file, whatever its value (`import = []`
  too), is refused as in any imported file, but as a warning: clv leaves it out and reads the rest.
  At quit, clv drops it from the file, since no build takes it there. clv keeps only a line whose
  name some other build may know.
- A file that is not TOML is left out whole, with a warning. At quit, clv writes it again from
  this run's changes alone, when its first line is clv's comment. The warning says so.

#### Other cases

- When the config sets `autosave-to` and does not import that file, clv still writes it.
  `--print-config` says on stderr that the file is saved and not read.
- **No config at all** has the defaults of both lines, as an empty config has. clv saves to
  `config-autosave.toml` in the directory where it looks for the config (`$XDG_CONFIG_HOME/clv/`,
  or `~/.config/clv/`), and makes the directory. With no `HOME` and no `XDG_CONFIG_HOME`, there is
  no such place, and clv saves nothing.
- **A config written before this release** has neither line, so it saves after the upgrade. The
  changelog says so, and says that `autosave-to = false` turns it off.
- `--no-config` reads no config, so it imports nothing and saves nothing. `--config FILE` goes by
  what that file says, with the same defaults. `clv --worker` reads neither.

### `--print-config`

- `--print-config` prints the options in effect, the imported files' values merged in.
- It prints `import` and `autosave-to` among the options, and the options in two groups, the
  group above `import` and the group below it:
  - An option goes above `import` when its value in effect came from the config above the line or
    from an imported file. It goes below `import` when its value came from the command line or
    from the config below the line. So the command line's value is not lost to an import when the
    output is read back.
  - `import` is set when the config sets it, `import = []` too, and when the default imports a
    file: an option printed below it must have a line to be below. It is commented out only when
    the config leaves it out and nothing is imported (`--no-config`, or `autosave-to = false`
    alone), so that the output read back imports nothing too.
  - `autosave-to` is set as the config has it, or commented out with its default.
  - Within a group, the options are in the order of the catalog, as today. The one exception is
    `per-row` and `tile-width` in one group: the one that wins in a list is printed after the
    other, so that it wins again when the output is read back. That holds for the pair typed on
    the command line too, where `tile-width` wins.
- A value that an imported file sets has a comment after it, which names the file and what the
  config gives without it: `theme = "dark"  # from config-autosave.toml; config.toml gives
  "auto"`. The text goes through `printable`, which also keeps a newline out of the comment.
- A flag that an imported file turns off is printed set, not commented out:
  `auto-reload = false  # from config-autosave.toml; config.toml gives true`. A flag that nothing
  sets is still `# auto-reload = false`.
- A width that yields to a typed count is printed as not set today (`# width = "window"`). When an
  imported file sets a width of a number, that line would let the import's width back in, and a
  width from a config wins over a count from a config on a document. So clv prints
  `width = "window"` below `import` there: `window` gives way to a count, and below the line it
  wins over the import's width.
- What it prints reads back to the same options in effect, with the same files beside it. A test
  checks this with a value typed, a value pinned below `import`, a value from an imported file, the
  default import, `import = []`, `per-row` and `tile-width` in both orders, and a width that
  yields to a typed count while an import sets one.

### The template

- `--generate-config` writes `# autosave-to = "config-autosave.toml"` and
  `# import = ["config-autosave.toml"]`, commented out with their defaults as every option is, as
  the last lines of the options, just before the banner of the keys. The template still sets
  nothing, so it keeps its rule, and `view::wrong_template` needs no exception.
- Help lines above the two say what each does, that `autosave-to = false` turns the saving off,
  and that an option written below the `import` line wins over the saved values.
- `clv --no-config --print-config` still prints the template.

### `tile-width`

- The new option `--tile-width` (`tile-width` in the config) takes `auto` or a number of columns,
  8 to 65535, the most columns that a terminal can say it has. It sets the width of a list's
  tiles. It has no effect on a file's pages.
- With a number, the list shows as many tiles to a row as fit at that width or more each, at least
  one, and at most 8 (`fit::MAX_PER_ROW`). clv works the count out again at every draw, so after a
  resize the tiles keep their size and the count changes. `auto` is the list's layout of today: up
  to four to a row until the reader zooms.
- At one window size, a tile width that clv saved gives back the count that the reader saw. A
  property test checks it for every count that a window takes
  ([Decided](#approach)).
- `per-row` and `tile-width` both set a list's tiles:
  - Both on the command line: `tile-width` wins in a list, with a warning, as a width wins over a
    count ([ADR-0024](../adr/0024-pages-to-a-row-of-markdown-and-html-are-columns-and-the-last-key-wins.md)):
    the command line has no order to go by. `--per-row` still sets a file's pages.
  - One on the command line: that one.
  - Both from the config and its imports: the one later in the order that clv reads them. So a
    saved `tile-width` wins over a `per-row` above the `import` line, and a `per-row` below the line
    pins a count.
  - `per-row` still sets a file's pages, whatever `tile-width` says.
- In a list, `+`, `-`, `,` and `.` change the count as they do today. From then on, that list keeps
  the width of the tiles drawn after the key: a resize keeps the width. A list gone into from it
  starts with that width, as it starts with the zoom today. A list that the reader goes back to
  keeps its own zoom, as today. `0.` goes back to `auto`.
- The list's zoom that the reader set last, in any list of the run, is the one that clv saves:
  `tile-width = N`, or `tile-width = "auto"` after `0.`. clv never saves `per-row`.
- Printing a list without the pager follows `tile-width` too, from the window's width.
- The status line says `N per row`, as today.

## Out of scope

- **A file's pages that keep their size after a resize.** A file's zoom stays a count, as today.
  An open question below asks whether a file's pages should follow a size for the rest of a run.
- **A file's zoom saved.** It belongs to that file, with the positions remembered for files opened
  before (README's Plans).
- **An opposite of each flag on the command line** (`--no-auto-reload`, `--no-recurse`). The
  config gets one (`false`), and the command line stays as it is: the backlog keeps it.
- **Keys in an imported file**, an import within an imported file, `~` and variables in a path,
  and an import that is optional by a mark (Ghostty's `?`): every imported file is optional.
- **Settings saved at once, or by a command.** clv saves when the pager quits, and only then.
- **clv edits the config.** It writes `--generate-config` once and the autosave file, never the
  config.
- **A value for each backend** of a shared setting
  ([ADR-0033](../adr/0033-backends-share-a-setting-by-declaring-its-name.md)).

## Approach

**Files:**

- `src/view/config.rs`: reads `import` and `autosave-to`. `Config::parse` takes them out of the
  top level before `config::option` sees them. `Config::read` loads each imported file with
  `load` and `parse`, and puts its `Set`s at the place of the `import` line. Each `Set` gets where
  it came from: the config above or below `import`, or an imported file, with its line. `Wrong`,
  `said` and `Config::wrong` name the file of the `Set`. The autosave file is read apart, an
  option at a time, so that its errors become warnings. `written` writes the two lines, the
  comments of `--print-config`, and the options that go below `import`. `Config::read` fills in
  the defaults of the two lines when the config leaves them out, or is not there (`Which::Own`
  and `Which::File`), so every config takes one path through the code; `Which::None` gives none.
- `src/view/autosave.rs` (new, in the core): a pure function from the file's text as read at quit,
  the bases and this run's values to the new text, keeping the lines it cannot read, for unit and
  property tests. Then the write: the temporary name, `create_new`, `fs::rename`. No file in the
  core writes this way today. `src/source/tar.rs` names its temporary files with the pid and a
  number: copy the pattern, since the core can't name that module.
- `src/args.rs`: `Parsed::configure` takes the config's options, imports merged, so that the one
  read later comes first among them, and `Parsed::value` keeps giving the first. The command line
  still comes before them all. A flag's entry says on or off: `config::given` no longer drops
  `false`, and `Parsed::has` gives the state of the first entry for the name.
- `src/view/mod.rs`: `TILE_WIDTH` in `OPTIONS`, `Settable::Yes`. `view` works out two zooms, one for
  a file's pages and one for a list, and hands the pager and `print_pages` the one that the top
  level needs (`shown.is_list()`). Today one `zoom` reaches `columns` and `first_rooms` before the
  file is opened: the file's zoom stays there. `view` reads the config, then the autosave file. It
  computes the bases (`starts` without the autosave file and without the command line, through
  `starting` with this run's background; the list's zoom from `per-row` and `tile-width`) and
  hands them to the autosave after `pager::run` returns `Ok`. `print_config` warns when the
  autosave file is not imported. `configured`'s refusal of `pager` with `no-pager` names the file
  of the `Set`.
- `src/view/pager.rs`: `Settings` keeps, for each setting, the last value that its own command set
  (`Nav::turn`, the zoom keys on a font), apart from `changed`, which is a flag for the redraw.
  `put_back` puts that record back with the value. `width_gives_way` records the default of each width it sets back. A cell shared by
  the levels, beside `Settings`, holds the list's zoom that a key set last. `Settings` marks
  `auto_reload` turned when `Pager::toggle_auto_reload` runs. `pager::run` returns all three with
  its `later`.
- `src/view/fit.rs`: a list's zoom gets a tile width (`Zoom::Tiles(u16)`, or a type of the list's
  own), and `fit::tiles` turns it into a count: the most `n` from 1 to `max_per_row(cols)` with
  `per_row_cols(cols, n)` at least the width, else 1. `step_per_row` and `per_row_key` in
  `pager.rs` set it in a list from the count drawn.
- `src/view/commands.rs`: the help lines of the list's zoom (`commands.rs`'s tile line), if they
  say a count.
- `tests/it/view.rs`, `tests/it/view_pager.rs`: the end-to-end tests, next to `config_…` and
  `comma_and_dot_set_pages_and_tiles_to_a_row`.
- `docs/usage.md` ([The config file](../usage.md#the-config-file), [Options](../usage.md#options),
  [Several files](../usage.md#several-files)), `docs/architecture.md` (the two sections above),
  `CHANGELOG.md`, two new ADRs, and the backlog's bullet taken out.

**Patterns to follow:**

- A config's errors with the file and the line: `config::said`, `Wrong::at`, and the test
  `what_is_wrong_with_a_config_says_its_line_and_why`.
- An option's value written back: `config::value_written`, `OptionSpec::key`.
- Two options that say one thing, typed and from the config: `view::widths`, and `configured`'s
  rule for `pager` and `no-pager`.
- The template's checks: `view::wrong_template` (it refuses a line that is neither help nor
  commented out, which the two lines keep to) and
  `source::tests::the_template_uncommented_is_no_config` (the two lines uncommented give their
  defaults, so the template uncommented is still no config).
- A test that drives the pager and checks what it leaves: `Session::finish` in
  `tests/it/view_pager.rs`, `config_home` in `tests/it/bin.rs`. A resize on a pseudo-terminal:
  `a_change_of_size_lays_the_document_out_again_once_the_window_has_held`.
- Every test runs `clv` with an empty `XDG_CONFIG_HOME` (`own_config` in `tests/it/bin.rs`, one
  directory for the whole binary), so no test reads or writes the reader's autosave file. With every
  config now saving by default, that shared directory would collect one test's settings for the
  next. So `own_config` writes a `config.toml` there that holds `autosave-to = false`, and
  `tests/docs.rs` does the same. A test of the autosave, and of no config at all, uses a home of
  its own (`config_home(test, text)`, or an empty directory).

**Decided:**

- clv never edits the config. The autosave file is clv's, named by two visible lines that a reader
  can remove, as kitty's themes kitten writes `current-theme.conf` beside the line in `kitty.conf`
  that includes it. clv writes over a file only when its first line says that clv wrote it.
- The place of `import` sets which wins, as git's `[include]` does. Alacritty's imports always
  give way to the file that imports them, and Ghostty's `config-file` always wins over it. A place
  lets the reader choose for each option. TOML gives its keys no order, so clv documents that it
  reads the config's top level in the order of the file, as it already does. This extends
  ADR-0043, whose top-level keys were only the catalogs' names.
- A line that the config leaves out has its default, as an option has: every reader saves, and a
  reader who does not want it writes `autosave-to = false`, a line they can see. Rejected: a
  missing line meaning off, which leaves a config written before this release never saving, and
  cannot tell such a config from one whose reader removed the lines. Rejected for now: a version
  number at the top of the config, for a later release to check and offer changes. A version can
  come in the release that first needs one, with no version meaning the oldest, as Cargo's
  `edition` does. Nothing needs it yet.
- clv saves at quit, and only what differs from the base: a setting saved and then set back is
  removed. A later edit of the config wins only for an option pinned below `import`;
  `--print-config`'s comment shows the others.
- The count from a tile width is "as many as fit at that width or more", not a rounding of the
  window's columns by the width. A rounding does not give back the count saved: at 81 columns,
  7 tiles are 9 columns wide, and 83 / 11 rounds to 8. The rule chosen gives back the count for
  every window from 1 to 65535 columns and every count that it takes (checked by a computation while this
  spec was written; the property test keeps it so).
- `tile-width` is a size in columns, as `width` is, and its named value `auto` lets a saved file
  say "the list's own layout" without `per-row`, which also sets a file's pages.
- Alternatives that the ADRs record: an explicit save (then clv might as well edit the config);
  edit the config in place with `toml_edit` (a config can be a link into a dotfiles repository,
  or read-only under Nix's home-manager); the autosave file in `$XDG_STATE_HOME`, read with no
  line in the config (hidden); the autosave file wins always, or never (Emacs's `custom-file`,
  Firefox's `user.js` over `prefs.js`); a mode option for how the count follows the window.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **A file's pages after a resize** — should a file's zoom also keep its size, not its count,
  for the rest of a run, with nothing saved? The owner leaned towards yes in the discussion. It
  changes what [Paging through a document](../usage.md#paging-through-a-document) says, so it is
  out of this spec until the owner decides.
- 🟡 **The theme's base on another terminal** — a theme set back to what `auto` gave on a dark
  terminal is removed from the file. On a light terminal next time, `auto` gives light paper. This
  is what `auto` means, but a reader may expect the theme they saw.
- 🟡 **A link at the autosave path** — the rename replaces a symbolic link with a file. A reader who
  keeps the autosave file in a dotfiles repository through a link loses the link. clv could write
  through the link instead.
- 🟡 **The last list zoom saved** — a zoom set in a list gone into is saved, though the reader went
  back to a list with another zoom before quitting. The rule is simple; the reader may expect the
  zoom on screen at quit.
- 🟡 **Two quits at once** — two `clv` processes that quit within milliseconds of each other can
  lose the first one's changes ([What clv writes](#what-clv-writes)). A lock would close it.

## Tasks

- [x] **`tile-width`** — the option, a list's zoom apart from a file's in `view`, `fit::tiles`
  from a width, a list's keys switching it to the width drawn, nested lists inheriting it, a
  resize keeping it, printing a list by it, and `tile-width` against `per-row`. Usage's Options
  and Several files, architecture's Zoom and the grid, the changelog, and an ADR: a list's tiles
  as a size, and the count from it. *Files:* `src/view/fit.rs`, `src/view/pager.rs`,
  `src/view/mod.rs`, `src/view/commands.rs`, `tests/it/view.rs`, `tests/it/view_pager.rs`,
  `docs/usage.md`, `docs/architecture.md`, `docs/adr/0045-…`, `docs/adr/README.md`,
  `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv fit::` (the property test that a width
  saved gives back its count, at every window from 1 to 4000 columns, and at windows drawn from the
  rest of `u16`), `cargo test -j 2 --test it
  tile_width` (a list resized keeps its tiles' width, on a pseudo-terminal through `stty`); manual:
  in kitty, `clv --tile-width 30` on a directory of pictures, widen the window: more tiles to a
  row, each as wide as before.
- [x] **`import`** — the directive read at its place, the imported files' errors with their file,
  refusals and missing files, a flag set to `false`, and `--print-config`'s placement and
  comments. Usage's The config
  file, architecture's The config, the changelog, and an ADR: the place of `import` sets which
  wins, the autosave file named by visible lines, clv never edits the config, with the
  alternatives. *Files:* `src/view/config.rs`, `src/args.rs`, `src/view/mod.rs`,
  `tests/it/view.rs`, `docs/usage.md`, `docs/architecture.md`, `docs/adr/0046-…`,
  `docs/adr/README.md`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv config::` (the place
  of `import` above and below an option, two imports, a missing one, a table refused with its file
  and line, `pager` with `no-pager` across two files, `auto-reload = false` in an import turning off
  a `true` above it and giving way to one below it, and `no_text_of_a_config_panics` with the two
  keys in its text), `cargo test -j 2 --test it config_import` (`--print-config` read back with a
  value typed, one pinned and one imported).
- [x] **`autosave-to`** — the records of what the reader set, the bases, the file merged and
  written at quit, the guards on its target, and its wrong cases. *Files:* `src/view/autosave.rs`,
  `src/view/pager.rs`, `src/view/mod.rs`, `src/view/config.rs`, `tests/it/view_pager.rs`,
  `docs/usage.md`, `docs/architecture.md`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv
  autosave::` (a property test, whatever the old text was: the text written reads back to the old
  file's options, each option this run saved written or removed by its base, and keeps every line
  whose name this build does not know; apart from it, unit tests that `import` and a table are
  dropped, that a file not TOML is written from this run alone, and that a text past 1 MiB is not
  written);
  `cargo test -j 2 --test it autosave`: `D` then `q` writes `theme`, and the next run starts on it;
  `D` back to the base removes it; `--theme dark` then `q` writes nothing; `72]` then `q` at once
  saves no width; a run that saves nothing leaves a file with a line to drop as it was; `72]` then
  `3.` removes the width, and a width from the autosave file that a count makes give way leaves the
  file, or is written `"window"` over a config's number; `ctrl-c` writes, a terminal that closes does not; an option pinned below `import` is
  not saved; a name this build lacks is kept, and an `import` in the file is left out with a warning and dropped at quit; `autosave-to` naming the config is refused; a file
  without clv's comment is not written over; a list's `.` writes `tile-width`; `R` then `q` writes
  `auto-reload = true`, the next run reloads by itself, and `R` then `q` there removes the line,
  while with `auto-reload = true` in the config it writes `auto-reload = false`; `--no-config`
  writes nothing.
- [x] **The defaults, and the template** — the defaults of the two lines in every config and in
  no config, `autosave-to = false`, the two lines commented out in `--generate-config` with their
  help, the tests' shared config home holding `autosave-to = false`, `--print-config`'s warning
  when the autosave file is not imported, the changelog's line that a config of before saves now,
  the backlog's bullet taken out. *Files:* `src/view/config.rs`, `src/view/mod.rs`, `tests/it/bin.rs`, `tests/docs.rs`,
  `tests/it/view.rs`, `tests/it/view_pager.rs`, `docs/usage.md`, `docs/architecture.md`,
  `docs/backlog.md`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv config::`,
  `cargo test -j 2 --test it generate_config` (the two lines there, commented out),
  `cargo test -j 2 --bin clv the_template_uncommented_is_no_config`,
  `cargo test -j 2 --test it autosave_by_default` (an empty config home: `D` and `q` write
  `clv/config-autosave.toml` there, and the next run starts on it; a config of one option and no
  lines does the same, the saved value winning over it; `autosave-to = false` writes nothing).

## Done

- [x] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [x] Tests added, each seen failing without the change: the `fit::` property test of a width
  saved, the `config::` tests of `import`'s place, the `autosave::` property test, and the
  `tests/it` tests that the Tasks name.
- [x] Manual: in kitty, with a config from `--generate-config`, open a Markdown file, press `D`
  and `]` twice, and `q`. `config-autosave.toml` holds `theme` and `width`. `clv` on the file
  again shows dark paper at that width. `--print-config` shows both, each with a comment that names
  the file.
- [x] Manual: in kitty, with no config, press `D` on a Markdown file and `q`:
  `~/.config/clv/config-autosave.toml` is there, starts with clv's comment, and holds `theme`.
- [x] Manual: in kitty, open a directory of pictures in a window of 120 columns: four tiles to a
  row. Press `.` once (three to a row, 38 columns each), and `q`. Open it again in a window of 240
  columns: six to a row, each 38 columns wide.
- [x] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)), the two
  ADRs are written, and the backlog's bullet "Settings saved from the pager" is gone.

## Changelog

- 2026-11-26 — Draft (spec-new-auto, for review).
- 2026-11-26 — Codex reviewed it in three rounds; its findings fixed. Ready.
- 2026-11-29 — Implementing ([notes](0017-save-pager-settings-to-an-autosave-file-impl-20261129_2032.md)).
- 2026-11-29 — Codex review, round 1: a link at the autosave path is written through and kept, which settles the open question "A link at the autosave path" ([notes](0017-save-pager-settings-to-an-autosave-file-impl-20261129_2032.md)).
- 2026-11-30 — A count that makes the width give way saves the width's default, not the width set before: decided with the owner after a manual check, where a saved `width = 20` came back after the reader had seen it give way ([notes](0017-save-pager-settings-to-an-autosave-file-impl-20261129_2032.md)).
- 2026-11-30 — Done.
