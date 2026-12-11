# Backlog

The details behind [README's Plans](../README.md#plans), which stay a line each, and ideas and loose
ends not yet planned: not promised, and not in the Plans until they are. What `clv` does today is in
[usage](usage.md); a change being built, in its [spec](specs/README.md).

## The Plans, in detail

### `D` for drawings too

An SVG shown alone following the paper: on white, or transparent on the terminal's colour. Markdown,
HTML and Mermaid diagrams already do, a diagram shown alone and one a document shows alike. Nothing
of the contract (`src/source.rs`) or of the viewer needs to change for it: the SVG backend would
declare its own setting named `theme`, as Mermaid's does beside the documents', and the viewer
would hold one value for all three, ask the terminal's background for an SVG too, and name SVG
among the formats that go dark
([ADR-0033](adr/0033-backends-share-a-setting-by-declaring-its-name.md)). What is still to decide is
the drawing's side: what a drawing's dark form is, when most are drawn for one paper and say
nothing of the other. Not part of the change that gave Mermaid diagrams theirs, which only had to
ask merman for its dark theme.

### More diagram languages

Graphviz (`dot`), D2, math, drawn from their files and from their fenced blocks as Mermaid's are:
each a backend of its own, listing the fences it draws
([Spec-0009](specs/0009-draw-fenced-blocks-as-pictures.md)). PlantUML needs Java, which Rust only
rules out. Graphviz, PlantUML and D2 show now through external tools, where the reader has their
programs ([External tools](usage.md#external-tools)). A backend in Rust would draw them without one.

Math could come through Typst's external tool
([Spec-0022](specs/0022-show-a-format-through-a-command-from-the-config.md)). A ` ```math ` or
` ```typst ` block in Markdown would become a picture of the formula. The block's text alone is no
Typst document: clv would put a preamble around it, with a page that fits its content
(`#set page(width: auto, height: auto)`) and the paper's colors. The external tool would then need
text before and after the block, which an external tool's `run` has no way to say.

### More documents

AsciiDoc and reStructuredText, their source blocks (`[source,x]`, `.. code::`) drawn as
Markdown's fenced blocks are. Org shows now ([Spec-0014](specs/0014-show-org-mode-documents.md));
AsciiDoc and reStructuredText could go the way it and the epub go: a backend of their own, the one file naming their parser, that writes HTML and
hands it to the backend that opens HTML, so they have what a document has without the documents'
backend growing. An ebook's own stylesheets, applied a chapter
at a time: an epub is a book now ([Spec-0012](specs/0012-show-an-epub-as-a-book.md)), in clv's
own look, since the stylesheets of its chapters would meet in the one document they are joined
into. Other ebook formats: MOBI, AZW, FB2.

### `/` as a search in lists too

As in a file's pages: `n` and `N` among the names that match, the list not narrowed, and the filter
by name on a key of its own, so `/` means one thing everywhere.

### External tools without a shell

LilyPond and Tectonic write their PDF under a name of their own. `lilypond -o x` writes `x.pdf`,
and `tectonic -o <dir>` names the PDF after its input. So the manual's tables for them run `sh` to
move the PDF to `{out}` ([External tools](usage.md#external-tools)). `--help` then names `sh` as
the program. A missing `lilypond` fails with the shell's message, not with the card that says that
it is not installed. [Spec-0024](specs/0024-ship-more-external-tools-pandoc-and-d2.md) found this.
It is also why the two are examples and not presets.

Two keys of a table could fix it:

- `output` would name the file that clv reads after the command. Two new placeholders would help:
  `{outdir}` for clv's private directory, and `{stem}` for the input's name without its extension.
  LilyPond's table would run `lilypond --pdf -o {out} {in}` with `output = "{out}.pdf"`.
  Tectonic's would run `tectonic --untrusted -o {outdir} {in}` with `output = "{outdir}/{stem}.pdf"`.
  `run` then names the real program, so `--help`, the card and the messages name it too. clv would
  read the file as it reads `{out}`: a regular file in its private directory, never a link. With
  `output`, LilyPond and LaTeX to PDF could become presets.
- `needs` would name the programs that a command runs through `sh`, for a true pipeline such as
  `gunzip -c "$1" | dot -Tsvg`. clv would look for each before it runs the command. The card
  would then name the program that is missing.

A wrapper script would not do as much. It would need an install of its own beside clv, which is
Rust only. `--help` and the card would name the wrapper, not the program that is missing. clv can
do what the wrapper would do, with `output`.

### A config file

clv has a config file ([The config file](usage.md#the-config-file),
[ADR-0043](adr/0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md)). The file holds
the defaults of options, and keys bound to commands by name
([Spec-0015](specs/0015-read-options-and-keys-from-a-config-file.md)). These things are left.

**Positions remembered** for files opened before. clv would write them as state of its own, apart
from the config, which clv writes only when the reader asks (`--generate-config`). Open questions
for that change:

- How clv knows a file again: by its path, or by its size and the time it changed, after a move or
  an edit.
- Where clv keeps the state (`$XDG_STATE_HOME`), how many files it remembers, and how a reader
  turns it off.
- What a reader may not want written down: the names of the files that the reader opened.

**An app for `o`** to open each format with:
[`[open-with]`](#open-with-a-program-of-the-readers-choosing-for-each-format).

**Smaller things**, none planned:

- An opposite for each flag on the command line (`--no-recurse`). Today a flag that the config
  sets on stays on, unless a file read later sets it to `false`, and on the command line only
  `--no-config` turns it off.
- A config written for a full build stops a `clv` built without some backends, on a name that the
  build does not have (`width`). To skip such names, clv would have to know the names of the
  backends that it lacks.
- A value of a setting for one backend alone, and a keymap for one format alone. Today a setting
  is one value for the run, and a key is one command in each keymap.
- A command that sets a value in a binding (`W = "set-width window"`). Today the number typed
  before a key does that: `72]`.
- Key sequences (`g g`), and the keys that clv does not read: Tab, Delete, Insert and the function
  keys.
- The config read again while clv runs, and a config for each directory.
- A file's pages that keep their size after a resize, and a file's zoom saved with its place.

### More pictures and archives

AVIF, colour profiles, and an animation's frames as its pages. zstd and 7z; a comic book archive
(cbz) as a book, its pictures its pages.

### Lighter on memory, and steadier

- Let go of a list's files once the reader has moved on: a PDF opened holds its whole file until
  the list is left.
- Hold the grid's count to a row until a Markdown or HTML document's new layout lands: after `3.`
  the old pages are drawn three to a row, shrunk, until the columns are ready.
- Bound what an SVG's stylesheets take to parse, a [known issue](usage.md#known-issues): one long
  declaration in a `<style>` (a 600 KB `box-shadow` list) takes some 45 seconds to open, labels or
  not, which the drawing's limits don't count. A cap on a `<style>`'s size before it is parsed, or
  usvg and resvg in a worker process as the labels' Blitz is
  ([ADR-0026](adr/0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md)).
- Quicker to open a document. clv lays a Markdown, HTML, Word, Org or epub document out twice to
  show it: to open it, and again for its first render
  ([ADR-0005](adr/0005-word-documents-through-wordcrafts-readers-layout-and-renderer.md)). The first
  render could take the open's layout, which halves the wait. The layout must not stay with a
  list's file that is opened but never rendered. A book's pictures are measured by opening the
  `.epub` again for each picture: a book of 10,061 pictures opens it 20,000 times.
- A list's Markdown, HTML and Org documents could have a tile of their first page alone, as books
  do ([ADR-0041](adr/0041-a-books-tile-is-its-first-page-alone.md)).

### HTML through Blitz, maybe

Blitz, which draws an SVG's HTML labels, weighed against wordcraft's importer for HTML documents:
Blitz lays out one long page, where documents are pages the window's size.

## Not yet planned

### Ask before opening a file past a limit

Today a file past one of [usage's Limits](usage.md#limits) is refused: a PDF of more than 100,000
pages, a Word document over 256 MiB, a Markdown, HTML, SVG or spreadsheet file over 64 MiB, and so
on. In the pager, `clv` could ask instead (`y` to open it all the same), and refuse only when there
is no one to ask, as when printing.

- The contract has no way for a backend to ask yet: a backend refuses with why, or opens.
- A list opens its files as their tiles are reached: a question there needs a design (on the tile,
  or only when the file is opened).
- A PDF's page count is known only once its page tree is parsed, some 2 KB a page, so the question
  would come after that cost: about 3.7 s and 2 GB for a million pages, 21 GB for ten million.
  Asking before the cost is paid needs the count from elsewhere. One option is a cap inside
  pdfcraft's page-tree walk, which clv can't count on. The other is a capped worker process that
  counts the pages first, as a search reads a PDF's text, at the cost of parsing every PDF once
  more.

### Words in a user journey's and a kanban board's tiles

A user journey's sections and tasks, and a kanban board's cards, are HTML labels (`<foreignObject>`)
even with merman's `htmlLabels` off, so a list's tile, which starts no HTML labels' worker, shows
those diagrams without their words ([Mermaid diagrams](usage.md#mermaid-diagrams)). merman has a
best-effort fallback, `foreign_object_label_fallback_svg_text`, that writes a `<foreignObject>`'s
text as SVG `<text>` for rasterizers: run on a diagram's SVG, it could give their tiles words.

- It isn't Mermaid's look: what it draws differs from the labels Blitz lays out when the diagram is
  opened. The diagram's page would still be drawn from the SVG as merman wrote it.
- Spec-0008 decided labels as SVG `<text>` through `htmlLabels` alone; this would be a second
  path, for tiles only.

### Dense diagrams the SVG backend refuses

Some diagrams merman accepts are refused by the SVG backend's own limits: 32 nodes each linked to
every other (496 edges, 1.2 MB of SVG) comes to more than 128 MiB once what its markers
(arrowheads) repeat is counted, as
[ADR-0003](adr/0003-bound-what-a-drawing-costs-before-usvg-and-resvg-spend-it.md) counts a marker
for each vertex it marks; 24 nodes (276 edges) draw. Is that counting too strict for Mermaid's
markers, a small path at each edge's end? Measuring what usvg actually spends on such a drawing
would say.

### A file compressed alone, named for what it holds

`notes.md.gz` unpacks to a file that no backend claims. The tar backend asks the other backends
about the unpacked file under the whole name, and `.gz` is no extension of Markdown's. A gzipped
PDF or picture opens, since its content says what it is. A file that goes by its name does not:
Markdown, CSV, Org, a Mermaid diagram, or a file for an external tool.
`clv --which notes.md.gz` shows it: `unpacked:`, then `no backend claims it`. The tar backend
could ask with the compression's extension dropped (`notes.md`), so that a name claims what the
file unpacks to. Seen on 2026-12-10, for
[Spec-0023](specs/0023-choose-a-files-backend-by-what-its-claim-rests-on.md).

### A pager test that fails under load

`not_installed_a_block_stays_code_and_the_status_line_says_so_once` (`tests/it/view_pager.rs`)
failed once in a full run on a loaded machine with 2 cores, and passed 4 times of 4 alone
(2026-12-10). It waits for the status line's message, takes the screen's length at once, and then
checks that the message is not said again past that length. A redraw that is still under way
when the length is taken puts the same message past it. The test could wait for the screen to
settle before it takes the length.

### A test of `--run-capped` that fails now and then

`convert_run_capped_names_a_program_it_cant_run_printable` (`tests/it/convert.rs`) failed 1 time
in 60 on a machine with 2 cores, run alone (2026-12-10, for
[Spec-0024](specs/0024-ship-more-external-tools-pandoc-and-d2.md)). `clv --run-capped`, given a
program that does not exist, ended with a failure, and its stderr was empty: the test expects the
program's name there. Nobody has looked for the cause. Either the supervisor can end before it
writes the message, or the message can be lost.

### The fonts a drawing embeds

A drawing can carry its fonts in its stylesheet: an `@font-face` rule whose `src` is a `data:`
URL. D2 writes its drawings that way, with three WOFF2 fonts. The SVG backend reads such a font
only for a drawing's HTML labels. The drawing's own `<text>` falls back to a font of the system,
whose letters have other widths. A label that is centered in its box still reads well. A line that
the program placed word by word does not: the words of a D2 Markdown label run into each other
(d2 v0.11.0, measured on 2026-12-10 for
[Spec-0024](specs/0024-ship-more-external-tools-pandoc-and-d2.md)). The SVG backend could read a
stylesheet's `data:` fonts for the drawing's own text too, within the limits that a drawing has.
It would still fetch nothing.

### A tar member's head without unpacking it whole

Past 8,192 headers, tar reads a member's head, for the backend that opens it, by unpacking the
member whole, up to 512 MiB (Codex, round 2 of
[Spec-0008](specs/0008-show-mermaid-diagrams.md)). A prefix read would do: from the disk, from the
spill, or from the decompressor stopped after the head.

### A bound on what a document's blocks cost in all

A Markdown document's ` ```mermaid ` blocks are each drawn within Mermaid's limits, and up to 1,024
of them, but nothing bounds them together: a 2.6 MB file of eight diagrams of 15,000 nodes took
67 s to show its first page, and one of 1,024 small diagrams 10 s
([ADR-0032](adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)'s
Evidence), where the costliest Markdown without blocks takes some 20 s. A document's marks and
bytes hold it to minutes. Pictures by path cost the same, but they take as many files.

- A bound in time (the blocks sized until so many seconds are spent, the rest left as code) or in
  text (so many MiB of blocks drawn a document) would hold it; either makes what a document shows
  depend on more than the document.
- What waits is sizing, not drawing. A picture is drawn, to pixels, only when its page first
  shows; but the document is laid out whole to open, to know its pages, and the layout needs each
  picture's size. A diagram's size is known only once merman has laid it out, so every block is
  turned into SVG, and that SVG opened, before the first page shows. Sizing blocks as their pages
  are reached would need a layout around a size not yet known, laid out again as each comes: pages
  that move under the reader, as a list's tiles do before they are opened.
- merman's own work on such a diagram is 0.2 s
  ([ADR-0031](adr/0031-mermaid-diagrams-through-merman-in-a-worker-process.md)), of some 4 s a block
  a reading: the rest comes after it, its SVG of 9.7 MB opened by the SVG backend, and all of it
  twice, since eight such SVGs don't fit Mermaid's cache of 64 MiB. Where the time goes isn't
  measured further yet.

### `[open-with]`: a program of the reader's choosing for each format

`o` opens a file in the desktop's default app ([Spec-0010](specs/0010-open-file-in-default-app.md)).
A reader who wants zathura for PDFs could say so in the config
([Spec-0015](specs/0015-read-options-and-keys-from-a-config-file.md)):

```toml
[open-with]
pdf = ["zathura"]
```

Spec-0015 first had this design, and left it out after a review on 2026-11-22:

- An entry maps the name of a format, as `--help` lists it, to a program and its arguments. clv
  matches the name without regard to case, so most names need no quotes.
- `o` runs that program with the path of the file as its last argument, for files of that format
  only. The other formats still go to the desktop's opener, and a folder goes to the file manager.
- clv starts the program as it starts the desktop's opener
  ([ADR-0034](adr/0034-open-a-file-through-the-platforms-opener-by-its-real-path.md)): with its
  output hidden, at most four at a time. The status line says how it went.
- The refusals of the desktop's opener stay: a file with no file of its own (a pipe, a file in an
  archive), a session over SSH, no desktop session on Linux, a program not on `PATH`.
- The name check goes. That check exists because the desktop chooses the app by the name. Here,
  clv chooses the app by the format that it found in the file.
- An unknown format is an error when clv reads the config. `--generate-config` writes an example
  for each format that the build shows.
- Terminal programs (`vim`, `less`) stay out: clv hides their output and does not give them the
  terminal.

Two things stand in the way:

- The viewer knows which backend opened a file, not which format the file is. `Backend::opens`
  answers yes or no, and one backend shows many formats: 14 for images, 5 for documents. The
  contract needs a way for a source to say its format, and each such backend must answer.
- A program needs a session of its own, or it can write to clv's screen through `/dev/tty`
  (ADR-0034). `xdg-open` gets a session from `setsid`. macOS has no `setsid` program, and clv
  forbids `unsafe`. `open` needs no session, because launchd starts the app. One way: clv runs
  itself again as a launcher, which calls `setsid` through rustix and then runs the program. Check
  first that rustix has it as a safe function.

The change brings an ADR, because it changes ADR-0034's decision on the name check. A reader with
X forwarding could want `[open-with]` over SSH too.

### `O`: open a file in an app of the reader's choosing

`o` opens a file in the desktop's default app ([Spec-0010](specs/0010-open-file-in-default-app.md));
`O` could list the apps that open it and let the reader pick one, over the pages as `?`'s keys are.
Neither `open` nor `xdg-open` lists them; the platforms keep the list:

- macOS: Launch Services, through `NSWorkspace`'s `urlsForApplications(toOpen:)`. `osascript -l
  JavaScript` reaches it without a dependency or `unsafe` (tried on 2026-11-14: Finder, QuickTime,
  VS Code, Zed, VLC… for a folder); from Rust it would take the objc2 crates. `open -a <app>` or
  `open -b <bundle id>` then opens with the one picked.
- Linux and the BSDs: freedesktop's MIME-apps spec (`mimeapps.list`, and `mimeinfo.cache` in each
  `applications/` directory), which `gio mime <type>` prints as registered and recommended apps on
  most desktops; `xdg-mime query filetype` gives the type. The one picked opens through
  `gio launch`, `gtk-launch <desktop id>`, or its desktop entry's `Exec` line with its `%f` and
  `%u`.
- WSL: no portable list.

The launchers' trait leaves room for it: `apps(path)` and a command for the app picked, with
defaults for a launcher that can't list. Apps that take a page (Skim, Zathura, Okular) could open
at the page the reader is on.

### Open an archive's file in another app

`o` refuses a file that lives only in an archive ([Spec-0010](specs/0010-open-file-in-default-app.md)).
It could unpack it to a temporary file and open that, but `clv` can't know when the app has read
it: deleting it at exit may pull it from under the app, and keeping it leaves the reader's files in
a temporary directory. `open -W` waits for the app on macOS; `xdg-open` has no such thing.

### More openers, WSL among them

`o` opens a file through `open` on macOS and `xdg-open` elsewhere
([Spec-0010](specs/0010-open-file-in-default-app.md)); another platform or desktop is another
launcher and its test. Candidates: `gio open`, `kde-open`, `exo-open`, `termux-open`, Haiku's `open`,
and WSL's `wslview`. `wslview` hands the path on to PowerShell or `cmd.exe`, a parser of its own, so
it waits for tests on a real WSL with names holding quotes, `$()`, backticks and `&`; `explorer.exe`
with `wslpath -w` is the other way there, with parsing of its own to test too.

### `f` in a list: labels on tiles

`f` labels a file's links and follows the one typed ([Spec-0011](specs/0011-follow-a-documents-links.md)).
In a list, the same labels could go on the tiles on screen, typing one opening it as `Enter` does:
Vimium's own use, a click without a mouse. The labels' codes and drawing would be the same; only
what a label stands for differs, a tile and not a link.

### A table of contents to browse

A PDF's outline (pdfcraft's `DocInfo.outline`: titles, levels, each a page and a place) and a
document's headings (paragraphs with an outline level, which wordcraft's PDF exporter already lists
with their pages) could be shown over the pages as `?`'s keys are, and one chosen gone to, as
following a link to a place in the document goes there
([Spec-0011](specs/0011-follow-a-documents-links.md)), Backspace coming back. A book (epub) has its
table of contents as a page of its own meanwhile, a Contents page of links at its end, and `T`
goes to its contents ([Spec-0012](specs/0012-show-an-epub-as-a-book.md)): its entries, which the
epub's worker reads, would serve the overlay too, and the `contents` command would open it.

### Fixed-layout epubs through Blitz

A fixed-layout epub (`rendition:layout` `pre-paginated`: comics, picture books, magazines) is a page
an XHTML file, of the size its `<meta name="viewport">` says, its text and pictures placed by CSS,
often text over a picture that fills the page.
[Spec-0012](specs/0012-show-an-epub-as-a-book.md) lays such a book out flowing, through wordcraft's
importer, which has no positioning and reads none of the book's stylesheets: a page of one picture
comes out well, text placed over a picture comes out beside it. Shown as it is made, each page would
be drawn by Blitz at its viewport's size, a page of clv each, in a worker process capped as the SVG
labels' Blitz is ([ADR-0026](adr/0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md)):
with the book's stylesheets, its pictures read from the book, its embedded fonts (an obfuscated one
undone, by the key the OPF's identifier gives), and its text and links from Blitz's layout for `/`
and `f`. A book that mixes fixed and flowing chapters would need both in one source. A cheaper step
first: a book whose every page is one picture shown as those pictures, each at its own size, as a
comic archive would be ([More pictures and archives](#more-pictures-and-archives)). Weighed with
[HTML through Blitz](#html-through-blitz-maybe), which would draw them the same way.

### Running a command by name (`M-x`)

Every key the pager takes goes to a command with a name, its help and whether it takes a count
([Spec-0013](specs/0013-bind-keys-to-named-commands.md)). A key could ask for one by name, as Emacs's
`M-x` does: its name typed on the status line, completed among the commands where the reader is, a
number before it taken as its count. A command no key is bound to would be reached that way.

### A badge on a tile whose file changed

A list warns when a tile's file changed on disk ([Spec-0016](specs/0016-watch-lists-on-disk-and-refresh-by-themselves.md)),
but the status line doesn't say which tile. A small badge over each changed tile would say it. clv
could draw the badge as it draws the link labels: one image, placed over the pages with `z=1`
([ADR-0035](adr/0035-link-labels-as-placements-of-one-image-of-letters.md)). Inside tmux and in
text cells, the badge would be characters written over the tile's cells, as the labels are there.

### A document that notices its pictures changed

A file's pages warn when the file changes on disk, and `r` reloads it
([Spec-0016](specs/0016-watch-lists-on-disk-and-refresh-by-themselves.md)). A Markdown, HTML or Org
document also draws pictures from beside it: images, SVG drawings, and Mermaid files by path.
A change to one of them doesn't count today. A reader who edits a document and its diagram side by
side would expect it to. The backend knows which files a document read; the contract would have to
hand their paths to the pager, as `Listing` hands a list's directories.

### A prefix for a format's own keys

A setting suggests a key of one letter (`D`, `s`, `[`), and a key means one setting in every
backend (`a_settings_keys_are_its_own_in_every_backend`). Each new format with settings of its own
takes another letter, and few are free: a presentation's animation steps found `s` taken by a
document's fenced blocks. A prefix key could put a format's own keys behind it, as Emacs puts a
mode's keys behind `C-c`: the prefix, then a letter that may mean another setting in another
format. `?` and the status line's reminder would show what follows the prefix. The keymaps
([Spec-0013](specs/0013-bind-keys-to-named-commands.md)) and the config's `[keys]` would need to
read two keys as one binding.

### The version before a relayout kept for going back

A relayout makes a new version of the document, and the pager lets the old one go with the pages it
drew (`Pager::replace`, `Pager::let_go`). A reader who turns a setting back and forth has the first
version laid out and drawn again: a width, a font, blocks as code, a deck's notes. The pager could
set the old version aside instead, and put it back on screen when it is wanted again. One version,
the last replaced, would serve a reader going back and forth, and would bound the memory.

No hash is needed to know that a version is the one wanted. It is when these three agree:

- The values of its relayout settings: `relayout::of` takes them from `Values` in one order, and
  they compare with `==`.
- The room, by `Room::same`.
- The file on disk, by its stamp.

A number gone back to (a width of 72, then 80, then 72) would match as a toggle does. The reader's
place is no part of it: it goes across with `Source::anchor` and `Source::find`, as it does today. A
redraw setting (`theme`) changed meanwhile keeps the layout, and its drawn pages go. A page drawn at
another zoom or with another tint is drawn again, as any page is. The pages drawn are in the
terminal, and they count against the pager's 256 MiB
([ADR-0029](adr/0029-the-pager-keeps-256-mib-of-pages-in-the-terminal.md)), so the version set aside
would give its pages up before the one on screen does.

### The files beside a file given alone

`clv a.jpg` shows one file, with no list behind it. So `next-file` and `previous-file` (`L` and `H`,
[Spec-0021](specs/0021-go-to-the-next-file-of-a-list.md)) say `not opened from a list` there. They
could go to the files beside it in its directory instead, as an image viewer goes through a folder.
The order would be the one that a list of that directory has. The pager would need a list that it
never showed: the directory read when `L` is first pressed, and its files opened when wanted, as a
list's are.

### A key pressed told from a key held

A file opened from a list stops once at its end before Space goes on into the next file
([Spec-0021](specs/0021-go-to-the-next-file-of-a-list.md)). clv can't tell a key held from a key
pressed again, so a key goes on only after a pause of 400 ms. The kitty keyboard protocol can
report each key's event: a press, a repeat, or a release. With it, a new press could go on at once,
and a repeat could stay at the stop. Not every terminal speaks the protocol, so the pause would stay
for the others. Inside tmux, whether the events reach clv needs a check.

### An external tool's output that follows the window and the theme

An external tool turns a file into a format that clv shows, through a program of the reader's
([Spec-0022](specs/0022-show-a-format-through-a-command-from-the-config.md)). Its output stays as
the program wrote it. An HTML output does not reflow to `width`, and an SVG output stays on white
when `D` turns the paper dark. Two placeholders could change that. `{width}` would give the room in
characters or points, and `{dark}` would say the paper's theme. clv would then run the command again
on a relayout or on `D`, as Mermaid draws a diagram again for each theme, and keep each output in
its cache. An external tool would declare which placeholders its `run` uses, so the viewer offers
`D` and the width keys only for those.

### Plugins in WebAssembly

An external tool runs a program that the reader already has
([Spec-0022](specs/0022-show-a-format-through-a-command-from-the-config.md)). A format that no
program converts would need a plugin that draws its pages itself. A plugin compiled to WebAssembly
would suit clv better than a protocol between processes:

- Wasmtime caps a plugin's memory (`StoreLimits`) and its time (epoch interruption), alike on
  macOS and Linux. A foreign program's heap has no cap on macOS today.
- A plugin reaches no file, no terminal and no network unless clv grants it.
- One `.wasm` file serves every platform, and its interface is typed and versioned in WIT.
  Zellij and Zed run their extensions this way, and Typst its plugins, under wasmi.

The interface would carry what the contract asks of a source: the page count, each page's size, a
render at a scale, and a page's text and links for `/` and `f`. Its costs need a measurement
first. Wasmtime with Cranelift adds megabytes to the binary, and the interpreters render slowly.
A plugin has no threads and no system fonts. clv forbids `unsafe`, so it can't load a precompiled
module through `Module::deserialize`.

The same engine could run clv's own workers in its process: orgize, rbook, merman and deckcraft,
built for `wasm32-wasip2`. Six ADRs chose worker processes on measurements
([ADR-0026](adr/0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md) and
those after it). A spike would compare orgize under wasmtime with its worker process on
[ADR-0040](adr/0040-org-mode-through-orgize-in-a-worker-process.md)'s corpus: binary size, start,
time and peak memory.
