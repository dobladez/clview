//! Converters, `src/source/convert.rs`, through the viewer: a format shown through a program the
//! config names, its output shown by the backend that opens it, the program's failures said, its
//! limits, and the config's tables read and refused where they don't belong. The programs are fakes
//! (`cat`, `sh`), so the tests run wherever a shell does.
#![cfg(all(unix, feature = "convert", feature = "svg"))]

use std::path::{Path, PathBuf};
use std::process::Output;

use crate::view::{images, text, tmp, view_with};

/// An SVG drawing of one colour, `fill`, 40 × 20.
fn drawing(fill: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="{fill}"/></svg>"#)
}

/// `bytes` written as `name` in the test's own directory.
fn written(test: &str, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
    let path = tmp(test, name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// A config of `text`, for the test `test`: its `XDG_CONFIG_HOME`.
fn home(test: &str, text: &str) -> PathBuf {
    crate::bin::config_home(test, &format!("autosave-to = false\n{text}"))
}

/// `clv path args…` with the config at `home`, through a pipe.
fn shown(home: &Path, path: &Path, args: &[&str]) -> Output {
    view_with(path, &[&["--protocol", "kitty"], args].concat(), &[("XDG_CONFIG_HOME", home.to_str().unwrap())])
}

/// The colour of the middle of each picture `out` printed, which must have succeeded without a word.
fn colours(out: &Output) -> Vec<[u8; 4]> {
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    let middle = |png: &[u8]| {
        let picture = image::load_from_memory(png).unwrap().into_rgba8();
        picture.get_pixel(picture.width() / 2, picture.height() / 2).0
    };
    images(&out.stdout).iter().map(|drawn| middle(&drawn.png)).collect()
}

/// What `clv` said on stderr, which must have refused, printing nothing.
fn refused(out: &Output) -> String {
    assert!(!out.status.success() && out.stdout.is_empty(), "{}", text(&out.stderr));
    text(&out.stderr)
}

/// A config's converter of `.sketch` files, which run `run`.
fn sketch(run: &str) -> String {
    format!("[tool.Sketch]\nextensions = [\"sketch\"]\nrun = {run}\n")
}

const RED: [u8; 4] = [255, 0, 0, 255];
/// The color of a notice card's band.
const NOTICE: [u8; 4] = [221, 230, 240, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
/// The fake `tectonic`'s drawing ([`crate::view_pager::fake_tectonic`]).
#[cfg(feature = "word")]
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// A file of a converter's is shown as what its command writes, by the backend that opens that by
/// its first bytes: fed on stdin, given by `{in}`, written to `{out}`; and its extension matched in
/// any case.
#[test]
fn convert_a_file_is_shown_as_what_its_command_writes() {
    let file = written("convert-shown", "red.Sketch", drawing("red"));
    for run in [r#"["cat"]"#, r#"["cat", "{in}"]"#, r#"["sh", "-c", "cat \"$0\" > \"$1\"", "{in}", "{out}"]"#] {
        let home = home("convert-shown", &sketch(run));
        assert_eq!(colours(&shown(&home, &file, &[])), [RED], "{run}");
    }
}

/// A reader's converter is asked before the backends built in: one of `.svg` files wins over the
/// SVG backend, and what it writes, an SVG too, is shown by that backend.
#[test]
fn convert_a_readers_converter_wins_over_a_backend_built_in() {
    let file = written("convert-wins", "red.svg", drawing("red"));
    let blue = written("convert-wins", "blue.out", drawing("blue"));
    assert_eq!(colours(&shown(crate::bin::shared_config_home(), &file, &[])), [RED]);
    let run = format!(r#"["cat", "{}"]"#, blue.display());
    let home = home("convert-wins", &format!("[tool.Inverted]\nextensions = [\"svg\"]\nrun = {run}\n"));
    assert_eq!(colours(&shown(&home, &file, &[])), [BLUE]);
}

/// With `starts-with`, a converter takes only the files that start with one of its strings, and
/// leaves the others to the backends built in. A string alone is refused, with its file and line.
#[test]
fn convert_starts_with_is_a_list_of_which_one_must_match() {
    let file = written("convert-starts", "red.svg", drawing("red"));
    let other = written("convert-starts", "other.svg", format!("<?xml version=\"1.0\"?>\n{}", drawing("red")));
    let blue = written("convert-starts", "blue.out", drawing("blue"));
    let run = format!(r#"["cat", "{}"]"#, blue.display());
    let home = home_starting("convert-starts", &run, r#"["<!--", "<svg xmlns"]"#);
    assert_eq!(colours(&shown(&home, &file, &[])), [BLUE], "the second matches");
    assert_eq!(colours(&shown(&home, &other, &[])), [RED], "none matches: the SVG backend's");
    let string = home_starting("convert-starts-string", &run, r#""<svg xmlns""#);
    let said = refused(&shown(&string, &file, &[]));
    assert!(said.contains("config.toml:4: tool.Inverted: starts-with: expected an array of 1 to 64 strings"), "{said}");
}

/// [`home`] for `.svg` files that start with `starts`, as TOML writes it, run through `run`.
fn home_starting(test: &str, run: &str, starts: &str) -> PathBuf {
    home(test, &format!("[tool.Inverted]\nextensions = [\"svg\"]\nstarts-with = {starts}\nrun = {run}\n"))
}

/// `drawing(fill)` gzipped, as `name` in the test's own directory.
#[cfg(feature = "tar")]
fn gzipped(test: &str, name: &str, fill: &str) -> PathBuf {
    let path = tmp(test, name);
    let mut gzip =
        std::process::Command::new("gzip").arg("-c").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut gzip.stdin.take().unwrap(), drawing(fill).as_bytes()).unwrap();
    std::fs::write(&path, gzip.wait_with_output().unwrap().stdout).unwrap();
    path
}

/// An extension may have parts, and the converter whose extension matches more of the name wins:
/// `1.gz` over the tar backend, which opens a gzipped file, and over a converter of `gz`, though
/// that one's table comes first.
#[cfg(feature = "tar")]
#[test]
fn convert_the_longest_extension_wins_over_tar_and_a_shorter_one() {
    let (page, plain) = (gzipped("convert-longest", "ls.1.gz", "red"), gzipped("convert-longest", "notes.gz", "red"));
    let cat = |fill: &str| format!(r#"["cat", "{}"]"#, written("convert-longest", &format!("{fill}.out"), drawing(fill)).display());
    let man = format!("[tool.man]\nextensions = [\"1.GZ\"]\nrun = {}\n", cat("blue"));
    let home_man = home("convert-longest", &man);
    assert_eq!(colours(&shown(&home_man, &page, &[])), [BLUE], "1.gz over tar");
    assert_eq!(colours(&shown(&home_man, &plain, &[])), [RED], "a lone .gz is tar's");
    let both = home("convert-longest-both", &format!("[tool.gzip]\nextensions = [\"gz\"]\nrun = {}\n{man}", cat("lime")));
    assert_eq!(colours(&shown(&both, &page, &[])), [BLUE], "1.gz over gz");
    assert_eq!(colours(&shown(&both, &plain, &[])), [[0, 255, 0, 255]], "gz over tar");
}

/// A file with no path of its own, in a zip, is given to `{in}` as a temporary file with the whole
/// extension that matched: `ls.1.gz` as `in.1.gz`, not `in.gz`, for a program that goes by it.
#[cfg(feature = "zip")]
#[test]
fn convert_the_file_for_in_keeps_the_extension_that_matched() {
    use std::io::Write as _;
    let named = tmp("convert-in-named", "named.log");
    let _ = std::fs::remove_file(&named);
    let blue = written("convert-in-named", "blue.out", drawing("blue"));
    let run = format!(r#"["sh", "-c", "basename \"$0\" >> {}; cat {}", "{{in}}"]"#, named.display(), blue.display());
    let home = home("convert-in-named", &format!("[tool.man]\nextensions = [\"gz\", \"1.gz\"]\nrun = {run}\n"));
    let archive = tmp("convert-in-named", "pages.zip");
    let mut zip = ::zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
    zip.start_file("ls.1.gz", ::zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(b"not gzip at all").unwrap();
    zip.finish().unwrap();
    let out = shown(&home, &archive, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(std::fs::read_to_string(&named).unwrap(), "in.1.gz\n");
}

/// A command that fails is said with how it ended and its stderr's first lines; a program that isn't
/// there by its name; and output that no backend opens, with the converter's name.
#[test]
fn convert_a_failure_is_said_with_its_stderr() {
    let file = written("convert-failed", "a.sketch", drawing("red"));
    let said = |run: &str| refused(&shown(&home("convert-failed", &sketch(run)), &file, &[]));
    let failed = said(r#"["sh", "-c", "echo 'bad input' >&2; echo more >&2; exit 3"]"#);
    assert!(failed.contains("a.sketch: sh failed (exit status 3): bad input; more"), "{failed}");
    // Its supervisor ends as it did, by its signal too.
    let killed = said(r#"["sh", "-c", "echo 'terminated' >&2; kill -TERM $$"]"#);
    assert!(killed.contains("a.sketch: sh failed (killed by signal 15): terminated"), "{killed}");
    let missing = said(r#"["clv-no-such-converter", "{in}"]"#);
    let line = "a.sketch: \"clv-no-such-converter\" is not installed. clv shows Sketch files by running \"clv-no-such-converter\", and can't find it on your PATH.";
    assert!(missing.contains(line), "{missing}");
    let unknown = said(r#"["echo", "hello"]"#);
    assert!(unknown.contains("what echo wrote is no format clv shows (the external tool Sketch in [tool.Sketch])"), "{unknown}");
}

/// A program named without a `/` is run from where clv found it on `PATH`'s absolute directories,
/// never looked up again: with `.` first in `PATH`, a program of that name beside the input, in the
/// directory the command runs in, is never run.
#[test]
fn convert_a_program_beside_the_input_is_never_run() {
    use std::os::unix::fs::PermissionsExt as _;
    let script = |dir: &Path, fill: &str| {
        std::fs::create_dir_all(dir).unwrap();
        let drawing = written("convert-beside", &format!("{fill}.out"), drawing(fill));
        let program = dir.join("clv-sketch-program");
        std::fs::write(&program, format!("#!/bin/sh\ncat '{}'\n", drawing.display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let (input, found) = (tmp("convert-beside", "input"), tmp("convert-beside", "bin"));
    script(&input, "blue");
    script(&found, "red");
    let file = input.join("a.sketch");
    std::fs::write(&file, "anything").unwrap();
    let home = home("convert-beside", &sketch(r#"["clv-sketch-program"]"#));
    let path = format!(".:{}:{}", found.display(), crate::bin::SYSTEM_PATH);
    let out = view_with(&file, &["--protocol", "kitty"], &[("XDG_CONFIG_HOME", home.to_str().unwrap()), ("PATH", &path)]);
    assert_eq!(colours(&out), [RED]);
}

/// The files the command writes are capped by the system at 128 MiB and a byte (`RLIMIT_FSIZE`),
/// so a fast writer can't fill the disk between two looks at `{out}`: `ulimit -f` says so, in blocks
/// of 512 bytes or of 1024, as the shell counts them (macOS's `sh` the second).
#[test]
fn convert_the_files_a_command_writes_are_capped() {
    let said = tmp("convert-fsize", "ulimit.log");
    let _ = std::fs::remove_file(&said);
    let red = written("convert-fsize", "red.out", drawing("red"));
    let run = format!(r#"["sh", "-c", "ulimit -f > '{}'; cat '{}'"]"#, said.display(), red.display());
    assert_eq!(colours(&shown(&home("convert-fsize", &sketch(&run)), &written("convert-fsize", "a.sketch", "x"), &[])), [RED]);
    let blocks = std::fs::read_to_string(&said).unwrap();
    assert!([(128u64 << 20) / 512, (128u64 << 20) / 1024].map(|n| n.to_string()).contains(&blocks.trim().to_owned()), "{blocks}");
}

/// The command runs without a terminal: it can't open `/dev/tty`, even with clv on one.
#[test]
fn convert_the_command_has_no_terminal() {
    if !crate::view_pager::pty_works() {
        return;
    }
    let file = written("convert-tty", "a.sketch", drawing("red"));
    let run = r#"["sh", "-c", "if (: < /dev/tty) 2>/dev/null; then echo has-a-terminal >&2; exit 1; fi; cat"]"#;
    let home = home("convert-tty", &sketch(run));
    let line = format!(
        "XDG_CONFIG_HOME='{}' '{}' '{}' --protocol kitty --no-pager > /dev/null 2> '{}'; echo \"exit $?\"",
        home.display(),
        crate::bin::CLV,
        file.display(),
        tmp("convert-tty", "stderr").display()
    );
    // clv on a terminal, its output and stderr to files.
    let out = crate::bin::script(&format!("(: < /dev/tty) && {line}")).output().unwrap();
    let said = std::fs::read_to_string(tmp("convert-tty", "stderr")).unwrap_or_default();
    assert!(text(&out.stdout).contains("exit 0"), "{}: {said}", text(&out.stdout));
    assert!(!said.contains("has-a-terminal"), "{said}");
}

/// A list's files of a converter's are each converted once, as their tiles are wanted.
#[test]
fn convert_a_list_converts_each_file_once() {
    let dir = tmp("convert-list", "list");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, fill) in [("a", "red"), ("b", "blue"), ("c", "red")] {
        std::fs::write(dir.join(format!("{name}.sketch")), drawing(fill)).unwrap();
    }
    let counter = tmp("convert-list", "counter");
    let _ = std::fs::remove_file(&counter);
    let run = format!(r#"["sh", "-c", "echo \"$0\" >> '{}'; cat \"$0\"", "{{in}}"]"#, counter.display());
    let home = home("convert-list", &sketch(&run));
    let out = shown(&home, &dir, &[]);
    assert_eq!(colours(&out), [RED, BLUE, RED]);
    let ran = std::fs::read_to_string(&counter).unwrap();
    assert_eq!(ran.lines().count(), 3, "{ran}");
}

/// A `[tool]` table is refused in a file that the config imports, which holds options only, with
/// that file and the line; and a table that is wrong is said with the config and the line.
#[test]
fn convert_a_table_in_an_imported_file_is_refused_with_its_line() {
    let file = written("convert-imported", "a.sketch", drawing("red"));
    let importing = home("convert-imported", "import = [\"more.toml\"]\n");
    std::fs::write(importing.join("clv/more.toml"), format!("theme = \"dark\"\n\n{}", sketch(r#"["cat"]"#))).unwrap();
    let said = refused(&shown(&importing, &file, &[]));
    assert!(said.contains("more.toml:3: tool: an imported file holds options only"), "{said}");
    let wrong = home("convert-wrong", "[tool.Sketch]\nextensions = [\"sketch\"]\n\n[tool.Other]\nextensions = [\".x\"]\nrun = [\"cat\"]\n");
    let said = refused(&shown(&wrong, &file, &[]));
    assert!(said.contains("config.toml:2: tool.Sketch: run is missing"), "{said}");
}

/// `clv --help` with the config at `home`, which must succeed: its stdout and its stderr.
fn help(home: &Path, path: Option<&Path>) -> (String, String) {
    let mut command = crate::bin::clv();
    command.arg("--help").env("XDG_CONFIG_HOME", home).env("TERM", "dumb");
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let out = command.output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    (text(&out.stdout), text(&out.stderr))
}

/// The cells of the row of the external tool `name` in `--help`'s table: the first, where two
/// tools show one format.
fn row<'a>(help: &'a str, name: &str) -> Vec<&'a str> {
    help.lines().find(|line| line.starts_with(&format!("  {name} "))).map(|line| line.split_whitespace().collect()).unwrap_or_default()
}

/// The cells of the row of the external tool `name` that runs `program` in `--help`'s table.
fn row_of<'a>(help: &'a str, name: &str, program: &str) -> Vec<&'a str> {
    let mut rows = help.lines().map(|line| line.split_whitespace().collect::<Vec<_>>());
    rows.find(|cells| cells.first() == Some(&name) && cells.get(1) == Some(&program)).unwrap_or_default()
}

/// `--help` reads the config and lists its external tools, with their programs; with the config
/// wrong, it prints all the same, with a warning that names the file and the line.
#[test]
fn convert_help_lists_the_external_tools_of_the_config() {
    let (out, err) = help(&home("convert-help", &sketch(r#"["cat"]"#)), None);
    assert!(out.contains("External tools: Sketch"), "{out}");
    assert_eq!(row(&out, "Sketch"), ["Sketch", "cat", "yes", "your", "config", ".sketch"], "{out}");
    assert!(err.is_empty(), "{err}");
    let (out, err) = help(&home("convert-help-missing", &sketch(r#"["clv-no-program"]"#)), None);
    assert_eq!(row(&out, "Sketch"), ["Sketch", "clv-no-program", "no", "your", "config", ".sketch"], "{out}");
    assert!(err.is_empty(), "{err}");
    let (out, err) = help(&home("convert-help-wrong", "[tool.Sketch]\nrun = [\"cat\"]\n"), None);
    assert!(out.contains("General Options:") && !out.contains("Sketch"), "{out}");
    assert!(err.contains("warning: ") && err.contains("config.toml:2: tool.Sketch: extensions is missing"), "{err}");
    // A program's name is the config's, and reaches the terminal made printable.
    let (out, _) = help(&home("convert-help-raw", &sketch(r#"["clv-\u001b]0;owned\u0007"]"#)), None);
    assert!(row(&out, "Sketch").get(1).is_some_and(|program| program.starts_with("clv-")), "{out:?}");
    assert!(!out.contains('\u{1b}') && !out.contains('\u{7}'), "{out:?}");
}

/// A program's long path in a reader's table is cut, its end kept after a `…`, so that the columns
/// before the last stay within 80 columns with room for the last.
#[test]
fn convert_help_cuts_a_long_program_within_80_columns() {
    let program = format!("/{}/cat", ["a-directory-with-a-long-name"; 3].join("/"));
    let (out, err) = help(&home("convert-help-long", &sketch(&format!("[\"{program}\"]"))), None);
    assert!(err.is_empty(), "{err}");
    let table = out.get(out.find("External tools (").unwrap()..).unwrap();
    let table = table.get(..table.find("\n\n").unwrap()).unwrap();
    assert!(table.lines().all(|line| line.chars().count() <= 80), "{table}");
    let cut = row(&out, "Sketch");
    assert!(cut.get(1).is_some_and(|cell| cell.starts_with('…') && cell.ends_with("name/cat")), "{table}");
    assert_eq!(cut.get(2..), Some(&["no", "your", "config", ".sketch"][..]), "{table}");
}

/// `--help` reads the config that `--config` names, and none with `--no-config`, as a run does: the
/// table shows that file's tools, and not those of the reader's own config.
#[test]
fn convert_help_reads_the_config_given() {
    let own = home("convert-help-given-own", &sketch(r#"["cat"]"#));
    let given = tmp("convert-help-given", "given.toml");
    std::fs::write(&given, "[tool.Given]\nextensions = [\"given\"]\nrun = [\"cat\"]\n").unwrap();
    let help = |args: &[&str]| {
        let out = crate::bin::clv().arg("--help").args(args).env("XDG_CONFIG_HOME", &own).env("TERM", "dumb").output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        text(&out.stdout)
    };
    let out = help(&["--config", given.to_str().unwrap()]);
    assert_eq!(row(&out, "Given").first(), Some(&"Given"), "{out}");
    assert!(row(&out, "Sketch").is_empty(), "{out}");
    let out = help(&["--no-config"]);
    assert!(row(&out, "Sketch").is_empty() && row(&out, "Given").is_empty(), "{out}");
    let out = help(&[]);
    assert_eq!(row(&out, "Sketch").first(), Some(&"Sketch"), "{out}");
}

/// `--help`'s table of external tools fits 80 columns: one installed and approved, one installed
/// and not yet approved, one not installed, one of the config's own, whose files wrap within their
/// column.
#[cfg(unix)]
#[test]
fn convert_help_tables_the_external_tools_in_80_columns() {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = tmp("convert-help-table", "bin");
    std::fs::create_dir_all(&bin).unwrap();
    for program in ["dot", "plantuml"] {
        std::fs::write(bin.join(program), "#!/bin/sh\nexec cat\n").unwrap();
        std::fs::set_permissions(bin.join(program), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let extensions: Vec<String> = (1..=9).map(|n| format!("\"{n}\"")).chain((1..=9).map(|n| format!("\"{n}.gz\""))).collect();
    let config = format!("approve-tools = [\"graphviz\"]\n[tool.man]\nextensions = [{}]\nrun = [\"/bin/cat\"]\n", extensions.join(", "));
    let (out, err) = help(&home("convert-help-table", &config), Some(&bin));
    assert!(err.is_empty(), "{err}");
    let listed = "  External tools: man, Graphviz, PlantUML, D2, Typst, LilyPond, LaTeX, reStructuredText, Textile,\n                  MediaWiki, Jupyter, DocBook, OPML, AsciiDoc (see below)\n";
    assert!(out.contains(listed), "{out}");
    let table = out.get(out.find("External tools (").unwrap()..).unwrap();
    let table = table.get(..table.find("\n\n").unwrap()).unwrap();
    let wanted = "\
External tools (press A in the pager, or give
--approve-tools NAME, to approve one):
  Format            Program   Installed  Approved     Files
  man               /bin/cat  yes        your config  .1 .2 .3 .4 .5 .6 .7 .8 .9
                                                      .1.gz .2.gz .3.gz .4.gz
                                                      .5.gz .6.gz .7.gz .8.gz
                                                      .9.gz
  Graphviz          dot       yes        yes          .dot .gv ```dot
                                                      ```graphviz
  PlantUML          plantuml  yes        not yet      .puml .plantuml .pu
                                                      ```plantuml ```puml
  D2                d2        no         not yet      .d2 ```d2
  Typst             typst     no         not yet      .typ
  LilyPond          lilypond  no         not yet      .ly
  LaTeX             tectonic  no         not yet      .tex .latex
  reStructuredText  weavon    no         not yet      .rst
  LaTeX             weavon    no         not yet      .tex .latex
  Textile           weavon    no         not yet      .textile
  MediaWiki         weavon    no         not yet      .mediawiki .wiki
  Jupyter           weavon    no         not yet      .ipynb
  DocBook           weavon    no         not yet      .dbk
  OPML              weavon    no         not yet      .opml
  AsciiDoc          weavon    no         not yet      .adoc .asciidoc
  reStructuredText  pandoc    no         not yet      .rst
  LaTeX             pandoc    no         not yet      .tex .latex
  Textile           pandoc    no         not yet      .textile
  MediaWiki         pandoc    no         not yet      .mediawiki .wiki
  Jupyter           pandoc    no         not yet      .ipynb
  DocBook           pandoc    no         not yet      .dbk
  OPML              pandoc    no         not yet      .opml
  AsciiDoc          pandoc    no         not yet      .adoc .asciidoc";
    assert_eq!(table, wanted);
    assert!(table.lines().all(|line| line.chars().count() <= 80));
}

/// `--print-config` writes the converters as the config has them, then the presets, commented out,
/// and what it writes reads back. A table of the config with a preset's name, in another case,
/// takes that preset's place, so its example is left out.
#[test]
fn convert_print_config_writes_the_converters() {
    let sketch = "[tool.Sketch]\nextensions = [\"sketch\", \"sk.gz\"]\nstarts-with = [\"<svg\", \"<?xml\"]\nrun = [\"sh\", \"-c\", \"cat \\\"$0\\\"\", \"{in}\"]\nfences = [\"sketch\"]\ntime = 5\n";
    let plantuml = "[tool.plantuml]\nextensions = [\"puml\"]\nrun = [\"cat\"]\n";
    let home = home("convert-print", &format!("{sketch}{plantuml}"));
    let print = |home: &Path| {
        let printed = crate::bin::clv().arg("--print-config").env("XDG_CONFIG_HOME", home).output().unwrap();
        assert!(printed.status.success(), "{}", text(&printed.stderr));
        text(&printed.stdout)
    };
    let printed = print(&home);
    assert!(printed.contains(&format!("\n{sketch}# [tool.Graphviz]\n# extensions = [\"dot\", \"gv\"]\n")), "{printed}");
    assert!(printed.contains(&format!("\n# time = 10\n{plantuml}# [tool.D2]\n")), "{printed}");
    assert!(printed.contains("\n# [tool.D2]\n") && !printed.contains("[tool.PlantUML]"), "{printed}");
    let again = crate::bin::config_home("convert-print-again", &printed);
    assert_eq!(print(&again), printed, "read back, it prints the same");
    let file = written("convert-print", "a.sketch", drawing("red"));
    assert_eq!(colours(&shown(&again, &file, &[])), [RED]);
}

/// Of two tools that claim a file alike, the first in the config runs: the config that
/// `--print-config` writes, and the one that `--generate-config` writes beside the config, keep
/// their order, a tool with a preset's name first too.
#[test]
fn convert_print_config_keeps_which_of_two_tools_runs() {
    let cat = |fill: &str| format!(r#"["cat", "{}"]"#, written("convert-print-order", &format!("{fill}.out"), drawing(fill)).display());
    let file = written("convert-print-order", "a.sketch", drawing("green"));
    for (first, second, colour) in [("Graphviz", "Mine", RED), ("Mine", "Graphviz", RED), ("PlantUML", "Graphviz", RED)] {
        let config = format!(
            "[tool.{first}]\nextensions = [\"sketch\"]\nrun = {}\n[tool.{second}]\nextensions = [\"sketch\"]\nrun = {}\n",
            cat("red"),
            cat("blue")
        );
        let home = home("convert-print-order", &config);
        assert_eq!(colours(&shown(&home, &file, &[])), [colour], "{first}, {second}");
        let printed = crate::bin::clv().arg("--print-config").env("XDG_CONFIG_HOME", &home).output().unwrap();
        assert!(printed.status.success(), "{}", text(&printed.stderr));
        let again = crate::bin::config_home("convert-print-order-again", &text(&printed.stdout));
        assert_eq!(colours(&shown(&again, &file, &[])), [colour], "{first}, {second}: {}", text(&printed.stdout));
        let merged = crate::bin::clv().arg("--generate-config").env("XDG_CONFIG_HOME", &home).env("HOME", "/nonexistent").output().unwrap();
        assert!(merged.status.success(), "{}", text(&merged.stderr));
        let new = std::fs::read_to_string(home.join("clv/config.new.toml")).unwrap();
        std::fs::remove_file(home.join("clv/config.new.toml")).unwrap();
        let again = crate::bin::config_home("convert-print-order-again", &new);
        assert_eq!(colours(&shown(&again, &file, &[])), [colour], "{first}, {second}: {new}");
    }
}

/// What a converter writes is opened by its first bytes alone, never by the input's name: HTML
/// without a doctype that a converter of `.csv` files writes is no spreadsheet. Opened by its name,
/// it would be printed as a spreadsheet, whose PDF, under the same name, the converter would claim
/// again, and so on until the stack ran out.
#[cfg(feature = "sheet")]
#[test]
fn convert_what_a_converter_writes_is_never_opened_by_the_inputs_name() {
    let file = written("convert-named", "table.csv", "a,b\n1,2\n");
    let page = written("convert-named", "page.out", "<h1>Converted</h1>\n<p>words</p>\n");
    let home = home("convert-named", &format!("[tool.Table]\nextensions = [\"csv\"]\nrun = [\"cat\", \"{}\"]\n", page.display()));
    let said = refused(&shown(&home, &file, &[]));
    assert!(said.contains("table.csv (converted): what cat wrote is no format clv shows (the external tool Table in [tool.Table])"), "{said}");
}

/// What `clv` printed of the document at `path` with the config at `home`: its pages, and what it said.
#[cfg(feature = "word")]
fn pages(home: &Path, path: &Path) -> (Vec<image::RgbaImage>, String) {
    let out = shown(home, path, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    (images(&out.stdout).iter().map(|drawn| image::load_from_memory(&drawn.png).unwrap().into_rgba8()).collect(), text(&out.stderr))
}

/// How many of `page`'s pixels are `colour`.
#[cfg(feature = "word")]
fn count(page: &image::RgbaImage, colour: [u8; 4]) -> usize {
    page.pixels().filter(|pixel| pixel.0 == colour).count()
}

/// A config whose converter of `.sketch` files and ` ```sketch ` blocks runs `run`.
#[cfg(feature = "word")]
fn fenced(run: &str) -> String {
    format!("[tool.Sketch]\nextensions = [\"sketch\"]\nfences = [\"sketch\"]\nrun = {run}\n")
}

/// A Markdown document whose ` ```sketch ` block draws red and whose picture `g.sketch` draws blue.
#[cfg(feature = "word")]
fn document() -> String {
    format!("# Sketches\n\n```sketch\n{}\n```\n\nThen a picture.\n\n![blue](g.sketch)\n", drawing("red"))
}

/// A ` ```sketch ` block and a picture by path (`g.sketch`) in Markdown are drawn by the converter:
/// fed on stdin, or by `{in}`. A block has no file of its own, so `{in}` is a file of its text
/// written for the command, gone once it has run.
#[cfg(feature = "word")]
#[test]
fn convert_fence_a_block_and_a_picture_by_path_are_drawn_by_the_converter() {
    let file = written("convert-fence", "a.md", document());
    written("convert-fence", "g.sketch", drawing("blue"));
    let given = tmp("convert-fence", "given");
    let by_path = format!(r#"["sh", "-c", "echo \"$0\" >> '{}'; cat \"$0\"", "{{in}}"]"#, given.display());
    for run in [r#"["cat"]"#.to_owned(), by_path] {
        let _ = std::fs::remove_file(&given);
        let (drawn, said) = pages(&home("convert-fence", &fenced(&run)), &file);
        assert!(said.is_empty(), "{run}: {said}");
        let [page] = drawn.as_slice() else { panic!("{run}: {} pages", drawn.len()) };
        assert!(count(page, RED) > 100 && count(page, BLUE) > 100, "{run}: {} red, {} blue", count(page, RED), count(page, BLUE));
    }
    let given = std::fs::read_to_string(&given).unwrap();
    let paths: Vec<&str> = given.lines().collect();
    assert_eq!(paths.len(), 2, "{given}");
    assert!(paths.iter().any(|path| path.ends_with("/g.sketch")), "the picture's own file: {given}");
    let written = paths.iter().find(|path| !path.ends_with("/g.sketch")).unwrap();
    assert!(written.ends_with("/in.sketch") && !Path::new(written).exists(), "the block's file left: {written}");
}

/// A block's text, and a picture held in an archive, travel without a file of their own: drawn in
/// Markdown come through a pipe, and in a zip, the picture read from the zip, by `{in}` too.
#[cfg(feature = "word")]
#[test]
fn convert_fence_a_block_is_drawn_through_a_pipe_and_in_a_zip() {
    let home = home("convert-fence-piped", &fenced(r#"["sh", "-c", "cat \"$0\"", "{in}"]"#));
    let pipe = tmp("convert-fence-piped", "piped.md");
    let _ = std::fs::remove_file(&pipe);
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (to, contents) = (pipe.clone(), format!("```sketch\n{}\n```\n", drawing("red")));
    let writer = std::thread::spawn(move || std::fs::write(to, contents).unwrap());
    let (piped, said) = pages(&home, &pipe);
    writer.join().unwrap();
    assert!(said.is_empty(), "{said}");
    assert!(piped.len() == 1 && count(&piped[0], RED) > 100, "through a pipe");
    #[cfg(feature = "zip")]
    {
        use std::io::Write as _;
        let archive = tmp("convert-fence-piped", "docs.zip");
        let mut zip = ::zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        zip.start_file("readme.md", ::zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(document().as_bytes()).unwrap();
        zip.start_file("g.sketch", ::zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(drawing("blue").as_bytes()).unwrap();
        zip.finish().unwrap();
        // The zip's two files are its tiles, by name: the picture, then the document with both drawn.
        let (tiles, said) = pages(&home, &archive);
        assert!(said.is_empty(), "{said}");
        let counts: Vec<_> = tiles.iter().map(|tile| (count(tile, RED), count(tile, BLUE))).collect();
        assert!(matches!(counts.as_slice(), [(0, 1000..), (100.., 100..)]), "in a zip: {counts:?}");
    }
}

/// What a converter wrote runs no converter in turn: a document it made, HTML or Org, whose block
/// is in its own language shows that block as code, and the command runs once, for the file alone.
#[cfg(all(feature = "word", feature = "org"))]
#[test]
fn convert_fence_what_a_converter_wrote_runs_no_converter() {
    let html = "<!DOCTYPE html><html><body><p>Made.</p><pre><code class=\"language-loop\">again</code></pre></body></html>";
    let org = "# -*- mode: org -*-\nMade.\n\n#+begin_src loop\nagain\n#+end_src\n";
    for (name, made) in [("made.html", html), ("made.org", org)] {
        let made = written("convert-fence-loop", name, made);
        let counter = made.with_file_name("counter");
        let _ = std::fs::remove_file(&counter);
        let config = format!(
            "[tool.Loop]\nextensions = [\"loop\"]\nfences = [\"loop\"]\nrun = [\"sh\", \"-c\", \"echo run >> '{}'; cat '{}'\"]\n",
            counter.display(),
            made.display()
        );
        let file = written("convert-fence-loop", "a.loop", "anything");
        let out = shown(&home("convert-fence-loop", &config), &file, &[]);
        assert!(out.status.success(), "{name}: {}", text(&out.stderr));
        assert_eq!(images(&out.stdout).len(), 1, "{name}: the document's page");
        assert_eq!(std::fs::read_to_string(&counter).unwrap().lines().count(), 1, "{name}: one run");
    }
}

/// A document that a tool wrote compressed alone, a gzip of HTML, keeps the mark through its
/// unpacking: its block in the tool's own language shows as code, and the command runs once.
#[cfg(all(feature = "word", feature = "tar"))]
#[test]
fn convert_fence_a_document_a_tool_wrote_gzipped_runs_no_tool() {
    let html = "<!DOCTYPE html><html><body><p>Made.</p><pre><code class=\"language-loop\">again</code></pre></body></html>";
    let made = written("convert-fence-gzip", "made.html", html);
    let counter = made.with_file_name("counter");
    let _ = std::fs::remove_file(&counter);
    let config = format!(
        "[tool.Loop]\nextensions = [\"loop\"]\nfences = [\"loop\"]\nrun = [\"sh\", \"-c\", \"echo run >> '{}'; gzip -c '{}'\"]\n",
        counter.display(),
        made.display()
    );
    let file = written("convert-fence-gzip", "a.loop", "anything");
    let out = shown(&home("convert-fence-gzip", &config), &file, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(images(&out.stdout).len(), 1, "the document's page");
    assert_eq!(std::fs::read_to_string(&counter).unwrap().lines().count(), 1, "one run");
}

#[cfg(feature = "word")]
const LIME: [u8; 4] = [0, 255, 0, 255];

/// A config whose tool of `.page` files writes each as it is, and whose tool of `.sketch` files
/// writes each without its first line ([`sketched`]), after a line in `counter` for each run.
#[cfg(feature = "word")]
fn paged(counter: &Path) -> String {
    format!(
        "[tool.Page]\nextensions = [\"page\"]\nrun = [\"cat\"]\n\n[tool.Sketch]\nextensions = [\"sketch\"]\nrun = [\"sh\", \"-c\", \"echo run >> '{}'; sed 1d\"]\n",
        counter.display()
    )
}

/// A `.sketch` file that only its tool ([`paged`]) can draw, in `fill`: a drawing after a line that
/// makes it no drawing as it is, so that no backend opens it by its first bytes.
#[cfg(feature = "word")]
fn sketched(fill: &str) -> String {
    format!("a sketch\n{}", drawing(fill))
}

/// An HTML document whose pictures are `pictures`, by path.
#[cfg(feature = "word")]
fn page_of(pictures: &[&str]) -> String {
    let pictures: String = pictures.iter().map(|path| format!("<p><img src=\"{path}\" alt=\"\"></p>")).collect();
    format!("<!DOCTYPE html><html><body><p>Made.</p>{pictures}</body></html>")
}

/// A document that an external tool writes draws its pictures by path from beside the tool's input,
/// `..` included, as a Markdown document on disk does. A picture that only an external tool could
/// draw is not shown, and its tool doesn't run: a program made the document.
#[cfg(feature = "word")]
#[test]
fn convert_a_document_a_tool_wrote_draws_the_pictures_beside_its_input() {
    let docs = tmp("convert-beside-made", "docs");
    std::fs::create_dir_all(&docs).unwrap();
    let file = docs.join("a.page");
    std::fs::write(&file, page_of(&["blue.svg", "../red.svg", "lime.sketch"])).unwrap();
    std::fs::write(docs.join("blue.svg"), drawing("blue")).unwrap();
    std::fs::write(docs.join("lime.sketch"), sketched("lime")).unwrap();
    written("convert-beside-made", "red.svg", drawing("red"));
    let counter = tmp("convert-beside-made", "counter");
    let _ = std::fs::remove_file(&counter);
    let (drawn, _) = pages(&home("convert-beside-made", &paged(&counter)), &file);
    let [page] = drawn.as_slice() else { panic!("{} pages", drawn.len()) };
    assert!(count(page, BLUE) > 100, "the picture beside the input: {} blue", count(page, BLUE));
    assert!(count(page, RED) > 100, "the picture a directory up: {} red", count(page, RED));
    assert_eq!(count(page, LIME), 0, "a picture that only a tool could draw");
    assert!(!counter.exists(), "the tool ran for a picture: {:?}", std::fs::read_to_string(&counter));
    // The tool does draw that picture where no program made the document: the color is its own.
    let markdown = written("convert-beside-made", "by-hand.md", "![](docs/lime.sketch)\n");
    let (drawn, _) = pages(&home("convert-beside-made", &paged(&counter)), &markdown);
    assert!(drawn.len() == 1 && count(&drawn[0], LIME) > 100, "a Markdown document's picture through the tool");
}

/// A tool's input from a pipe has nothing beside it, so the document made of it draws no picture
/// by path, though one of that name is in the pipe's directory. An input held in a zip has the
/// zip beside it: the document's picture is read from there.
#[cfg(feature = "word")]
#[test]
fn convert_a_document_a_tool_wrote_from_a_pipe_draws_no_picture_and_in_a_zip_the_zips() {
    let counter = tmp("convert-beside-held", "counter");
    let home = home("convert-beside-held", &paged(&counter));
    written("convert-beside-held", "blue.svg", drawing("blue"));
    let pipe = tmp("convert-beside-held", "piped.page");
    let _ = std::fs::remove_file(&pipe);
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (to, contents) = (pipe.clone(), page_of(&["blue.svg"]));
    let writer = std::thread::spawn(move || std::fs::write(to, contents).unwrap());
    let (piped, _) = pages(&home, &pipe);
    writer.join().unwrap();
    assert!(piped.len() == 1 && count(&piped[0], BLUE) == 0, "through a pipe: {} blue", count(&piped[0], BLUE));
    #[cfg(feature = "zip")]
    {
        use std::io::Write as _;
        let archive = tmp("convert-beside-held", "docs.zip");
        let mut zip = ::zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        zip.start_file("a.page", ::zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(page_of(&["red.svg"]).as_bytes()).unwrap();
        zip.start_file("red.svg", ::zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(drawing("red").as_bytes()).unwrap();
        zip.finish().unwrap();
        // The zip's two files are its tiles, by name: the document with its picture, then the picture.
        let (tiles, _) = pages(&home, &archive);
        let counts: Vec<_> = tiles.iter().map(|tile| count(tile, RED)).collect();
        assert!(matches!(counts.as_slice(), [document, picture] if *document >= 100 && *picture >= 1000), "in a zip: {counts:?}");
    }
}

/// The supervisor opens the file it feeds a tool only if it is a regular file, never through a link
/// and never waiting on a FIFO, whose open would block until a writer came.
#[test]
fn convert_run_capped_feeds_a_regular_file_alone() {
    let fifo = tmp("convert-run-capped-fifo", "in.fifo");
    let _ = std::fs::remove_file(&fifo);
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let link = fifo.with_file_name("in.link");
    let _ = std::fs::remove_file(&link);
    let file = written("convert-run-capped-fifo", "in.svg", drawing("red"));
    std::os::unix::fs::symlink(&file, &link).unwrap();
    for refused in [&fifo, &link] {
        // Its lifeline held open, as clv holds it.
        let mut supervisor = crate::bin::clv()
            .args(["--run-capped", "", refused.to_str().unwrap(), "cat"])
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while supervisor.try_wait().unwrap().is_none() {
            if std::time::Instant::now() > deadline {
                let _ = supervisor.kill();
                panic!("{}: the supervisor waits on it", refused.display());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let out = supervisor.wait_with_output().unwrap();
        assert!(!out.status.success() && text(&out.stderr).contains("no regular file"), "{}", text(&out.stderr));
    }
}

/// A program that `--run-capped` can't run is named on stderr made printable: an ESC in its name
/// never reaches the terminal.
#[test]
fn convert_run_capped_names_a_program_it_cant_run_printable() {
    // Its lifeline held open, as clv holds it: a lifeline that ends at once says that clv is gone,
    // and the supervisor that sees it first exits without a word.
    let mut supervisor = crate::bin::clv()
        .args(["--run-capped", "", "", "/no/such/\u{1b}]0;owned\u{7}program"])
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let lifeline = supervisor.stdin.take();
    let out = supervisor.wait_with_output().unwrap();
    drop(lifeline);
    assert!(!out.status.success());
    let said = text(&out.stderr);
    assert!(said.contains("/no/such/") && said.contains("program") && !said.contains('\u{1b}') && !said.contains('\u{7}'), "{said:?}");
}

/// clv killed with SIGKILL while an external tool runs, so that it cleans up nothing itself: the
/// supervisor that started the tool sees clv gone, kills the tool's processes and removes its
/// private directory.
#[test]
fn convert_clv_killed_leaves_no_command_and_no_directory() {
    let file = written("convert-killed", "a.sketch", drawing("red"));
    let temp = file.with_file_name("temp");
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    let started = file.with_file_name("started");
    let _ = std::fs::remove_file(&started);
    // A child left in the background, and the command itself, both asleep.
    let run = format!(r#"["sh", "-c", "sleep 1000043 & echo \"$1\" > '{}'; exec sleep 1000043", "sh", "{{out}}"]"#, started.display());
    let home = home("convert-killed", &format!("{}time = 300\n", sketch(&run)));
    let mut clv = crate::bin::clv()
        .args([file.to_str().unwrap(), "--protocol", "kitty"])
        .env("XDG_CONFIG_HOME", &home)
        .env("TMPDIR", &temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let sleeping = || {
        let ps = std::process::Command::new("ps").args(["-axo", "command="]).output().unwrap();
        String::from_utf8_lossy(&ps.stdout).lines().filter(|line| line.trim_start().starts_with("sleep 1000043")).count()
    };
    let waited = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what} never happened");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    waited("both asleep", &|| sleeping() == 2 && started.exists());
    let out = PathBuf::from(std::fs::read_to_string(&started).unwrap().trim());
    assert!(out.parent().unwrap().starts_with(&temp) && out.parent().unwrap().exists(), "{}", out.display());
    clv.kill().unwrap();
    let _ = clv.wait();
    waited("no sleep left", &|| sleeping() == 0);
    waited("no directory left", &|| std::fs::read_dir(&temp).unwrap().next().is_none());
}

/// clv killed after its tool has ended, before it has read `{out}` and removed its private
/// directory: stopped with SIGSTOP while the tool runs, then killed once the tool is done. The
/// directory goes all the same.
#[test]
fn convert_clv_killed_after_its_tool_ended_leaves_no_directory() {
    let file = written("convert-killed-after", "a.sketch", drawing("red"));
    let temp = file.with_file_name("temp");
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    let (started, done) = (file.with_file_name("started"), file.with_file_name("done"));
    let _ = std::fs::remove_file(&started);
    let _ = std::fs::remove_file(&done);
    let script = format!("echo \\\"$1\\\" > '{}'; sleep 1; cat > \\\"$1\\\"; touch '{}'", started.display(), done.display());
    let home = home("convert-killed-after", &sketch(&format!(r#"["sh", "-c", "{script}", "sh", "{{out}}"]"#)));
    let mut clv = crate::bin::clv()
        .args([file.to_str().unwrap(), "--protocol", "kitty"])
        .env("XDG_CONFIG_HOME", &home)
        .env("TMPDIR", &temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let waited = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what} never happened");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    waited("the tool started", &|| std::fs::read_to_string(&started).is_ok_and(|s| s.ends_with('\n')));
    let signal = |name: &str| assert!(std::process::Command::new("kill").args([name, &clv.id().to_string()]).status().unwrap().success());
    signal("-STOP");
    waited("the tool done", &|| done.exists());
    std::thread::sleep(std::time::Duration::from_millis(300));
    let out = PathBuf::from(std::fs::read_to_string(&started).unwrap().trim());
    assert!(out.exists(), "its output, unread: {}", out.display());
    clv.kill().unwrap();
    let _ = clv.wait();
    waited("no directory left", &|| std::fs::read_dir(&temp).unwrap().next().is_none());
}

/// An epub that a converter wrote runs no converter for what is in it, by itself: a picture whose
/// path a converter's extension ends, read from the book, and a block in a converter's language. The
/// book shows, and only its own converter runs.
#[cfg(all(feature = "word", feature = "epub"))]
#[test]
fn convert_an_epub_a_converter_wrote_runs_no_converter_for_its_pictures() {
    use crate::epub::{Mimetype, book_of, zipped};
    let chapter = "<h1>Made</h1><p><img src=\"../Images/p.sketch\" alt=\"p\"/></p><pre><code class=\"language-sketch\">again</code></pre>".to_owned();
    let book = zipped(&book_of(&[chapter], &[("OEBPS/Images/p.sketch", drawing("red").into_bytes())]), Mimetype::Stored);
    let made = written("convert-epub-made", "made.epub", book);
    let (book_runs, sketch_runs) = (made.with_file_name("book-runs"), made.with_file_name("sketch-runs"));
    let _ = std::fs::remove_file(&book_runs);
    let _ = std::fs::remove_file(&sketch_runs);
    let config = format!(
        "[tool.Book]\nextensions = [\"book\"]\nrun = [\"sh\", \"-c\", \"echo run >> '{}'; cat '{}'\"]\n[tool.Sketch]\nextensions = [\"sketch\"]\nfences = [\"sketch\"]\nrun = [\"sh\", \"-c\", \"echo run >> '{}'; cat\"]\n",
        book_runs.display(),
        made.display(),
        sketch_runs.display()
    );
    let file = written("convert-epub-made", "a.book", "anything");
    let out = shown(&home("convert-epub-made", &config), &file, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!images(&out.stdout).is_empty(), "the book's page");
    assert_eq!(std::fs::read_to_string(&book_runs).unwrap().lines().count(), 1, "the book's converter, once");
    assert_eq!(std::fs::read_to_string(&sketch_runs).unwrap_or_default(), "", "no converter for what is in it");
}

/// A block is converted by the converter that lists its language, even where another one, first
/// in the config, has the same extension: a ` ```blue ` block is blue, never what ` ```red `'s
/// converter makes of it.
#[cfg(feature = "word")]
#[test]
fn convert_fence_a_block_goes_to_the_converter_of_its_language() {
    let cat = |fill: &str| format!(r#"["cat", "{}"]"#, written("convert-fence-which", &format!("{fill}.out"), drawing(fill)).display());
    let config = format!(
        "[tool.Red]\nextensions = [\"sketch\"]\nfences = [\"red\"]\nrun = {}\n[tool.Blue]\nextensions = [\"sketch\"]\nfences = [\"blue\"]\nrun = {}\n",
        cat("red"),
        cat("blue")
    );
    let file = written("convert-fence-which", "a.md", "# Two\n\n```blue\nanything\n```\n");
    let (drawn, said) = pages(&home("convert-fence-which", &config), &file);
    assert!(said.is_empty(), "{said}");
    assert!(
        drawn.len() == 1 && count(&drawn[0], BLUE) > 100 && count(&drawn[0], RED) == 0,
        "{:?}",
        drawn.iter().map(|page| (count(page, RED), count(page, BLUE))).collect::<Vec<_>>()
    );
}

/// A block whose command fails is the code block it would have been, and the first page says so,
/// as for a block no backend draws.
#[cfg(feature = "word")]
#[test]
fn convert_fence_a_block_that_fails_is_left_as_its_code() {
    let file = written("convert-fence-failed", "a.md", format!("```sketch\n{}\n```\n", drawing("red")));
    let (failed, said) = pages(&home("convert-fence-failed", &fenced(r#"["sh", "-c", "exit 3"]"#)), &file);
    assert_eq!(said, "warning: page 1: one of its blocks could not be drawn, and is shown as its code\n");
    let code = written("convert-fence-failed", "b.md", format!("```text\n{}\n```\n", drawing("red")));
    let (shown, _) = pages(&home("convert-fence-failed", ""), &code);
    assert!(failed == shown, "not the code block it would have been");
}

/// `clv path args…` with the config at `home`, through a pipe, a fake `dot` first on `PATH`.
fn with_dot(home: &Path, path: &Path, args: &[&str]) -> Output {
    let fake = crate::view_pager::fake_dot("convert");
    let env = [("XDG_CONFIG_HOME", home.to_str().unwrap()), ("PATH", fake)];
    view_with(path, &[&["--protocol", "kitty"], args].concat(), &env)
}

/// Through a pipe, a Graphviz file is refused until the preset is approved, and the refusal names
/// the option: approved on the command line or in the config, it is shown. A reader's own table of
/// the preset's name takes its place, and runs without a question.
#[test]
fn approve_tool_through_a_pipe_a_preset_is_refused_until_it_is_allowed() {
    let graph = written("allow-piped", "g.dot", crate::view_pager::dot_text("red"));
    let said = refused(&with_dot(&home("allow-piped", ""), &graph, &[]));
    let refusal = "g.dot: \"dot\" is not approved yet. It shows Graphviz files: give --approve-tools graphviz, or press A in the pager.";
    assert_eq!(said, format!("clv: {refusal}\n"));
    assert_eq!(colours(&with_dot(&home("allow-piped", ""), &graph, &["--approve-tools", "Graphviz"])), [RED]);
    assert_eq!(colours(&with_dot(&home("allow-config", "approve-tools = [\"plantuml\", \"graphviz\"]\n"), &graph, &[])), [RED]);
    let blue = written("allow-piped", "blue.out", drawing("blue"));
    let own = format!("[tool.graphviz]\nextensions = [\"dot\"]\nrun = [\"cat\", \"{}\"]\n", blue.display());
    assert_eq!(colours(&with_dot(&home("allow-own", &own), &graph, &[])), [BLUE]);
    // Without its program on `PATH`, the preset still claims the file, and says what is missing.
    let plain = written("allow-piped", "t.dot", "digraph { a -> b }\n");
    let none = view_with(&plain, &["--protocol", "kitty"], &[("XDG_CONFIG_HOME", home("allow-none", "").to_str().unwrap()), ("PATH", "/nowhere")]);
    let line = "t.dot: \"dot\" is not installed. clv shows Graphviz files by running \"dot\", and can't find it on your PATH.";
    assert!(refused(&none).contains(line), "{}", text(&none.stderr));
}

/// A list's tile for a Graphviz file not yet approved is a notice card's band alone, larger: blue-gray,
/// with the sign and dark words on it, printed through a pipe beside the list's drawing.
#[test]
fn approve_tool_a_tile_that_asks_is_a_notice_card() {
    let list = tmp("approve-tile", "list");
    std::fs::create_dir_all(&list).unwrap();
    std::fs::write(list.join("a.dot"), crate::view_pager::dot_text("red")).unwrap();
    std::fs::write(list.join("b.svg"), drawing("blue")).unwrap();
    let out = with_dot(&home("approve-tile", ""), &list, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let tiles: Vec<image::RgbaImage> = images(&out.stdout).iter().map(|drawn| image::load_from_memory(&drawn.png).unwrap().into_rgba8()).collect();
    let [card, _] = tiles.as_slice() else { panic!("{} tiles", tiles.len()) };
    let all = card.pixels().count();
    let band = card.pixels().filter(|pixel| pixel.0 == NOTICE).count();
    let dark = card.pixels().filter(|pixel| pixel.0.iter().take(3).all(|c| *c < 80)).count();
    assert!(band * 10 > all * 6, "the band's color: {band} of {all}");
    assert!(dark * 100 > all, "the sign and the words: {dark} of {all}");
}

/// A preset claims a file by its name alone, which a container and a name outrank: a compound
/// file named `t.dot`, a Word 97-2003 template, stays Word's with Graphviz approved, and fails as
/// Word fails on it. A reader's own `[tool.Graphviz]` takes it all the same, by the config.
#[cfg(feature = "word")]
#[test]
fn approve_tool_a_preset_yields_a_compound_file_to_word() {
    let compound: Vec<u8> = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1].into_iter().chain(std::iter::repeat_n(0, 504)).collect();
    let template = written("allow-dot-word", "t.dot", &compound);
    let document = written("allow-dot-word", "t.doc", &compound);
    let approved = home("allow-dot-word", "approve-tools = [\"graphviz\"]\n");
    let as_word = refused(&with_dot(&approved, &document, &[]));
    let said = refused(&with_dot(&approved, &template, &[]));
    assert_eq!(said.replace("t.dot", "t.doc"), as_word, "as Word fails on it");
    assert!(!said.contains("Graphviz") && !said.contains("dot wrote"), "{said}");
    let blue = written("allow-dot-word", "blue.out", drawing("blue"));
    let own = home("allow-dot-own", &format!("[tool.Graphviz]\nextensions = [\"dot\"]\nrun = [\"cat\", \"{}\"]\n", blue.display()));
    assert_eq!(colours(&with_dot(&own, &template, &[])), [BLUE], "the reader's own table takes it");
}

/// A preset claims a file by its name, and a picture's signature in letters at the start of text is
/// only a mark: a Typst file that starts with "BM", as a bitmap does, is Typst's, which says that
/// its program is missing. A bitmap named `.typ` is still a picture: its signature, in a file with
/// a NUL, is its content.
#[cfg(feature = "image")]
#[test]
fn approve_tool_a_preset_takes_text_that_starts_as_a_picture_does() {
    let home = home("allow-letters", "");
    let env = [("XDG_CONFIG_HOME", home.to_str().unwrap()), ("PATH", "/nowhere")];
    let notes = written("allow-letters", "notes.typ", "BMW builds cars.\n");
    let line = "notes.typ: \"typst\" is not installed. clv shows Typst files by running \"typst\", and can't find it on your PATH.";
    let said = refused(&view_with(&notes, &["--protocol", "kitty"], &env));
    assert!(said.contains(line), "{said}");
    let mut bitmap = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(3, 2, image::Rgba([0, 0, 255, 255])).write_to(&mut bitmap, image::ImageFormat::Bmp).unwrap();
    let photo = written("allow-letters", "photo.typ", bitmap.into_inner());
    assert_eq!(colours(&view_with(&photo, &["--protocol", "kitty"], &env)), [BLUE]);
}

/// `--help` says of each preset whether its program is found and whether it is approved; and the
/// template has the presets' tables, commented out, and the option.
#[test]
fn approve_tool_help_and_the_template_say_the_presets() {
    let fake = crate::view_pager::fake_dot("convert");
    let help = |config: &str| {
        let home = home("allow-help", config);
        let out = crate::bin::clv().arg("--help").env("XDG_CONFIG_HOME", &home).env("PATH", fake).output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        text(&out.stdout)
    };
    let said = help("");
    assert_eq!(row(&said, "Graphviz").get(..4), Some(&["Graphviz", "dot", "yes", "not"][..]), "{said}");
    assert_eq!(row(&said, "Typst").get(..4), Some(&["Typst", "typst", "no", "not"][..]), "{said}");
    assert_eq!(row(&help("approve-tools = [\"graphviz\"]\n"), "Graphviz").get(..4), Some(&["Graphviz", "dot", "yes", "yes"][..]));
    assert_eq!(row(&said, "D2"), ["D2", "d2", "yes", "not", "yet", ".d2", "```d2"], "{said}");
    assert_eq!(row(&help("approve-tools = [\"d2\"]\n"), "D2").get(..4), Some(&["D2", "d2", "yes", "yes"][..]));
    // LilyPond's program is in no fake directory of these: approved, it is still missing.
    assert_eq!(row(&said, "LilyPond"), ["LilyPond", "lilypond", "no", "not", "yet", ".ly"], "{said}");
    assert_eq!(row(&help("approve-tools = [\"lilypond\"]\n"), "LilyPond").get(..4), Some(&["LilyPond", "lilypond", "no", "yes"][..]));
    // LaTeX's first row is Tectonic's, approved by its program's name.
    assert_eq!(row(&said, "LaTeX"), ["LaTeX", "tectonic", "no", "not", "yet", ".tex", ".latex"], "{said}");
    assert_eq!(row(&help("approve-tools = [\"tectonic\"]\n"), "LaTeX").get(..4), Some(&["LaTeX", "tectonic", "no", "yes"][..]));
    assert_eq!(row(&help("approve-tools = [\"latex\"]\n"), "LaTeX").get(..4), Some(&["LaTeX", "tectonic", "no", "not"][..]));
    // Each of the eight formats has a row for Weavon, which the fake directory doesn't hold, then
    // one for pandoc. One approval holds for each of pandoc's formats, and for nothing else.
    let formats = ["reStructuredText", "LaTeX", "Textile", "MediaWiki", "Jupyter", "DocBook", "OPML", "AsciiDoc"];
    let with_pandoc = help("approve-tools = [\"pandoc\"]\n");
    for format in formats {
        assert_eq!(row_of(&said, format, "weavon").get(..4), Some(&[format, "weavon", "no", "not"][..]), "{said}");
        assert_eq!(row_of(&said, format, "pandoc").get(..4), Some(&[format, "pandoc", "yes", "not"][..]), "{said}");
        assert_eq!(row_of(&with_pandoc, format, "pandoc").get(..4), Some(&[format, "pandoc", "yes", "yes"][..]), "{with_pandoc}");
        assert_eq!(row_of(&with_pandoc, format, "weavon").get(..4), Some(&[format, "weavon", "no", "not"][..]), "{with_pandoc}");
    }
    assert_eq!(row_of(&help("approve-tools = [\"weavon\"]\n"), "OPML", "weavon").get(..4), Some(&["OPML", "weavon", "no", "yes"][..]));
    assert_eq!(row_of(&said, "Jupyter", "pandoc").get(5..), Some(&[".ipynb"][..]), "{said}");
    // `--help` lists each format once, though LaTeX has three presets and the others two.
    assert_eq!(said.matches("LilyPond, LaTeX, reStructuredText, Textile,").count(), 1, "{said}");
    assert_eq!(row(&with_pandoc, "Graphviz").get(..4), Some(&["Graphviz", "dot", "yes", "not"][..]), "{with_pandoc}");
    let config = crate::view::tmp("allow-template", "config.toml");
    let _ = std::fs::remove_file(&config);
    let out = crate::bin::clv().args(["--generate-config", "--config", config.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let template = std::fs::read_to_string(&config).unwrap();
    let d2 = "# run = [\"d2\", \"--bundle=false\", \"--target=\", \"{in}\", \"-\"]";
    let lilypond = "# run = [\"lilypond\", \"--pdf\", \"-dno-point-and-click\", \"-o\", \"{out}\", \"{in}\"]";
    let notebook =
        "# run = [\"pandoc\", \"--sandbox\", \"--standalone\", \"--embed-resources\", \"--from\", \"ipynb\", \"--to\", \"html\", \"{in}\"]";
    for line in [
        "# approve-tools = []",
        "# [tool.Graphviz]",
        "# run = [\"dot\", \"-Tsvg\"]",
        "# [tool.PlantUML]",
        "# [tool.Typst]",
        "# [tool.D2]",
        d2,
        "# [tool.LilyPond]",
        lilypond,
        "# output = \"{out}.pdf\"",
        "# time = 120",
        notebook,
    ] {
        assert!(template.lines().any(|l| l == line), "{line} in:\n{template}");
    }
    // One table for each format, pandoc's: two tables of one name are no config.
    for format in formats {
        assert_eq!(template.lines().filter(|l| *l == format!("# [tool.{format}]")).count(), 1, "{format} in:\n{template}");
    }
    assert!(!template.contains("weavon") && !template.contains("tectonic"), "{template}");
}

/// D2 is a preset as Graphviz is. Through a pipe, a `.d2` file is refused until D2 is approved, on
/// the command line or in the config. Approved, it is shown as what `d2` writes for the preset's
/// command: the fake fails on any other. Without the program, clv says which is missing.
#[test]
fn approve_tool_a_d2_file_is_refused_then_drawn_by_the_presets_command() {
    let diagram = written("allow-d2", "g.d2", crate::view_pager::d2_text("red"));
    let said = refused(&with_dot(&home("allow-d2", ""), &diagram, &[]));
    let refusal = "g.d2: \"d2\" is not approved yet. It shows D2 files: give --approve-tools d2, or press A in the pager.";
    assert_eq!(said, format!("clv: {refusal}\n"));
    assert_eq!(colours(&with_dot(&home("allow-d2", ""), &diagram, &["--approve-tools", "d2"])), [RED]);
    assert_eq!(colours(&with_dot(&home("allow-d2-config", "approve-tools = [\"d2\"]\n"), &diagram, &[])), [RED]);
    let (none, path) = (home("allow-d2-none", ""), nothing_installed("allow-d2"));
    let out = view_with(&diagram, &["--protocol", "kitty"], &[("XDG_CONFIG_HOME", none.to_str().unwrap()), ("PATH", &path)]);
    let line = "g.d2: \"d2\" is not installed. clv shows D2 files by running \"d2\", and can't find it on your PATH.";
    assert!(refused(&out).contains(line), "{}", text(&out.stderr));
}

/// LilyPond is a preset with a warning. Through a pipe, a `.ly` file is refused in a line that says
/// what a score can make `lilypond` do, and the option; approved by it, the file is shown as what
/// `lilypond` writes for the preset's command, at `{out}.pdf`, from a FIFO too. As a document's
/// picture, it is said once, with the option.
#[test]
fn approve_tool_a_lilypond_file_warns_and_shows_with_the_option() {
    let path = crate::view_pager::fake_lilypond("convert");
    let score = written("allow-lilypond", "score.ly", crate::view_pager::ly_text("red"));
    let none = home("allow-lilypond", "");
    let refusal = "\"lilypond\" is not approved yet. A LilyPond file can make \"lilypond\" run any program: give --approve-tools lilypond to run it.";
    assert_eq!(refused(&shown_on(&none, path, &score, &[])), format!("clv: score.ly: {refusal}\n"));
    assert_eq!(colours(&shown_on(&none, path, &score, &["--approve-tools", "lilypond"])), [RED]);
    let config = home("allow-lilypond-config", "approve-tools = [\"lilypond\"]\n");
    assert_eq!(colours(&shown_on(&config, path, &score, &[])), [RED]);
    let fifo = tmp("allow-lilypond", "piped.ly");
    let _ = std::fs::remove_file(&fifo);
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let (to, contents) = (fifo.clone(), crate::view_pager::ly_text("red"));
    let writer = std::thread::spawn(move || std::fs::write(to, contents).unwrap());
    let piped = shown_on(&none, path, &fifo, &["--approve-tools", "lilypond"]);
    writer.join().unwrap();
    assert_eq!(colours(&piped), [RED], "through a pipe");
    #[cfg(feature = "word")]
    {
        let document = written("allow-lilypond", "doc.md", "# A score\n\n![](score.ly)\n\n![](score.ly)\n");
        let out = shown_on(&none, path, &document, &[]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let said = text(&out.stderr);
        let warning = "warning: LilyPond not run: give --approve-tools lilypond, or set approve-tools in the config\n";
        assert_eq!((said.matches(warning).count(), said.matches("not run").count()), (1, 1), "{said}");
    }
}

/// The files of pandoc's eight formats, by each extension that a preset takes: a file's name, the
/// preset's name, the format that its command names, and a text of that format.
#[cfg(feature = "word")]
const PANDOC_FILES: [(&str, &str, &str, &str); 11] = [
    ("a.rst", "reStructuredText", "rst", "A title\n=======\n\nWords.\n"),
    ("a.tex", "LaTeX", "latex", LATEX),
    ("a.latex", "LaTeX", "latex", LATEX),
    ("a.textile", "Textile", "textile", "h1. A title\n\nWords.\n"),
    ("a.mediawiki", "MediaWiki", "mediawiki", "== A title ==\n\nWords.\n"),
    ("a.wiki", "MediaWiki", "mediawiki", "== A title ==\n\nWords.\n"),
    ("a.ipynb", "Jupyter", "ipynb", "{\"cells\": [], \"metadata\": {}, \"nbformat\": 4, \"nbformat_minor\": 5}\n"),
    (
        "a.dbk",
        "DocBook",
        "docbook",
        "<?xml version=\"1.0\"?>\n<article xmlns=\"http://docbook.org/ns/docbook\" version=\"5.0\"><title>A title</title><para>Words.</para></article>\n",
    ),
    (
        "a.opml",
        "OPML",
        "opml",
        "<?xml version=\"1.0\"?>\n<opml version=\"2.0\"><head><title>A title</title></head><body><outline text=\"Words\"/></body></opml>\n",
    ),
    ("a.adoc", "AsciiDoc", "asciidoc", "= A title\n\nWords.\n"),
    ("a.asciidoc", "AsciiDoc", "asciidoc", "= A title\n\nWords.\n"),
];

/// A LaTeX document, for [`PANDOC_FILES`].
#[cfg(feature = "word")]
const LATEX: &str = "\\documentclass{article}\n\\begin{document}\nWords.\n\\end{document}\n";

/// The files of [`PANDOC_FILES`] in a directory of `test`'s own, each with the picture that the
/// fake `pandoc` names for its format (`rst.svg`), red.
#[cfg(feature = "word")]
fn pandoc_files(test: &str) -> PathBuf {
    let dir = tmp(test, "docs");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, _, from, text) in PANDOC_FILES {
        std::fs::write(dir.join(name), text).unwrap();
        std::fs::write(dir.join(format!("{from}.svg")), drawing("red")).unwrap();
    }
    dir
}

/// Each of pandoc's eight formats is a preset, by each of its extensions. Through a pipe, its file
/// is refused until pandoc is approved, and the refusal names the file's format, the program, and
/// the one name that approves it. One approval of pandoc, in the config or on the command line,
/// shows them all. Each is shown as what `pandoc` writes for that format's own command, which the
/// fake checks, with the picture beside the file: red, by the name of the format that the command
/// gave.
#[cfg(feature = "word")]
#[test]
fn approve_tool_pandoc_once_shows_each_of_its_formats_by_its_own_command() {
    let dir = pandoc_files("allow-pandoc");
    let (none, approved) = (home("allow-pandoc", ""), home("allow-pandoc-approved", "approve-tools = [\"pandoc\"]\n"));
    for (name, format, from, _) in PANDOC_FILES {
        let file = dir.join(name);
        let said = refused(&with_dot(&none, &file, &[]));
        let refusal = format!("\"pandoc\" is not approved yet. It shows {format} files: give --approve-tools pandoc, or press A in the pager.");
        assert_eq!(said, format!("clv: {name}: {refusal}\n"));
        for (how, home, args) in [("the config", &approved, &[][..]), ("the option", &none, &["--approve-tools", "Pandoc"][..])] {
            let out = with_dot(home, &file, args);
            assert!(out.status.success() && out.stderr.is_empty(), "{name}, {how}: {}", text(&out.stderr));
            let drawn: Vec<image::RgbaImage> =
                images(&out.stdout).iter().map(|drawn| image::load_from_memory(&drawn.png).unwrap().into_rgba8()).collect();
            let [page] = drawn.as_slice() else { panic!("{name}, {how}: {} pages", drawn.len()) };
            assert!(count(page, RED) > 100, "{name}, {how}: the picture {from}.svg, {} red", count(page, RED));
        }
    }
    // A format's own name approves nothing: the approval is the program's.
    let said = refused(&with_dot(&none, &dir.join("a.tex"), &["--approve-tools", "latex"]));
    assert!(said.contains("\"pandoc\" is not approved yet"), "{said}");
}

/// A table of the reader's with a preset's name takes the place of the presets of that name alone,
/// Weavon's and pandoc's: `[tool.latex]` runs without a question, and a reStructuredText file still
/// asks for pandoc, the program that is installed. With neither program, a file of theirs says
/// that Weavon is missing, whose presets come first, by the file's format.
#[cfg(feature = "word")]
#[test]
fn approve_tool_a_table_takes_one_pandoc_presets_place_and_the_rest_still_ask() {
    let dir = pandoc_files("allow-pandoc-own");
    let blue = written("allow-pandoc-own", "blue.out", drawing("blue"));
    let own = home("allow-pandoc-own", &format!("[tool.latex]\nextensions = [\"tex\"]\nrun = [\"cat\", \"{}\"]\n", blue.display()));
    assert_eq!(colours(&with_dot(&own, &dir.join("a.tex"), &[])), [BLUE], "the reader's own table");
    let said = refused(&with_dot(&own, &dir.join("a.rst"), &[]));
    assert!(said.contains("\"pandoc\" is not approved yet. It shows reStructuredText files"), "{said}");
    // The table names `tex` alone, and the preset that it replaced is gone: `.latex` is no file of
    // clv's, pandoc approved or not.
    let said = refused(&with_dot(&own, &dir.join("a.latex"), &["--approve-tools", "pandoc"]));
    assert!(said.contains("a.latex: not a file clv shows"), "{said}");
    let (none, path) = (home("allow-pandoc-none", ""), nothing_installed("allow-pandoc-own"));
    let out = view_with(&dir.join("a.ipynb"), &["--protocol", "kitty"], &[("XDG_CONFIG_HOME", none.to_str().unwrap()), ("PATH", &path)]);
    let line = "a.ipynb: \"weavon\" is not installed. clv shows Jupyter files by running \"weavon\", and can't find it on your PATH.";
    assert!(refused(&out).contains(line), "{}", text(&out.stderr));
}

/// Weavon and pandoc each have a preset for each of the eight formats, and Weavon's come first. Of
/// the two, the one whose program is installed and approved shows a file; else the one that is
/// installed asks; else the one that the reader approved says that it is missing. With both
/// installed and both approved, Weavon shows the file. Each fake checks its preset's command, and
/// names a picture of its own: Weavon's is blue, pandoc's is red.
#[cfg(feature = "word")]
#[test]
fn approve_tool_weavon_comes_before_pandoc_and_the_readiest_of_the_two_shows_a_file() {
    let dir = pandoc_files("allow-weavon");
    std::fs::write(dir.join("weavon.svg"), drawing("blue")).unwrap();
    let none = home("allow-weavon", "");
    let both = crate::view_pager::fake_weavon("convert-both", true);
    let on = |path: &str, name: &str, args: &[&str]| shown_on(&none, path, &dir.join(name), args);
    // How much of the one page shown is red, and how much is blue.
    let drawn = |out: &Output, what: &str| {
        assert!(out.status.success() && out.stderr.is_empty(), "{what}: {}", text(&out.stderr));
        let pages: Vec<image::RgbaImage> = images(&out.stdout).iter().map(|page| image::load_from_memory(&page.png).unwrap().into_rgba8()).collect();
        let [page] = pages.as_slice() else { panic!("{what}: {} pages", pages.len()) };
        (count(page, RED), count(page, BLUE))
    };
    let asks = |program: &str, format: &str| {
        format!("\"{program}\" is not approved yet. It shows {format} files: give --approve-tools {program}, or press A in the pager.")
    };
    for (name, format, _, _) in PANDOC_FILES {
        assert_eq!(refused(&on(both, name, &[])), format!("clv: {name}: {}\n", asks("weavon", format)), "both installed: the first asks");
        for (approved, weavon) in [("weavon,pandoc", true), ("pandoc,weavon", true), ("weavon", true), ("pandoc", false)] {
            let (red, blue) = drawn(&on(both, name, &["--approve-tools", approved]), &format!("{name}, {approved}"));
            assert!(if weavon { blue > 100 && red == 0 } else { red > 100 && blue == 0 }, "{name}, {approved}: {red} red, {blue} blue");
        }
    }
    // Weavon alone installed: it asks, pandoc approved or not, and shows the file once approved.
    let weavon = crate::view_pager::fake_weavon("convert-weavon", false);
    for args in [&[][..], &["--approve-tools", "pandoc"][..]] {
        assert_eq!(refused(&on(weavon, "a.rst", args)), format!("clv: a.rst: {}\n", asks("weavon", "reStructuredText")), "{args:?}");
    }
    let (red, blue) = drawn(&on(weavon, "a.rst", &["--approve-tools", "weavon"]), "Weavon alone");
    assert!(blue > 100 && red == 0, "Weavon alone: {red} red, {blue} blue");
    // pandoc alone installed: it asks, Weavon approved or not.
    let pandoc = crate::view_pager::fake_dot("convert");
    for args in [&[][..], &["--approve-tools", "weavon"][..]] {
        assert_eq!(refused(&on(pandoc, "a.tex", args)), format!("clv: a.tex: {}\n", asks("pandoc", "LaTeX")), "{args:?}");
    }
    // Neither installed: the one that the reader approved says that it is missing.
    let nowhere = nothing_installed("allow-weavon");
    for (approved, program) in [("pandoc", "pandoc"), ("weavon", "weavon"), ("pandoc,weavon", "weavon")] {
        let said = refused(&on(&nowhere, "a.opml", &["--approve-tools", approved]));
        assert!(
            said.contains(&format!("a.opml: \"{program}\" is not installed. clv shows OPML files by running \"{program}\"")),
            "{approved}: {said}"
        );
    }
}

/// A file with no path of its own is written for the command in a directory apart from `{outdir}`,
/// so `output` never names it: a command that writes nothing fails a drawing in a zip as it fails
/// one on disk, and never shows the input as its output.
#[cfg(feature = "zip")]
#[test]
fn convert_output_is_never_the_input_written_for_the_command() {
    use std::io::Write as _;
    let run = r#"["sh", "-c", ": \"$0\" \"$1\"", "{outdir}", "{in}"]"#;
    let config = format!("[tool.Same]\nextensions = [\"svg\"]\nrun = {run}\noutput = \"{{outdir}}/{{stem}}.svg\"\n");
    let home = home("convert-output-staged", &config);
    let alone = written("convert-output-staged", "in.svg", drawing("blue"));
    let archive = tmp("convert-output-staged", "drawings.zip");
    let mut zip = ::zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
    zip.start_file("a.svg", ::zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(drawing("blue").as_bytes()).unwrap();
    zip.finish().unwrap();
    for path in [&alone, &archive] {
        let out = shown(&home, path, &[]);
        let said = text(&out.stderr);
        assert!(said.contains("wrote nothing to {outdir}/{stem}.svg"), "{}: {said}", path.display());
        assert!(
            !images(&out.stdout)
                .iter()
                .any(|drawn| image::load_from_memory(&drawn.png).is_ok_and(|picture| picture.into_rgba8().pixels().any(|pixel| pixel.0 == BLUE))),
            "{}: the input shown",
            path.display()
        );
    }
}

/// The input with no path of its own is written beside `{outdir}`, not in it, so every name in
/// `{outdir}` is free for `output`: `{outdir}/in`, which a command writes, is read for a drawing in a
/// zip as for one on disk.
#[cfg(feature = "zip")]
#[test]
fn convert_output_may_name_any_file_in_outdir() {
    use std::io::Write as _;
    let run = r#"["sh", "-c", "cp \"$1\" \"$0/in\"", "{outdir}", "{in}"]"#;
    let config = format!("[tool.Same]\nextensions = [\"svg\"]\nrun = {run}\noutput = \"{{outdir}}/in\"\n");
    let home = home("convert-output-in", &config);
    let alone = written("convert-output-in", "a.svg", drawing("blue"));
    let archive = tmp("convert-output-in", "drawings.zip");
    let mut zip = ::zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
    zip.start_file("a.svg", ::zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(drawing("blue").as_bytes()).unwrap();
    zip.finish().unwrap();
    for path in [&alone, &archive] {
        let out = shown(&home, path, &[]);
        assert!(out.status.success() && out.stderr.is_empty(), "{}: {}", path.display(), text(&out.stderr));
        let blue = images(&out.stdout)
            .iter()
            .any(|drawn| image::load_from_memory(&drawn.png).is_ok_and(|picture| picture.into_rgba8().pixels().any(|pixel| pixel.0 == BLUE)));
        assert!(blue, "{}: not shown", path.display());
    }
}

/// Tectonic's LaTeX preset comes before Weavon's and pandoc's, and ADR-0051's rule chooses among the
/// three: installed and approved, else installed, else approved, else the first. With all three
/// installed, the one that the reader approved shows a `.tex` or a `.latex` file: Tectonic's is
/// green, by the name of its stem; Weavon's is blue, and pandoc's red. Approved, Tectonic wins over
/// both. With none approved, Tectonic asks, with its warning. Tectonic alone installed asks, pandoc
/// approved or not. With none installed, the one approved says that it is missing, and with none
/// approved too, Tectonic does. `latex`, the format's name, approves nothing.
#[cfg(feature = "word")]
#[test]
fn approve_tool_tectonic_comes_before_weavon_and_pandoc_for_latex() {
    let dir = pandoc_files("allow-tectonic");
    std::fs::write(dir.join("weavon.svg"), drawing("blue")).unwrap();
    std::fs::copy(dir.join("a.tex"), dir.join("a.b.tex")).unwrap();
    let none = home("allow-tectonic", "");
    let three = crate::view_pager::fake_tectonic("convert-three", crate::view_pager::fake_weavon("convert-three", true));
    let on = |path: &str, name: &str, args: &[&str]| shown_on(&none, path, &dir.join(name), args);
    // How much of the one page shown is each of the three colours.
    let drawn = |out: &Output, what: &str| {
        assert!(out.status.success() && out.stderr.is_empty(), "{what}: {}", text(&out.stderr));
        let pages: Vec<image::RgbaImage> = images(&out.stdout).iter().map(|page| image::load_from_memory(&page.png).unwrap().into_rgba8()).collect();
        let [page] = pages.as_slice() else { panic!("{what}: {} pages", pages.len()) };
        [GREEN, BLUE, RED].map(|colour| (colour, count(page, colour)))
    };
    let warned = "\"tectonic\" is not approved yet. A LaTeX file can make \"tectonic\" write over any file that you can write: give --approve-tools tectonic to run it.";
    for name in ["a.tex", "a.latex", "a.b.tex"] {
        assert_eq!(refused(&on(three, name, &[])), format!("clv: {name}: {warned}\n"), "none approved: Tectonic asks");
        assert_eq!(refused(&on(three, name, &["--approve-tools", "latex"])), format!("clv: {name}: {warned}\n"), "latex approves nothing");
        for (approved, colour) in
            [("tectonic", GREEN), ("pandoc,tectonic", GREEN), ("weavon,tectonic", GREEN), ("weavon", BLUE), ("pandoc", RED), ("pandoc,weavon", BLUE)]
        {
            let shown = drawn(&on(three, name, &["--approve-tools", approved]), &format!("{name}, {approved}"));
            assert!(shown.into_iter().all(|(each, many)| (each == colour) == (many > 100) && (each == colour || many == 0)), "{name}, {approved}");
        }
    }
    // Tectonic alone installed: it asks, pandoc approved or not, and shows the file once approved.
    let tectonic = crate::view_pager::fake_tectonic("convert-tectonic", "/bin:/usr/bin");
    for args in [&[][..], &["--approve-tools", "pandoc"][..]] {
        assert_eq!(refused(&on(tectonic, "a.tex", args)), format!("clv: a.tex: {warned}\n"), "{args:?}");
    }
    assert_eq!(colours(&on(tectonic, "a.tex", &["--approve-tools", "tectonic"])), [GREEN], "Tectonic alone");
    assert_eq!(colours(&on(tectonic, "a.latex", &["--approve-tools", "tectonic"])), [GREEN], "a.latex, by its stem");
    // None installed: the one approved, else Tectonic, says that it is missing.
    let nowhere = nothing_installed("allow-tectonic");
    for (approved, program) in [("", "tectonic"), ("pandoc", "pandoc"), ("weavon", "weavon"), ("pandoc,tectonic", "tectonic")] {
        let args: &[&str] = if approved.is_empty() { &[] } else { &["--approve-tools", approved] };
        let said = refused(&on(&nowhere, "a.tex", args));
        assert!(
            said.contains(&format!("a.tex: \"{program}\" is not installed. clv shows LaTeX files by running \"{program}\"")),
            "{approved}: {said}"
        );
    }
}

/// A file of one of pandoc's formats as a document's picture is not drawn, and clv says why once.
/// Not approved, two formats ask for the one name that approves both, in one warning. Not
/// installed, each format that the document asked for is named, and none of the other six.
#[cfg(feature = "word")]
#[test]
fn approve_tool_a_pandoc_file_as_a_picture_is_said_once() {
    let dir = pandoc_files("allow-pandoc-picture");
    let file = dir.join("doc.md");
    std::fs::write(&file, "# Two pictures\n\n![](a.rst)\n\n![](a.tex)\n").unwrap();
    let none = home("allow-pandoc-picture", "");
    let out = with_dot(&none, &file, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    let warning = "warning: pandoc not run: give --approve-tools pandoc, or set approve-tools in the config\n";
    assert_eq!((said.matches(warning).count(), said.matches("not run").count()), (1, 1), "{said}");
    let out = shown_on(&none, &nothing_installed("allow-pandoc-picture"), &file, &["--approve-tools", "pandoc"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    for format in ["reStructuredText", "LaTeX"] {
        let warning = format!("warning: {format} not run: \"pandoc\" is not installed\n");
        assert_eq!(said.matches(&warning).count(), 1, "{format}: {said}");
    }
    assert_eq!(said.matches("not run").count(), 2, "{said}");
}

/// A ` ```d2 ` block stays code until D2 is approved, and the warning names D2 with its option.
/// Approved, `d2` draws it from a file of the block's text, named `.d2`, by the preset's command.
#[cfg(feature = "word")]
#[test]
fn convert_fence_a_d2_block_is_drawn_once_d2_is_approved() {
    let path = crate::view_pager::fake_dot("convert-fence-d2");
    let file = written("convert-fence-d2", "a.md", format!("# A diagram\n\n```d2\n{}\n```\n", crate::view_pager::d2_text("red")));
    let none = home("convert-fence-d2", "");
    let red =
        |out: &Output| images(&out.stdout).iter().map(|drawn| count(&image::load_from_memory(&drawn.png).unwrap().into_rgba8(), RED)).sum::<usize>();
    let out = shown_on(&none, path, &file, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    assert!(said.contains("warning: D2 not run: give --approve-tools d2, or set approve-tools in the config\n"), "{said}");
    assert_eq!(red(&out), 0, "not approved: code");
    let out = shown_on(&none, path, &file, &["--approve-tools", "d2"]);
    assert!(out.status.success() && out.stderr.is_empty(), "approved: {}", text(&out.stderr));
    assert!(red(&out) > 100, "approved: {} red", red(&out));
}

/// The `PATH` that finds Graphviz's `dot`: the real one's directory where it is installed, else a
/// fake's, which reads its stdin and writes a red drawing, as the real one does for [`RED_GRAPH`].
/// Whether it is the real one.
#[cfg(feature = "word")]
fn graphviz(test: &str) -> (String, bool) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = std::env::var("PATH").unwrap_or_default();
    let real = path.split(':').chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]).map(Path::new).find(|dir| dir.join("dot").is_file());
    if let Some(dir) = real {
        return (format!("{}:/bin:/usr/bin", dir.display()), true);
    }
    let dir = tmp(test, "fake-graphviz");
    std::fs::create_dir_all(&dir).unwrap();
    let dot = dir.join("dot");
    std::fs::write(&dot, format!("#!/bin/sh\ncat > /dev/null\nprintf '%s' '{}'\n", drawing("red"))).unwrap();
    std::fs::set_permissions(&dot, std::fs::Permissions::from_mode(0o755)).unwrap();
    (format!("{}:/bin:/usr/bin", dir.display()), false)
}

/// A graph that Graphviz draws as a red box, large enough to count.
#[cfg(feature = "word")]
const RED_GRAPH: &str = r##"digraph { a [shape=box, style=filled, fillcolor="#ff0000", color="#ff0000", width=2, height=1, label=""] }"##;

/// `clv path args…` through a pipe, with the config at `home` and `PATH` as `path` says.
#[cfg(feature = "word")]
fn shown_on(home: &Path, path: &str, file: &Path, args: &[&str]) -> Output {
    view_with(file, &[&["--protocol", "kitty"], args].concat(), &[("XDG_CONFIG_HOME", home.to_str().unwrap()), ("PATH", path)])
}

/// `--approve-tools` holds for any file, since any document's blocks may be a tool's: a Markdown
/// document with none, given it on the command line or by a `--config` file, and a list of a
/// document and a drawing, are shown, never refused as files the option doesn't apply to.
#[cfg(feature = "word")]
#[test]
fn convert_approve_tools_is_taken_for_any_file() {
    let (path, _) = graphviz("convert-approve-any");
    let plain = written("convert-approve-any", "plain.md", "# Plain\n\nNo blocks.\n");
    let given = written("convert-approve-any", "approve.toml", "autosave-to = false\napprove-tools = [\"graphviz\"]\n");
    let home = home("convert-approve-any", "");
    for args in [&["--approve-tools", "graphviz"][..], &["--config", given.to_str().unwrap()]] {
        let out = shown_on(&home, &path, &plain, args);
        assert!(out.status.success() && out.stderr.is_empty(), "{args:?}: {}", text(&out.stderr));
        assert_eq!(images(&out.stdout).len(), 1, "{args:?}");
    }
    let list = tmp("convert-approve-any", "list");
    std::fs::create_dir_all(&list).unwrap();
    std::fs::copy(&plain, list.join("a.md")).unwrap();
    std::fs::write(list.join("b.svg"), drawing("blue")).unwrap();
    let out = shown_on(&home, &path, &list, &["--approve-tools", "graphviz"]);
    assert!(out.status.success() && out.stderr.is_empty(), "a list: {}", text(&out.stderr));
    assert_eq!(images(&out.stdout).len(), 2, "a list's two tiles");
    let printed =
        crate::bin::clv().env("XDG_CONFIG_HOME", &home).env("PATH", &path).args(["--approve-tools", "graphviz", "--print-config"]).output().unwrap();
    assert!(printed.status.success(), "{}", text(&printed.stderr));
    assert!(text(&printed.stdout).contains("approve-tools = [\"graphviz\"]"), "{}", text(&printed.stdout));
}

/// A ` ```dot ` block, and one whose info string says more (` ```dot process `), are drawn by
/// Graphviz once it is approved: in the reader's own config, in a `--config` file, or by
/// `--approve-tools`. Not approved, they stay code and the warning says so. The real `dot` draws
/// them where it is installed.
#[cfg(feature = "word")]
#[test]
fn convert_fence_an_approved_dot_block_is_drawn() {
    let (path, real) = graphviz("convert-fence-dot");
    let file = written("convert-fence-dot", "fence.md", format!("# A graph\n\n```dot\n{RED_GRAPH}\n```\n\n```dot process\n{RED_GRAPH}\n```\n"));
    let approving = "approve-tools = [\"graphviz\"]\n";
    let given = written("convert-fence-dot", "approve.toml", format!("autosave-to = false\n{approving}"));
    let (own, none) = (home("convert-fence-dot-own", approving), home("convert-fence-dot-none", ""));
    let red =
        |out: &Output| images(&out.stdout).iter().map(|drawn| count(&image::load_from_memory(&drawn.png).unwrap().into_rgba8(), RED)).sum::<usize>();
    for (how, home, args) in [
        ("own", &own, &[][..]),
        ("--config", &none, &["--config", given.to_str().unwrap()][..]),
        ("option", &none, &["--approve-tools", "graphviz"][..]),
    ] {
        let out = shown_on(home, &path, &file, args);
        assert!(out.status.success() && out.stderr.is_empty(), "{how} (real dot: {real}): {}", text(&out.stderr));
        assert!(red(&out) > 500, "{how} (real dot: {real}): {} red", red(&out));
    }
    let out = shown_on(&none, &path, &file, &[]);
    assert!(text(&out.stderr).contains("2 of its blocks could not be drawn"), "not approved: {}", text(&out.stderr));
    assert_eq!(red(&out), 0, "not approved: code");
}

/// Through a pipe, a block whose tool isn't approved stays code, and a warning names each tool
/// refused, with the option that approves it: no key can approve it there.
#[cfg(feature = "word")]
#[test]
fn convert_fence_a_block_not_run_through_a_pipe_names_its_tool() {
    let path = crate::view_pager::fake_dot("convert-fence-not-run");
    let file = written("convert-fence-not-run", "a.md", format!("# Two\n\n```dot\n{RED_GRAPH}\n```\n\n```plantuml\n@startuml\n@enduml\n```\n"));
    let out = shown_on(&home("convert-fence-not-run", ""), path, &file, &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    assert!(said.contains("page 1: 2 of its blocks could not be drawn"), "{said}");
    for (name, value) in [("Graphviz", "graphviz"), ("PlantUML", "plantuml")] {
        let warning = format!("warning: {name} not run: give --approve-tools {value}, or set approve-tools in the config\n");
        assert_eq!(said.matches(&warning).count(), 1, "{name}: {said}");
    }
    let approved = shown_on(&home("convert-fence-not-run", ""), path, &file, &["--approve-tools", "graphviz,plantuml"]);
    assert!(!text(&approved.stderr).contains("not run"), "approved: {}", text(&approved.stderr));
}

/// A directory of `test`'s own with no program in it, for a `PATH` where no tool is installed.
fn nothing_installed(test: &str) -> String {
    let dir = tmp(test, "empty-bin");
    std::fs::create_dir_all(&dir).unwrap();
    dir.display().to_string()
}

/// A preset whose program isn't installed still claims its files. Through a pipe, its file is
/// refused in one line that names the program and `PATH`; a reader's own table whose program is a
/// path names that path. In a list, the file's tile is a notice card.
#[test]
fn convert_missing_a_tools_file_says_its_program_is_not_installed() {
    let path = nothing_installed("convert-missing");
    let none = home("convert-missing", "");
    let typ = written("convert-missing", "a.typ", "= A heading\n");
    let out = view_with(&typ, &["--protocol", "kitty"], &[("XDG_CONFIG_HOME", none.to_str().unwrap()), ("PATH", &path)]);
    let line = "a.typ: \"typst\" is not installed. clv shows Typst files by running \"typst\", and can't find it on your PATH.";
    assert!(refused(&out).contains(line), "{}", text(&out.stderr));
    let own = home("convert-missing-own", "[tool.Sketch]\nextensions = [\"sketch\"]\nrun = [\"/nowhere/sketcher\"]\n");
    let sketch = written("convert-missing", "a.sketch", drawing("red"));
    let out = view_with(&sketch, &["--protocol", "kitty"], &[("XDG_CONFIG_HOME", own.to_str().unwrap()), ("PATH", &path)]);
    let line = "a.sketch: \"sketcher\" is not installed. clv shows Sketch files by running \"/nowhere/sketcher\", and can't find it.";
    assert!(refused(&out).contains(line), "{}", text(&out.stderr));
    let list = tmp("convert-missing", "list");
    std::fs::create_dir_all(&list).unwrap();
    std::fs::write(list.join("a.typ"), "= A heading\n").unwrap();
    std::fs::write(list.join("b.svg"), drawing("blue")).unwrap();
    let out = view_with(&list, &["--protocol", "kitty"], &[("XDG_CONFIG_HOME", none.to_str().unwrap()), ("PATH", &path)]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let tiles: Vec<image::RgbaImage> = images(&out.stdout).iter().map(|drawn| image::load_from_memory(&drawn.png).unwrap().into_rgba8()).collect();
    let [card, _] = tiles.as_slice() else { panic!("{} tiles", tiles.len()) };
    let band = card.pixels().filter(|pixel| pixel.0 == NOTICE).count();
    assert!(band * 10 > card.pixels().count() * 6, "a notice card: {band}");
}

/// A block whose tool isn't installed stays code, and a warning says which program is missing, once,
/// though Graphviz is approved; the page's own warning says which page.
#[cfg(feature = "word")]
#[test]
fn convert_missing_a_block_stays_code_and_names_its_program() {
    let path = nothing_installed("convert-missing-block");
    let file = written("convert-missing-block", "a.md", format!("# Two\n\n```dot\n{RED_GRAPH}\n```\n\n```dot\n{RED_GRAPH}\n```\n"));
    let out = shown_on(&home("convert-missing-block", ""), &path, &file, &["--approve-tools", "graphviz"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    assert!(said.contains("page 1: 2 of its blocks could not be drawn"), "{said}");
    assert_eq!(said.matches("warning: Graphviz not run: \"dot\" is not installed\n").count(), 1, "{said}");
}

/// A converter of `.sketch` files whose command writes its output into `{outdir}`, by the input's
/// stem, as Tectonic does; `output` names that file.
fn sketch_into_outdir() -> String {
    let run = r#"["sh", "-c", "cat \"$0\" > \"$1/$(basename \"$0\" .sketch).svg\"", "{in}", "{outdir}"]"#;
    format!("{}output = \"{{outdir}}/{{stem}}.svg\"\n", sketch(run))
}

/// `output` names the file that the command writes, and clv shows that file: one in `{outdir}` by
/// the input's stem, from a file on disk and from a pipe (written as `in.sketch`, so `in.svg`),
/// and one beside `{out}`, as LilyPond writes it.
#[test]
fn convert_output_names_the_file_that_the_command_writes() {
    let file = written("convert-output", "a.b.sketch", drawing("red"));
    let into = home("convert-output", &sketch_into_outdir());
    assert_eq!(colours(&shown(&into, &file, &[])), [RED], "by its stem, a.b");
    let pipe = tmp("convert-output", "piped.sketch");
    let _ = std::fs::remove_file(&pipe);
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (to, contents) = (pipe.clone(), drawing("red"));
    let writer = std::thread::spawn(move || std::fs::write(to, contents).unwrap());
    let piped = shown(&into, &pipe, &[]);
    writer.join().unwrap();
    assert_eq!(colours(&piped), [RED], "through a pipe, by the stem in");
    let beside = sketch(r#"["sh", "-c", "cat \"$0\" > \"$1.svg\"", "{in}", "{out}"]"#);
    let beside = home("convert-output-beside", &format!("{beside}output = \"{{out}}.svg\"\n"));
    assert_eq!(colours(&shown(&beside, &file, &[])), [RED], "{{out}} and an extension");
}

/// A command that leaves no file where `output` says fails the file, said with `output` as the
/// table writes it; a table whose `output` names a file elsewhere is refused with its line.
#[test]
fn convert_output_unwritten_or_elsewhere_is_said() {
    let file = written("convert-output-said", "a.sketch", drawing("red"));
    let unwritten = home("convert-output-said", &format!("{}output = \"{{out}}.svg\"\n", sketch(r#"["true", "{out}"]"#)));
    let said = refused(&shown(&unwritten, &file, &[]));
    assert!(said.contains("true couldn't be run (it wrote nothing to {out}.svg)"), "{said}");
    let elsewhere = home("convert-output-elsewhere", &format!("{}output = \"/tmp/a.svg\"\n", sketch(r#"["cat", "{out}"]"#)));
    let said = refused(&shown(&elsewhere, &file, &[]));
    assert!(said.contains(r#"config.toml:5: tool.Sketch: output: "/tmp/a.svg" starts with {out}, or with {outdir}/"#), "{said}");
}

/// `--print-config` writes a table's `output` as the table has it, and what it writes reads back
/// and shows the file the same.
#[test]
fn convert_output_print_config_writes_it() {
    let table = sketch_into_outdir();
    let home = home("convert-output-print", &table);
    let print = |home: &Path| {
        let printed = crate::bin::clv().arg("--print-config").env("XDG_CONFIG_HOME", home).output().unwrap();
        assert!(printed.status.success(), "{}", text(&printed.stderr));
        text(&printed.stdout)
    };
    let printed = print(&home);
    assert!(printed.contains(&table), "{printed}");
    let again = crate::bin::config_home("convert-output-print-again", &printed);
    assert_eq!(print(&again), printed, "read back, it prints the same");
    let file = written("convert-output-print", "a.sketch", drawing("red"));
    assert_eq!(colours(&shown(&again, &file, &[])), [RED]);
}
