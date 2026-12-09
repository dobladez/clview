//! `clv` as the tests run it: the one place that names the binary, so that no test reads the
//! developer's own config. `tests/it/fixtures.rs` can't hold this: the PDF backend's unit tests
//! share that file, and only an integration test knows where the binary is.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// `clv` as built for these tests, to name in a shell line that [`script`] or a private tmux
/// server runs. Every other test runs it through [`clv`].
pub(crate) const CLV: &str = env!("CARGO_BIN_EXE_clv");

/// `clv`, kept away from the developer's own config ([`own_config`]).
pub(crate) fn clv() -> Command {
    let mut command = Command::new(CLV);
    own_config(&mut command);
    command
}

/// `command`, with `XDG_CONFIG_HOME` set to a directory of the tests' own, so that the `clv` it
/// runs reads none of the developer's config: a `width = 72` of theirs would fail the tests. Its
/// config holds `autosave-to = false` alone, so that no test's settings are saved there for the
/// next. A test of the config sets the variable again, to a directory of its own.
///
/// Its `PATH` is the system's directories alone, as the pager's tests give the shell they run in
/// (`view_pager::Session`): a converter clv ships is active where its program is found
/// ([`presets_found`]), so a Graphviz installed by Homebrew would change what `--help` lists.
pub(crate) fn own_config(command: &mut Command) -> &mut Command {
    command.env("XDG_CONFIG_HOME", shared_config_home()).env("PATH", SYSTEM_PATH)
}

/// The `PATH` that the tests run `clv` with.
pub(crate) const SYSTEM_PATH: &str = "/bin:/usr/bin";

/// Whether the program of a converter that clv ships is found on [`SYSTEM_PATH`], which makes it
/// active: what `--help` and a refusal list then has its formats.
pub(crate) fn presets_found() -> bool {
    ["dot", "plantuml", "typst"].iter().any(|program| SYSTEM_PATH.split(':').any(|dir| std::path::Path::new(dir).join(program).exists()))
}

/// The directory that every test's `clv` takes as `XDG_CONFIG_HOME` ([`own_config`]), one for the
/// whole test binary.
pub(crate) fn shared_config_home() -> &'static PathBuf {
    static SHARED: OnceLock<PathBuf> = OnceLock::new();
    SHARED.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("clview-no-config-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("clv")).unwrap();
        std::fs::write(dir.join("clv/config.toml"), "autosave-to = false\n").unwrap();
        dir
    })
}

/// `line` run by a shell on a new pseudo-terminal: BSD script (macOS, FreeBSD) takes the command
/// after the output file; util-linux script (Linux) takes it as one shell line. What the line runs
/// gets its environment from script(1), so the `clv` in it reads no config ([`own_config`]); so
/// does a tmux server that the line starts, and the panes of that server.
pub(crate) fn script(line: &str) -> Command {
    let mut script = Command::new("script");
    if cfg!(target_os = "linux") {
        script.args(["-q", "-e", "-c", line, "/dev/null"]);
    } else {
        script.args(["-q", "/dev/null", "sh", "-c", line]);
    }
    own_config(&mut script);
    script
}

/// A directory to give `clv` as `XDG_CONFIG_HOME`, for a test of the config: it holds `text` as
/// `clv/config.toml`. One for each `test`.
pub(crate) fn config_home(test: &str, text: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("clview-config-{test}-{}", std::process::id()));
    std::fs::create_dir_all(home.join("clv")).unwrap();
    std::fs::write(home.join("clv/config.toml"), text).unwrap();
    home
}
