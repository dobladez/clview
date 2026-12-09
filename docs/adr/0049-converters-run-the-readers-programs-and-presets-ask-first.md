# ADR-0049: External tools run the reader's programs, and the presets ask first

- **Status:** Accepted
- **Date:** 2026-12-08

## Context

clv shows only the formats that its backends read. A reader often has a program that turns another
format into one that clv shows: `dot -Tsvg` for Graphviz, `plantuml -tsvg -pipe` for PlantUML,
`typst compile` for Typst.
[Spec-0022](../specs/0022-show-a-format-through-a-command-from-the-config.md) lets the reader name
such a program in the config, as an external tool, and ships three of them. Five choices needed a
decision:

- How a program of the reader's machine runs without a terminal and within limits, with
  `unsafe_code = "forbid"`.
- Whether the external tools that clv ships run at once, since their programs read more than the
  file.
- How a backend reads a table of the config, when [ADR-0043](0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md)
  made the config flat and keyed by the catalogs' names.
- How a page that asks the reader to approve a program reaches the viewer, which names no backend
  and no format.
- What a reader sees such a program called.

## Decision

- **A trampoline, and a wall-clock limit only.** clv starts the program through itself, as
  `clv --run-capped <program> <args>`. That process calls `setsid` (rustix) and then `exec`s the
  program (std's `CommandExt::exec`, which is safe). So the program leads a session and a process
  group, with no controlling terminal. At the external tool's `time`, or past 128 MiB of output, clv
  kills the whole group. clv sets no CPU limit and no heap limit.
- **The presets ask first.** Graphviz, PlantUML and Typst are active when their programs are on
  `PATH`. Each runs only once the option `approve-tools` names it. A file shows a page that asks for
  it, and `A` approves it and keeps the choice in the autosave file. An external tool that the
  reader writes in the config runs without a question: the reader chose it.
- **A backend may declare a table of the config.** `Backend::table` names it (`tool`). The
  viewer reads `[tool.<Name>]` and hands it over as `source::Table`, never as the `toml` crate's
  types. The rest of the config stays flat. An imported file and the autosave file hold no table,
  so an external tool comes only from the reader's own config.
- **A reader sees "external tool" and "approve".** The option is `--approve-tools`, the table
  `[tool.<Name>]`, the pager's command `approve-tool`, and `--help` lists the external tools in a
  table. The code keeps its own names: `convert.rs`, the `convert` feature, `Converter`.
- **A file's name and first bytes say which external tool.** An extension may have several parts
  (`1.gz`), and the external tool whose extension matches more of the name wins, so a reader can
  name gzipped man pages apart from gzipped files. `starts-with` is an array, any one of which must
  start the file.
- **A page that asks carries its consent.** The external tools' backend draws the page as an SVG and
  hands it to the backend that shows drawings. The page's `Source` answers `consent()` with what
  to approve and the option that keeps it. The viewer's `approve-tool` command calls it, so the
  viewer names no external tool. A document's picture can't show a page: the backend refuses it, and
  lists it in `Backend::refused`, which the pager asks to say the key once.

## Evidence

On macOS 26 (arm64), with Homebrew's graphviz 16.1.2 and plantuml 1.2026.10, on
2026-12-08:

- **The trampoline.** Under script(1), `clv --run-capped sh -c 'ps -o pid=,pgid=,tty= -p $$; :
  < /dev/tty'` printed the shell's own pid as its group, `??` as its terminal, and
  `/dev/tty: Device not configured`. `tests/it/convert.rs`'s `convert_the_command_has_no_terminal`
  checks it.
- **PlantUML's `!include`.** Homebrew's `plantuml` is a script that runs `java -jar plantuml.jar
  "$@"`, so a `-D` argument goes to PlantUML as a preprocessor variable, never to the JVM. The
  security profile is read from the environment. With a diagram that includes a file:

  | `PLANTUML_SECURITY_PROFILE` | `!include /abs/path` | `!include file` beside it | `!include https://…` | `!include <C4/C4_Container>` |
  |---|---|---|---|---|
  | not set (`LEGACY`) | read | read | (not tried) | read |
  | `ALLOWLIST` | refused, exit 200 | refused, exit 200 | refused, exit 200 | read |
  | `SANDBOX`, `INTERNET` | refused, exit 200 | refused, exit 200 | (not tried) | (not tried) |

  `JAVA_TOOL_OPTIONS=-Dplantuml.include.path=<dir>` with `ALLOWLIST` reads a file beside the
  diagram again, but a path with a space breaks `JAVA_TOOL_OPTIONS`. So the preset sets
  `PLANTUML_SECURITY_PROFILE = "ALLOWLIST"` through the external tool's `env` key, and a local
  `!include` fails. To get it again: `printf '@startuml\nA -> B\n!include inc.txt\n@enduml\n' |
  PLANTUML_SECURITY_PROFILE=ALLOWLIST plantuml -tsvg -pipe`.
- **Typst** was not installed, so the preset's flags (`typst compile --root {dir} --format pdf {in}
  {out}`) are unchecked here. `--format pdf` is there because `{out}` has no extension for typst to
  go by. Check them against the version that Homebrew installs before this is relied on.
- **man pages through mandoc** (`/usr/bin/mandoc` on macOS 26; the owner's count and clv's run on
  2026-12-08):
  - Of 3,000 man pages under `/usr/share/man` and Homebrew's, `.\"`, `'\"`, `.TH`, `.Dd` and `.so`
    start about 98%, and `.so` alone starts 240. One string for `starts-with` couldn't say that,
    so it is an array. The example leaves `.so` out: such a page is only a link, which mandoc
    resolves against the man tree's root, not the file's directory, so it can't be shown either
    way.
  - mandoc unpacks a page only by its `.gz` name: `mandoc -T html ls.1.gz` wrote 42,420 bytes, and
    `mandoc -T html < ls.1.gz` 6,750 bytes of the compressed bytes as text. So a gzipped page goes
    by `{in}`, and a file without a path gets a temporary `in.1.gz`, the extension that matched.
  - A TOML string can't hold gzip's byte `0x8b`, so `starts-with` can't tell a gzipped page. The
    manual's example has a table for `1.gz` beside the one for `1`, which longest-match lets win
    over the tar backend and any external tool of `gz`.
  - clv showed `/usr/share/man/man1/ls.1` and a gzipped copy through the two tables, 19 pages each.
- **CPU time.** `RLIMIT_CPU` counts the CPU time of every thread. A JVM starts many threads, and
  Typst compiles on several, so either would reach a limit set for one thread before its wall-clock
  time.

## Alternatives considered

- **`pre_exec` with `setsid`**: needs `unsafe`, which the crate forbids.
- **`process_group(0)` alone**: gives a group to kill, but the program keeps the terminal, and can
  read keys from `/dev/tty` or write to the screen under the pager.
- **The presets run at once**: PlantUML's `!include` and Typst's files under `--root` read more than
  the file shown. A document from elsewhere could make them read the reader's files into a picture.
  The reader approves each once.
- **An external tool from an imported file or the autosave file**: a file that someone else wrote,
  or that clv wrote, could name a program to run. Only the reader's own config may.
- **Flat keys for external tools** (`tool-graphviz-run = […]`): an external tool has several keys,
  and a name that is the reader's. A table says that plainly, and the flat options stay as ADR-0043
  has them.
- **"Converter" and "allow"**, the names that the spec first gave: a reader thinks of a program
  that the machine has, and that the reader approves once, not of a conversion.
- **"External command"**: clv's catalog of commands already means what a key is bound to.
- **WebAssembly plugins, or a protocol of pages**: they would draw pages themselves, a larger change
  for another need ([backlog](../backlog.md#plugins-in-webassembly)). An external tool only needs a
  command, and clv's backends show its output.
- **The viewer draws the page that asks**: the viewer draws no text of its own. A page drawn as SVG
  by the external tools' backend shows wherever drawings show, a tile too.

## Consequences

- **Positive:** any format that a command-line program converts shows in clv, with the pages,
  search, links and tiles of the backend that shows its output. The program can't reach the
  terminal, and its whole group goes at its limit.
- **Accepted:** a command has no CPU or heap limit, only its time. A preset not yet approved shows a
  page that asks, and a document's block of it stays code until `A`. PlantUML's local `!include`
  doesn't work in the preset; a reader's own table can set `JAVA_TOOL_OPTIONS`. A build without the
  SVG backend can't draw the page that asks, so the file fails, saying the same.
- **Follow-ups:** `[open-with]` can use the same trampoline. The output can't follow the window or
  the theme yet
  ([backlog](../backlog.md#an-external-tools-output-that-follows-the-window-and-the-theme)).
- **Revisit when:** Typst is checked, or PlantUML's include path can be set without the JVM's
  options; or an external tool needs a heap limit.
