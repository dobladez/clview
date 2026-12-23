# Changelog

What changed for someone using `clv`, newest first. The [manual](docs/usage.md) says how each thing
works today. A version's section becomes the notes of its
[release](https://github.com/dobladez/clview/releases).

## Unreleased

### Added

- `clv --generate-config` over your config writes your settings in this release's template, with
  the help of every option and key, beside your config as `config.new.toml`. Compare the two, then
  move the new file over your config. clv never writes over the config. Before this release,
  `--generate-config` refused when a config was there.
- An external tool's table can name the file that its command writes, with `output` and the
  placeholders `{outdir}` and `{stem}`. So a table runs a program that names its output itself,
  such as LilyPond or Tectonic, without a shell.
- clv shows LilyPond scores through `lilypond`, as PDF. A score can make LilyPond run any program,
  so the card warns, and `A` approves `lilypond` for that score alone, until clv quits. To approve
  every score, set `approve-tools = ["lilypond"]`.
- clv shows LaTeX files as TeX's PDF through `tectonic`, before Weavon's and pandoc's HTML. A
  document can make Tectonic write over your files, so `A` approves `tectonic` for that file alone,
  as for LilyPond. With `pandoc` approved and `tectonic` not, a LaTeX file shows as before.
- `P` copies the path of the file to the clipboard, as text. In a list, it copies the path of the
  tile: a file, a folder or an archive. The path names the file as you named it, with its links. A
  file in an archive has a path such as `/home/me/photos.zip:/2024/beach.jpg`.

### Changed

- A Markdown, HTML, Word, Org or epub document opens in about half the time.
- The bullets of a list in Markdown, HTML, Org and epub are in Source Sans, as the text is, so
  they look the same on any machine. Such a document opens about 12 ms sooner.
- A document with many large pictures opens sooner: a book of 300 pictures in 60% of the time.
- A book opened from a list is laid out once. After a change of width, font size or margin, clv
  laid it out twice.

### Fixed

- When tmux drops part of a copy, the status line names the key that you bound to copy it again.
  Before this release, it named `c` or `F`, the keys bound by default.
- A file from a list whose external tool you approved shows its pages when you come to it with `→`,
  `←`, `L` or `H`. Before this release, clv showed the card that asks again, and `A` said that
  nothing asked to be approved. The status line there also names the key that approves the tool.
- After you approve an external tool with `A`, clv draws again every page and tile that waited for
  the tool, when you come back to it. Before this release, a Markdown page that you left through a
  link kept its block as code. So did a page that clv was reloading when you pressed `A`.
- When an external tool that you approved can't show a file, the card says why. `r` tries again.
  Before this release, the card went on asking for `A`, which did nothing.
- When a file that you opened through a link gets a new target, the status line says that the file
  changed, and `r` and auto-reload show the new target. Before this release, clv went on with the
  link's old target. In a list, a tile's link does the same.
- While clv makes a list again, by `r` or by auto-reload, your keys go on working. Before this
  release, clv dropped them, so `/q` typed at that moment quit clv.
- `esc` stops auto-reload from making a list again until something changes on disk. Before this
  release, it started again about a second later.
- `r` in a list, or Enter on the tile, opens again a file that didn't open, and runs again an
  external tool that failed on it. Before this release, a tile that failed once, such as a Mermaid
  diagram while its worker was paused, failed until you quit clv.
- A list that clv makes again stays where it was on screen. Before this release, it could scroll.
- A compressed tar that clv couldn't read, such as one that was still being downloaded, is read
  again when you go into it again. The status line says why clv couldn't read it. Before this
  release, it said `nothing in … that clv shows`, even once the archive was whole.
- A change of the width, the font size, the margin or the window shows on a file that a program is
  still writing. Before this release, clv read such a file again and again until the writes stopped.
- A page number that you are typing stays when a new layout of the document shows. Before this
  release, `12` then `g` could go to the first page.
- A list with more than 16 files on screen that don't open, such as PDFs with a password, is no
  longer drawn over and over.
- When you quit, clv says once why it left a file out of a list, not once for each reload.
- `clv --print-config` writes the external tools that clv ships, commented out, among the tables
  of your own config, which keep their order. Before this release, a config with one table of its
  own hid them all. A table of yours with a tool's name takes that tool's place among them.

## 0.8.0 (2026-12-14)

### Added

- clv shows PowerPoint presentations, a page for each slide: pptx and its kin, and the older ppt,
  pps and pot. `/` searches the text of the slides. `f` follows the links of a pptx to slides, files
  and web addresses.
- `a`, or `--steps-as-pages on`, shows each click of a slide's animations as a page of its own.
- `m`, or `--show-notes beside`, shows a presentation's speaker notes beside each slide. `/` searches
  the notes too.
- clv shows more formats through external tools, programs that you install. It comes ready for
  Graphviz, PlantUML, D2 and Typst. Through pandoc or Weavon, it also shows reStructuredText, LaTeX,
  Textile, MediaWiki, Jupyter notebooks, DocBook, OPML and AsciiDoc.
- An external tool runs only after you approve it: press `A` on the card that asks, or give
  `--approve-tools graphviz,pandoc`. When the program is not installed, the card says so.
- You can add an external tool of your own in the config, in a `[tool.<Name>]` table. The tool can
  also draw the fenced blocks of a document.
- `L` and `H` go to the next file and the previous file of a list, from any page of a file. The
  status line says the file's place in the list: `page 1/3 · file 5/12`.
- `clv --which FILE…` says which backend shows each file, and why.
- The pager tells you when a file opens as another format than its name says.

### Changed

- In a file opened from a list, the keys that turn pages go on into the next file at the file's end,
  and back into the previous file at its start. A file longer than one screen stops first: let the
  key go, and press it again. `--at-file-end stay` keeps the keys in the file, as before.
- The content of a file wins over its name. For example, clv shows a spreadsheet with the name
  `report.docx` as a spreadsheet.
- `/` opens an empty prompt each time, for a search and for a list's filter. Before this release, it
  started from the last one. `esc` puts back the search or the filter that you had.

### Fixed

- clv keeps the pages on screen until the new pages are ready. Before this release, the screen went
  blank after `esc` to a list, a new layout or `r`.
- clv opens a gzipped PDF that has bytes before its header.
- On macOS, clv shows the whole of an Org document redirected to `/dev/stdin`. Before this release,
  the start of the document was missing.

## 0.7.0 (2026-11-30)

### Added

- clv reads a config file when it starts: `~/.config/clv/config.toml`, or the one under
  `$XDG_CONFIG_HOME`, on macOS too. The config sets options by their names: `per-row = "width"`,
  `theme = "dark"`. An option on the command line wins over the config, and `--no-config` reads
  none. When the config is wrong, clv stops and names the file, the line and the problem.
- The config binds keys to commands by name, under `[keys]`: `ctrl-d = "screen-down"`. `?`, the
  status line and the messages show the keys as you bound them. The manual lists the commands.
- A config can read other config files with `import`. An option above the `import` line gives way
  to those files, and an option below it wins over them.
- `clv --generate-config` writes a config to start from, with each setting commented out.
  `clv --print-config` prints the config in effect, and says which file set each value.
- clv saves the settings that you change in the pager when you quit, and reads them back the next
  time: the theme, a document's width, font and margin, a list's tile width and auto-reload. clv
  writes them to `config-autosave.toml`, beside the config, and never edits the config itself.
  `autosave-to = false` in the config turns this off.
- When the file shown changes on disk, the status line says `changed on disk, r reloads`, or
  `gone from disk`. `r` reads the file again and keeps your place. Before this release, `r` only
  rendered the old pages again.
- A list warns the same way when a file is added to its directory, removed or renamed, or when a
  file on screen changes. `r` then makes the list again, and keeps your tile, the filter and the
  zoom.
- `R`, or `--auto-reload`, reloads a file or a list by itself when it changes on disk. The status
  line says `auto` while auto-reload is on.
- `--tile-width 30` gives a list's tiles a width in columns. A wider window then shows more tiles in
  a row, not bigger tiles. After `+`, `-`, `,` or `.`, a list keeps the width of its tiles when
  the window changes size.

### Changed

- A list of ebooks or PDFs shows its tiles sooner. clv reads only what a tile shows, and reads the
  whole file when you open it. So a PDF's tile does not show the comments and forms that clv draws
  for a PDF itself.
- A wrong value for `--per-row`, `--protocol` or `--compression` gets the same form of message as
  a wrong setting: `--per-row: expected auto, width or 1–8, got 9`.
- `?` and the status line write a key in lower case: `ctrl-v`, `enter`, `pagedown`. Before this
  release, they wrote `Ctrl-V`, `Enter` and `PageDown`.
- `?`, `--help` and the manual say what a margin is: the least space between the text and the
  window's edge or the next column.

### Fixed

- clv drops a number typed before a key that does not use it. Before this release, the number
  waited for a later key: `2`, then `D`, then `0` and `]` set the width to 20.

## 0.6.0 (2026-11-20)

### Added

- clv shows an ebook (epub) as one book, with its chapters in reading order and their pictures.
  The cover is the first page, and a Contents page is the last page. `T` goes to the contents,
  and `f` follows the links between chapters. Before this release, clv showed an epub as a list of
  its files.
- clv shows Org-mode files (`.org`) as documents, as it shows Markdown. It shows TODO keywords in
  color, tables, footnotes, pictures and Mermaid blocks. `f` follows Org links to headings, to
  other Org files and to the web. clv does not run code or `elisp:` links.
- A Markdown or HTML document in a zip or a tar shows the pictures that are next to it in the
  archive. Before this release, clv showed only their alt text.

### Changed

- A key that has no effect on the file, such as `D` on a PDF, gives a shorter message. The
  message uses the full status line, so a narrow window does not cut it.
- `?` shows the keys that have no effect on the file in faint text. In a narrow window, a long
  line continues on the next row.

### Fixed

- clv shows a zip as a zip when its first file is a PDF without compression. Before this release,
  clv tried to open it as a PDF and gave an error.

## 0.5.0 (2026-11-16)

### Added

- `f` in a file's pages labels every link on screen with a short code of home-row letters, as the
  Vimium browser extension does; type a code and its link is followed, `Esc` drops the labels. A
  link to a place in the document goes there: a PDF's table of contents or named destination, a
  Word document's cross-reference, Markdown's `[see](#usage)`, which finds `## Usage` by the id
  GitHub gives it, HTML's `#name`, which finds any element with that `id`. `Backspace` comes
  back, through the last 100 links followed, before it goes back
  to the list. A link to another file (`[guide](docs/guide.md#usage)`, a PDF's link to another
  PDF) opens it in `clv`, at the place it names, and `Backspace` comes back to the document; only a regular
  file or a folder is opened. A web address (`http`, `https` and `mailto` only, checked for hidden
  characters, and never a `mailto` that would attach a file) opens in your browser or mail app,
  the status line naming it; over SSH it is copied to your clipboard instead. `F` labels the links
  and copies the address of the one chosen. A link that would run a script or start a program is
  never followed, and says what it is. The labels are drawn over the page, which is never rendered again for them: at their
  links' own places directly in kitty, Ghostty and WezTerm, and as capitals over the page's cells
  inside tmux and in text cells.
- `o` opens the file you are reading in the app the desktop opens it with (`open` on macOS,
  `xdg-open` on Linux and the BSDs), without waiting for it, the status line saying how it went;
  in a list, the tile chosen, a folder in the file manager. A file whose real name doesn't say what
  `clv` showed it as isn't opened, nor one with no file of its own (in an archive, through a pipe or
  `/dev/stdin`), nor anything over SSH.
- A Mermaid diagram shown by itself follows the paper, as Markdown does: on a terminal with a dark
  background it is drawn in Mermaid's dark theme on the terminal's own colour, where it was a white
  rectangle; `D` turns it, in a list too, and `--theme auto|light|dark` says how it starts.
  `--help` lists `--theme` under Mermaid diagrams too.
- `/` in a file's pages searches its text: a PDF's, a spreadsheet's, through the PDF it prints
  to, and a Word document's, an OpenDocument text's, an RTF's, Markdown's and HTML's, their body a
  paragraph at a time, so that a word hyphenated at a line's end, or a paragraph running onto the
  next page, is found whole; and their search outlives their being laid out again. The status line counts the matches as you type (`/word 17…`), `Enter` goes to the first from
  the top of the screen and keeps the search, `n` goes to the next match and `N` or `p` to the one
  before (`3n` three on, `3p` three back), and `Esc` clears it. The matches on screen are tinted, the one you are on in
  another colour. The text is read when `/` is pressed, in a process of its
  own held to its time and memory, so the keys never wait on it and a page made to cost too much
  is left unread, the status line saying which. `/` only said that it filters lists. A picture or
  a drawing says it has no text to search.
- Mermaid diagrams (`.mmd`, `.mermaid`): each one page, drawn by merman as Mermaid 12 draws it, on
  white and as sharp as a drawing. A `.mmd` that is MultiMarkdown is left alone. merman runs in a process of its
  own held to its time and memory, and a diagram is drawn once however often it is opened: a list's
  tile, then its page, or a Markdown or HTML document's picture (`![a flow](flow.mmd)`).
- A ` ```mermaid ` block in Markdown shows as its diagram, as on GitHub, where it showed as code,
  and so does HTML's `<pre>` that says it is Mermaid's (`<pre><code class="language-mermaid">`,
  GitHub's `<pre lang="mermaid">`, pandoc's `<pre class="mermaid">`), an epub's chapters included:
  drawn as a document's pictures are, and through a pipe or from an archive too, since its text
  comes with the document. A block that can't be drawn stays code, and the first page says how
  many did. `clv --help` lists the languages drawn, beside each format's extensions; a block in any
  other stays code, ` ```svg ` included. `s` shows a document's blocks as code, to read or search a
  diagram's source, and again draws them; `--fences code` starts that way. On dark paper a block is
  drawn in Mermaid's dark theme, on the paper's colour, and `D` turns it with the page; so is a
  diagram a document shows by path (`![a flow](flow.mmd)`).
- Emacs's keys beside `less`'s and `vi`'s: `Ctrl-V` and `Alt-V` go a screen down and up,
  `Ctrl-N` and `Ctrl-P` are `j` and `k`, and in a list `Ctrl-F`, `Ctrl-B`, `Ctrl-N` and `Ctrl-P`
  go to the tile after, before, below and above. `Alt-V` needs a terminal that sends Alt or Option
  as `ESC` (in kitty on macOS, `macos_option_as_alt yes`). `Ctrl-L` still renders again.
- A number, then `Home`, goes to that page or tile, as a number and `g` do.

### Changed

- An archive's folder in a list has a zipper down its front and a plate at its corner saying which
  kind it is (`ZIP`, `TAR`, or `TGZ`, `TBZ`, `TXZ` for a compressed tar), where it was tied up
  with tape and a bow.
- The pager keeps up to 256 MiB of pages ready in the terminal, where it kept 192 MiB: in a large
  window, four of the largest pages where there were three.
- A PDF of more than 100,000 pages is refused, saying how many it has. A file of a few megabytes
  could name a million pages and take several gigabytes to open.
- Inside tmux, a page turned no longer flashes the screen blank before the next page shows.
- PDFs are drawn by a newer pdfcraft, and spreadsheets printed by a newer gridcraft, with their
  fixes since. A PDF's page warns of an image whose colour table is malformed, and of a Type 3
  font without its widths. A spreadsheet's Arabic is drawn where Noto Sans Arabic is installed,
  where it was blank.
- **Keys changed.** `d` and `u` go a screen down and up, as `space` and `b` do. Dark and light
  paper is `D`, where it was `d`. `u` no longer goes back: `Backspace` does, and `Esc`, in a
  file's pages, in a list, through the links followed and while a folder is being opened.
- `Alt` and a character, from a terminal that sends Alt or Option as `ESC`, is no longer read as
  `Esc` and then that character, which went back or quit: one the pager has no use for does
  nothing. Alt with `Enter` or with a `Ctrl` key is still read as `Esc` and then that key.
  `Alt-]` and `Alt-_` do nothing.

## 0.4.0 (2026-11-10)

### Added

- An SVG drawing's HTML labels (`<foreignObject>`, which tldraw, draw.io and Mermaid label their
  drawings with) are drawn, by Blitz, over the drawing, in the drawing's styles and the fonts it
  embeds; draw.io's fallbacks ("[Not supported by viewer]", "Text is not SVG - cannot display")
  aren't. A drawing showed them without their text, or with those fallbacks. Blitz runs in a
  process of its own, held to its time and memory: past either, the drawing's labels are left out
  with a warning and the drawing drawn without them; what the labels may cost before it is
  bounded, and a label past it left out with a warning. A list's tiles show drawings without
  their labels; opening one shows them. The labels' system fonts are the ones the drawing's own
  text has, found the same way on every system. A label whose text sits directly in a
  `display: table` box (Mermaid's edge labels) is drawn, which Blitz alone would leave blank. A
  build without the `svg-html` feature says how many labels it didn't draw.

- Markdown and HTML pages are the window's size, as on an e-reader: as tall as the pages area and as
  wide, or two side by side like an open book where the window holds two pages of 60 characters, a
  character of code to a cell. They were US Letter pages fitted to the window. A list's tiles are
  previews on a portrait page. When the window changes size, the document is laid out again for it
  once the size has held for half a second, the status line saying `laying out…` meanwhile; inside
  tmux, the pane is the window.
- Markdown and HTML have a font size: `+` and `-` make the text 10% larger or smaller, from 50% to
  400%, laying the document out again on pages still the window's size, `150+` to 150%, `0+` back to
  100%; `--font N` says where to start. On these files the keys are the font size, not the zoom, which
  a page the screen's size has no use for; everywhere else they zoom as before, and `?` says which. The
  status line shows the size when it isn't 100%.
- Markdown and HTML reflow to a width: `[` and `]` lay the document out again 4 characters a line
  narrower or wider, `72]` to 72, `0]` back to the window's, from 20 up to the longest line the window
  holds, with `window` among the steps; `--width window|N` says where to start, and a width the window
  doesn't hold is kept and laid out at the window's. The paragraph at the top of the screen stays on
  the page you land on. The status line shows the width when it isn't the window's. Only the document
  on screen reflows: a list's tiles keep their layout, and a document opened from the list after a
  change is laid out at the new width.
- `,` and `.` set the pages to a row on any file, as `-` and `+` zoom: one more, one fewer, then the
  width; `3.` sets three, as many as the window takes, and `0.` goes back to `auto`. In a list they set
  the tiles to a row, `.` stopping at one. They are the pages to a row on a Markdown or HTML file too,
  where `+` and `-` are its font size.
- Markdown and HTML in columns: `3.` (or `--per-row 3`) lays the document out again on three pages
  side by side, each a third of the window wide and as tall, the text at its font size; `.` stops at
  one. A count and a width you type both say how wide a page is, so the last you set wins: `3.` puts the
  width back to `window`, `72]` the count back to `auto`. `--width 72` with `--per-row 3` lays out at
  the width, with a warning. Printed, `--per-row 3` prints three-column pages.
- Markdown and HTML margins: `}` and `{` widen or narrow the side margins a character at a time, from 0
  to 20 characters of code, `5}` to 5, `0}` back to 3; `--margin N` says where to start. At the window's
  width they shorten the line; at a width of your own the page grows by them, and a margin wider than
  the page takes is laid out at the most it does, the text at its size (`margin 12 (6)`). The status
  line shows the margin when it isn't 3, and a font size laid out smaller than asked, 100% too, as
  `font 100% (80%)`.
- Homebrew, on macOS or Linux: `brew install dobladez/tap/clv`, and `brew upgrade clv` for each new
  version. No `xattr` step on macOS.
- A `clv` built from source between releases says which commit in `--help` and `--version`:
  `0.3.0+50.g3f677cb` is 50 commits past 0.3.0, at commit `3f677cb`, with `.dirty` after it when built
  with changes not committed. A release still says `0.3.0`.

### Changed

- A number being typed fills the status line with the keys that take it on this file, `7: g page · .
  per row`, and on a Markdown or HTML file `+ font · ] width · } margin` too; in a list `Enter tile`. It
  said `go to page 7`, though `,` `.` and the documents' keys take the number as well.
- Markdown and HTML side margins are 3 characters of code, from 2: a window 100 columns wide puts 94
  characters on a line, and a book of two pages needs 134 columns.
- `--zoom` is now `--per-row auto|width|1-8`, since it sets a list's tiles to a row too. `--zoom` is
  still taken, with a warning, and will go in a later release.
- `--help` lists `--theme` among the documents' options, as it comes with them; it is still taken
  with any file. A `clv` built without documents has no `--theme` and no `d`.

## 0.3.0 (2026-11-04)

### Changed

- A list shows at once, however long it is. A PDF, a document, a drawing or a spreadsheet is opened
  only when its tile nears the screen, and the keys keep working meanwhile. 518 Markdown files took
  about 4 s to show anything, and now take about 0.1 s on an M3 Max.
- Enter on a file still opening says `opening notes.md…` until it can go in, and Esc stops waiting.
- A PDF or a document that turns out not to open keeps its tile, marked `! name`, and says why when
  chosen, so nothing moves under you. It used to be left out, with a warning before anything showed;
  one never reached now says nothing. A broken picture is still left out with a warning.

## 0.2.0 (2026-11-03)

### Added

- Markdown and HTML, laid out into pages, with a look of their own. An epub's chapters open from its
  list. The pictures they refer to show, each drawn as clv would show it; nothing is fetched, so a
  picture at a URL shows as its alt text.
- Dark pages: Markdown and HTML start light on dark on a dark terminal, on the terminal's own colour.
  `d` turns them, and `--theme auto|light|dark` says how they start.
- Terminals without the graphics protocol: pages in text cells, with a warning, where `clv` used to stop
  with an error. `--protocol blocks` or `--protocol ascii` ask for them anywhere, a pipe too.

### Changed

- Newer versions of the PDF, Word and spreadsheet renderers.

## 0.1.1 (2026-11-02)

### Changed

- `--help` shows an icon beside its first lines, heads its options, and ends with a link to the manual.
  The keys leave it: `?` in the pager and the manual list them.

## 0.1.0 (2026-10-31)

The first release: PDFs, images, SVG drawings, Word documents, spreadsheets, and zip and tar archives,
through the kitty graphics protocol in kitty, Ghostty and WezTerm, inside tmux too. A pager over their
pages, and lists of tiles for several files, a directory or an archive.
