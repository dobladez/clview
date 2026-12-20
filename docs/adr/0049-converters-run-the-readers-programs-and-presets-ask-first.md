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

- **A supervisor, and a wall-clock limit only.** clv starts the program through itself, as
  `clv --run-capped <dir> <stdin> <program> <args>`. That process, the supervisor, calls `setsid`
  (rustix) and starts the program in a process group of its own (std's `process_group(0)`). So the
  program has no controlling terminal. At the external tool's `time`, or past 128 MiB of output,
  the program's whole group is killed. clv sets no CPU limit and no heap limit.
- **A lifeline tells the supervisor that clv is gone.** The supervisor's stdin is a pipe whose one
  writer is clv, close-on-exec. The pipe ends when clv closes it, or when clv ends, however it
  ended: SIGKILL, or a Ctrl-C before the pager. Then the supervisor kills the program's group and
  removes clv's private directory for the command. clv stops a command the same way, by closing its
  lifeline. The supervisor exits as the program did, with its code or by its signal. Before that,
  it hands the directory to a cleaner process that waits on the same lifeline, which clv holds
  until it has read the output and removed the directory itself.
- **The presets ask first.** Graphviz, PlantUML and Typst claim their files whether their programs
  are on `PATH` or not. A file whose program is missing shows a card that says so. Before, clv
  left such a preset out, and a `.typ` file was "not a file clv shows", as if clv didn't know the
  format: the owner changed that after review. Each runs only once the option `approve-tools`
  names it. A file shows a card that asks for it, and `A` approves it and keeps the choice in the
  autosave file. An external tool that the
  reader writes in the config runs without a question: the reader chose it.
- **Presets of one program are approved together** (added on 2026-12-10, for
  [Spec-0024](../specs/0024-ship-more-external-tools-pandoc-and-d2.md)). Eight presets run
  `pandoc`, one for each format, and each names its format with `--from`. The reader approves
  `pandoc` once, for all eight. Where presets share a program, the name that approves them is the
  program's (`Converter::key`). Any other preset keeps its format's name, so an autosave file that
  approves `graphviz` still does. The card names the file's format and the program. Each pandoc
  preset runs with `--sandbox`. D2's preset runs with `--bundle=false`, which keeps `d2` off the
  network, and `d2` still reads the local files that a diagram names.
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

- **The supervisor.** On 2026-12-09 (macOS 26.7.3), under script(1), with a stdin that stays
  open, `sleep 4 | script -q /dev/null sh -c "clv --run-capped '' '' sh -c 'ps -o pid=,pgid=,tty=
  -p \$\$; ps -o pid=,pgid=,tty= -p \$PPID; : < /dev/tty'"` printed the shell's own pid as its
  group, and the supervisor's as its own, both with `??` as their terminal, and `/dev/tty: Device
  not configured`. `tests/it/convert.rs`'s `convert_the_command_has_no_terminal` checks it.
  Under script(1) alone, clv leads the session, and `setsid` refuses it.
- **The lifeline.** `convert_clv_killed_leaves_no_command_and_no_directory` kills clv with SIGKILL
  while a command and a child it left sleep. Both end, and the private directory goes. With the
  supervisor deaf to its lifeline, both `sleep`s stayed; with the directory left alone, it stayed.
  `convert_clv_killed_after_its_tool_ended_leaves_no_directory` stops clv with SIGSTOP while the
  command runs, and kills it once the command has written `{out}` and ended. Without the cleaner,
  the directory and the output stayed.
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
- **pandoc 3.14 and d2 v0.11.0** (their release binaries for Linux x86_64, 2026-12-10). Spec-0024's
  [Evidence](../specs/0024-ship-more-external-tools-pandoc-and-d2.md#evidence) has the commands and
  what they printed:
  - pandoc reads `.mediawiki` and `.dbk` as Markdown without `--from`, and exits with 0.
  - Under `--sandbox`, pandoc leaves out what a reStructuredText or LaTeX file includes, with a
    warning, and fails an AsciiDoc file that has an `include::` (exit status 99).
  - With `--bundle=false`, `d2` made no request to a listener on the machine for an icon at its
    address, and left the address in the SVG. It still read an icon by a local path, and a file
    that the diagram imports. With `--allow-local-files=false`, both fail the diagram.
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
- **A trampoline that `exec`s the program**, clv's first design: it leaves nothing to clean up after
  clv. When clv died before its exit, by SIGKILL or a Ctrl-C before raw mode, the command ran on to
  its end, and its private directory stayed.
- **The supervisor watching its stderr for clv's end**: the program writes to that pipe too, and
  how macOS reports a closed reader to a writer (`POLLHUP`, `POLLERR`) would need a check. A pipe
  for this alone ends plainly.
- **A handler for SIGINT in clv**: needs `unsafe` or a new crate, and catches neither SIGKILL nor a
  crash.
- **The presets run at once**: PlantUML's `!include` and Typst's files under `--root` read more than
  the file shown. A document from elsewhere could make them read the reader's files into a picture.
  The reader approves each once.
- **One `Pandoc` preset for all its formats**: one command can't give `--from` for each extension,
  and pandoc reads a file whose extension it doesn't know as Markdown. The card and `--help` would
  name the program where they name a format.
- **An approval for each pandoc format**: the reader would answer eight times for one program,
  which reads no more for one format than for another.
- **The program's name as every preset's approval** (`dot` for Graphviz): an autosave file that
  approves `graphviz` would stop working.
- **D2 with `--allow-local-files=false`**: it fails every diagram that has an import or a local
  icon. The owner chose local files, off the network (2026-12-10).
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
  SVG backend can't draw the page that asks, so the file fails, saying the same. If a supervisor
  doesn't end within 1 s of its lifeline's end, clv kills it, and the program may outlive it. A
  process that leaves the program's group outlives it too. `--approve-tools latex` approves
  nothing: a pandoc format has no approval of its own. A preset that comes to share another's
  program changes the name that approves both.
- **Follow-ups:** `[open-with]` can use the same supervisor. The output can't follow the window or
  the theme yet
  ([backlog](../backlog.md#an-external-tools-output-that-follows-the-window-and-the-theme)).
- **Revisit when:** Typst is checked, or PlantUML's include path can be set without the JVM's
  options; or an external tool needs a heap limit.

## Update 2026-12-19: `output`, a file that the program names itself

LilyPond and Tectonic name their PDF after their input, or add `.pdf` to the path that they get.
clv read a command's output from its stdout or from `{out}` alone. So a table for them ran `sh` to
move the PDF, and `--help` and the messages named `sh`
([Spec-0025](../specs/0025-external-tools-without-a-shell.md)). A table now takes `output`, the file
that clv reads after the command exits, with two placeholders: `{outdir}`, the private directory,
and `{stem}`, the input's name without its last extension.

- **`output` names one file in the private directory**: it starts with `{out}` or `{outdir}/`, and
  no `/` follows. clv reads it as `{out}`: a regular file, never through a link, never waited on.
  The command could still copy any file that the reader can read there, as it can to `{out}`.
- **`{stem}` stands in `output` alone.** A file's name may start with `-`, and in `run` the program
  would read it as an option.
- **A wrapper script was the alternative**, which the backlog weighed. It needs an install of its
  own beside clv, and `--help` and the cards would name the wrapper.

## Update 2026-12-19: a preset that shares its format's name is approved by its program

Spec-0025 adds a third preset named LaTeX, which runs Tectonic. A preset's approval was its
format's name in lowercase, unless its program ran several presets. Tectonic runs one, so its
approval would be `latex`. The card would then say `approve-tools = ["latex"]` for one program of
three, and `--approve-tools latex` would approve Tectonic alone.

- **A preset gets its program's name as its approval where another preset has its format's name
  too.** Tectonic's LaTeX preset is approved by `tectonic`. No other preset's approval changes:
  pandoc's and Weavon's were their programs' already.
- **`latex` approves nothing**, as before. The reader approves a program, never a format.
