//! `clv` inside tmux, end to end: every page on screen must reach the terminal, and the pane's
//! `allow-passthrough` is left as it was.
//!
//! tmux throws output away when it decides its terminal can't keep up, and images sent through
//! its passthrough go with it for good (it redraws its text, not what passed through). A screen
//! of fully marked placeholder cells was enough to make it do so, so pages went black after a few
//! flips. This runs `clv` in a private tmux server (its own socket, killed at the end) whose
//! client sits on a pseudo-terminal from script(1); what tmux writes there is what a terminal
//! would get. Skipped, with a warning, where tmux or a pseudo-terminal from script(1) isn't
//! available, or tmux can't start: CI machines without them pass instead of failing over
//! something that isn't `clv`'s.
#![cfg(unix)]

use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::bin::script;

/// `clv`, for a shell line that a pane of the private server runs. The server starts under
/// [`script`], which keeps `clv` away from the developer's config.
const BIN: &str = crate::bin::CLV;

/// tmux, as these tests run it: away from the developer's config, and found on the `PATH` that
/// holds it ([`crate::bin::tmux_path`]), which its server hands on to its panes.
fn tmux() -> Command {
    let mut command = Command::new("tmux");
    crate::bin::own_config(&mut command).env("PATH", crate::bin::tmux_path());
    command
}

/// Whether the tests can run tmux at all.
fn has_tmux() -> bool {
    tmux().arg("-V").stdin(Stdio::null()).output().is_ok_and(|out| out.status.success())
}

/// What this machine lacks for the test, if anything: tmux, or a pseudo-terminal of the size
/// asked for from script(1).
fn missing() -> Option<&'static str> {
    if !has_tmux() {
        return Some("no tmux");
    }
    let works = (|| {
        let mut child = script("stty rows 5 cols 7 && stty size").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while child.try_wait().ok()?.is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut out = String::new();
        child.stdout.take()?.read_to_string(&mut out).ok()?;
        Some(out.contains("5 7"))
    })();
    (works != Some(true)).then_some("script(1) can't give a command a pseudo-terminal")
}

/// A US Letter document with `pages` pages, in a directory of the test's own.
fn fixture(test: &str, pages: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("clview-tmux-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("many.pdf");
    std::fs::write(&pdf, crate::fixtures::letter("Tmux test", pages)).unwrap();
    pdf
}

/// What a private server mustn't take from the environment the tests run in, as whatever starts it
/// hands its environment on to its panes: a tmux the tests run in, and what says which colours text
/// cells are drawn in.
const NOT_INHERITED: [&str; 4] = ["TMUX", "TMUX_PANE", "COLORTERM", "NO_COLOR"];

/// A private tmux server, and the script(1) processes its clients run under; all go at the end,
/// the server's socket too (tmux leaves it behind when killed). It starts with `config`.
struct Server {
    socket: String,
    config: PathBuf,
    path: Option<PathBuf>,
    clients: Vec<Child>,
    /// A terminfo database with `xterm-kitty`, for a client that says it is kitty.
    kitty_terminfo: Option<PathBuf>,
}

impl Server {
    fn new(test: &str, config: PathBuf) -> Self {
        Server { socket: format!("clview-test-{test}-{}", std::process::id()), config, path: None, clients: Vec::new(), kitty_terminfo: None }
    }

    /// A tmux command, outside any tmux the tests run in: its output when it succeeds. One that
    /// starts the server hands its environment on to the panes, so it has the tests' own config too.
    fn run(&self, args: &[&str]) -> Option<Vec<u8>> {
        let mut command = tmux();
        command.arg("-L").arg(&self.socket).args(args);
        for name in NOT_INHERITED {
            command.env_remove(name);
        }
        let out = command.output().ok()?;
        out.status.success().then_some(out.stdout)
    }

    fn tmux(&self, args: &[&str]) -> Vec<u8> {
        self.run(args).unwrap_or_default()
    }

    /// Note where the server's socket is, once it runs, to remove it at the end.
    fn started(&mut self) {
        let path = PathBuf::from(String::from_utf8_lossy(&self.tmux(&["display-message", "-p", "#{socket_path}"])).trim());
        self.path = path.file_name().is_some_and(|name| *name == *self.socket).then_some(path);
    }

    /// A client on a new pseudo-terminal, running `line` (a tmux command); what tmux writes to its
    /// terminal collects in the buffer returned.
    fn client(&mut self, line: &str) -> Arc<Mutex<Vec<u8>>> {
        // Any terminal type tmux knows will do: `clv` is told the protocol, and tmux passes the
        // escape codes through whatever it thinks the terminal is. xterm-256color is in every
        // terminfo database; kitty's own entry isn't.
        let line = format!("stty rows 58 cols 200 && exec tmux -L {} -f '{}' {line}", self.socket, self.config.display());
        let mut client = script(&line);
        client.env("PATH", crate::bin::tmux_path());
        for name in NOT_INHERITED {
            client.env_remove(name);
        }
        client.env("TERM", "xterm-256color");
        if let Some(terminfo) = &self.kitty_terminfo {
            client.env("TERM", "xterm-kitty").env("TERMINFO", terminfo);
        }
        let mut client = client.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut stdout = client.stdout.take().unwrap();
        self.clients.push(client);
        let output = Arc::new(Mutex::new(Vec::new()));
        let collected = output.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1 << 16];
            while let Ok(n) = stdout.read(&mut buf) {
                if n == 0 {
                    break;
                }
                collected.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        output
    }

    /// The image ids the pane's placeholder cells name.
    fn on_screen(&self) -> HashSet<u32> {
        self.on_screen_of("view:0")
    }

    /// The image ids the placeholder cells of `pane` name.
    fn on_screen_of(&self, pane: &str) -> HashSet<u32> {
        on_screen(&self.tmux(&["capture-pane", "-p", "-e", "-t", pane]))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
        if let Some(path) = &self.path {
            let _ = std::fs::remove_file(path);
        }
        for client in &mut self.clients {
            let _ = client.kill();
            let _ = client.wait();
        }
    }
}

/// `clv` on a 12-page document in a private tmux server, in session `view`, with one client: the
/// server, and what that client's terminal gets. `None`, with a warning, where tmux or script(1)
/// can't run.
fn start(test: &str) -> Option<(Server, Arc<Mutex<Vec<u8>>>)> {
    if let Some(what) = missing() {
        eprintln!("warning: skipped: {what} here");
        return None;
    }
    let pdf = fixture(test, 12);
    // Passthrough on, as `clv` needs and leaves to the user.
    let config = pdf.with_file_name("tmux.conf");
    std::fs::write(&config, "set -g allow-passthrough on\n").unwrap();
    let view = format!("'{BIN}' '{}' --protocol kitty", pdf.display());
    let mut server = Server::new(test, config);
    // A wide window: two pages side by side, and a screenful of placeholder cells per flip.
    let output = server.client(&format!("new-session -s view \"{view}\""));
    // A tmux that can't start here (say, a terminal type it doesn't know) isn't `clv`'s failure.
    let deadline = Instant::now() + Duration::from_secs(20);
    while server.run(&["has-session"]).is_none() {
        if Instant::now() > deadline {
            eprintln!("warning: skipped: tmux didn't start here");
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    server.started();
    // The first pages on screen.
    let deadline = Instant::now() + Duration::from_secs(60);
    while arrived(&output.lock().unwrap()).len() < 2 {
        assert!(Instant::now() < deadline, "no page arrived");
        std::thread::sleep(Duration::from_millis(50));
    }
    Some((server, output))
}

/// Wait until every image on the pane's screen has arrived in `output`.
fn all_arrive(server: &Server, output: &Mutex<Vec<u8>>, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let shown = server.on_screen();
        let missing: Vec<u32> = shown.difference(&arrived(&output.lock().unwrap())).copied().collect();
        if !shown.is_empty() && missing.is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: images on screen that never reached the terminal: {missing:?} (tmux discarded {} bytes)",
            String::from_utf8_lossy(&server.tmux(&["display", "-p", "#{client_discarded}"])).trim()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The ids of the images whose uploads arrived whole in `out`: from a first chunk (`a=t`) to
/// its last (`m=0`), with nothing else in between.
fn arrived(out: &[u8]) -> HashSet<u32> {
    let text = String::from_utf8_lossy(out);
    let mut ids = HashSet::new();
    let mut upload = None;
    for code in text.split("\x1b_G").skip(1) {
        let control = code.split([';', '\x1b']).next().unwrap_or_default();
        let keys: Vec<(&str, &str)> = control.split(',').filter_map(|kv| kv.split_once('=')).collect();
        let get = |k: &str| keys.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
        if get("a") == Some("t") {
            upload = get("i").and_then(|i| i.parse::<u32>().ok());
        } else if !keys.iter().all(|(k, _)| matches!(*k, "m" | "q")) {
            upload = None;
        }
        if get("m") == Some("0")
            && let Some(id) = upload.take()
        {
            // As the screen's colours name it: the low 24 bits, or the low 8 in the palette
            // (the high byte travels in a diacritic, not in the colour).
            ids.extend([id & 0xFF_FFFF, id & 0xFF]);
        }
    }
    ids
}

/// The image ids the placeholder cells on screen name, by their 24-bit or palette colour.
fn on_screen(capture: &[u8]) -> HashSet<u32> {
    let text = String::from_utf8_lossy(capture);
    let mut ids = HashSet::new();
    for (at, _) in text.match_indices("\u{10EEEE}") {
        let before = &text[..at];
        let Some(sgr) = before.rfind("\x1b[") else { continue };
        let params: Vec<u32> = before[sgr + 2..].trim_end_matches('m').split(';').filter_map(|p| p.parse().ok()).collect();
        if let Some(i) = params.windows(5).position(|w| w[0] == 38 && w[1] == 2) {
            ids.insert(params[i + 2] << 16 | params[i + 3] << 8 | params[i + 4]);
        } else if let Some(i) = params.windows(3).position(|w| w[0] == 38 && w[1] == 5) {
            ids.insert(params[i + 2]);
        }
    }
    ids
}

/// The tests give `clv` the system's directories alone as `PATH`, and a tmux installed
/// elsewhere (Homebrew's) isn't in them: a server of these tests must still find it. Without
/// that, every test here waited 20 s for a server that never started, said it was skipped, and
/// passed.
#[test]
fn a_tmux_outside_the_systems_directories_is_the_one_these_tests_run() {
    // The developer's own `PATH`, as this test binary got it.
    if Command::new("tmux").arg("-V").stdin(Stdio::null()).output().is_err() {
        eprintln!("warning: skipped: no tmux here");
        return;
    }
    let server = Server::new("found", PathBuf::from("/dev/null"));
    assert!(server.run(&["-V"]).is_some(), "tmux is on PATH, and these tests' servers don't find it");
}

#[test]
fn inside_tmux_every_page_on_screen_reaches_the_terminal() {
    let Some((server, output)) = start("flips") else { return };
    for _ in 0..5 {
        server.tmux(&["send-keys", "-t", "view:0", " "]);
        std::thread::sleep(Duration::from_millis(400));
    }
    // Every image the screen shows now must have reached the terminal.
    all_arrive(&server, &output, "after the flips");
    server.tmux(&["send-keys", "-t", "view:0", "q"]);
}

/// The cells, as (row, column), that `written` both erases and writes a placeholder in, the
/// cursor followed through its moves (`H`), erasures (`X`, `K`, `2K`) and characters; passthrough
/// (`ESC P … ESC \`, its ESCs doubled) and other escape codes move nothing. `cols` is the pane's
/// width.
fn erased_and_written(written: &str, cols: u16) -> HashSet<(u16, u16)> {
    let (mut erased, mut drawn) = (HashSet::new(), HashSet::new());
    let (mut row, mut col) = (0u16, 0u16);
    let mut chars = written.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    let mut end = None;
                    for c in chars.by_ref() {
                        if c.is_ascii_digit() || c == ';' || c == '?' {
                            params.push(c);
                        } else {
                            end = Some(c);
                            break;
                        }
                    }
                    let numbers: Vec<u16> = params.split(';').map(|n| n.parse().unwrap_or(0)).collect();
                    let n = |i: usize| numbers.get(i).copied().unwrap_or(0);
                    let span = |row: u16, from: u16, to: u16, erased: &mut HashSet<(u16, u16)>| erased.extend((from..to).map(|c| (row, c)));
                    match end {
                        Some('H') => (row, col) = (n(0).saturating_sub(1), n(1).saturating_sub(1)),
                        Some('X') => span(row, col, col.saturating_add(n(0).max(1)), &mut erased),
                        Some('K') if n(0) == 2 => span(row, 0, cols, &mut erased),
                        Some('K') if n(0) == 0 => span(row, col, cols, &mut erased),
                        _ => {}
                    }
                }
                // Passthrough, to its end: ESC \ where an ESC isn't doubled.
                Some('P') => {
                    while let Some(c) = chars.next() {
                        if c == '\x1b' && chars.next() == Some('\\') {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\u{10EEEE}' => {
                drawn.insert((row, col));
                col = col.saturating_add(1);
                // Its marks, from kitty's table of diacritics: none of them ASCII, none a cell.
                while chars.peek().is_some_and(|c| !c.is_ascii() && *c != '\u{10EEEE}') {
                    chars.next();
                }
            }
            c if c.is_control() => {}
            _ => col = col.saturating_add(1),
        }
    }
    erased.intersection(&drawn).copied().collect()
}

/// A page turn inside tmux writes the new page's placeholder cells over the old one's, erasing only
/// the cells nothing covers now: tmux paints the terminal between the reads of a long draw, and a
/// screen erased first and filled after showed there as a blank between two pages.
#[test]
fn inside_tmux_a_page_turn_writes_over_the_page_before() {
    let Some((server, output)) = start("turn") else { return };
    all_arrive(&server, &output, "the first pages");
    // What `clv` writes to the pane from now on, as it writes it.
    let piped = std::env::temp_dir().join(format!("clview-tmux-turn-{}", std::process::id())).join("piped");
    server.tmux(&["pipe-pane", "-O", "-t", "view:0", &format!("cat > '{}'", piped.display())]);
    std::thread::sleep(Duration::from_millis(300));
    let before = server.on_screen();
    server.tmux(&["send-keys", "-t", "view:0", " "]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while server.on_screen() == before {
        assert!(Instant::now() < deadline, "the page didn't turn");
        std::thread::sleep(Duration::from_millis(100));
    }
    all_arrive(&server, &output, "the next pages");
    let cols = String::from_utf8_lossy(&server.tmux(&["display", "-p", "-t", "view:0", "#{pane_width}"])).trim().parse().unwrap();
    server.tmux(&["send-keys", "-t", "view:0", "q"]);
    std::thread::sleep(Duration::from_millis(300));
    let written = String::from_utf8_lossy(&std::fs::read(&piped).unwrap()).into_owned();
    assert!(written.contains('\u{10EEEE}'), "the page turn wrote no placeholder cells");
    let both = erased_and_written(&written, cols);
    assert!(both.is_empty(), "{} cells of the page erased before it was written over them", both.len());
}

#[test]
fn erased_and_written_follows_the_cursor() {
    let p = "\x1b[38;5;7m\u{10EEEE}\u{0595}\u{0305}\u{10EEEE}\x1b[39m";
    // A row erased, then drawn: both cells; written over, its gap and its end erased: none.
    assert_eq!(erased_and_written(&format!("\x1b[3;1H\x1b[2K\x1b[3;5H{p}"), 10), HashSet::from([(2, 4), (2, 5)]));
    assert_eq!(erased_and_written(&format!("\x1b[3;1H\x1b[4X\x1b[3;5H{p}\x1b[3;7H\x1b[K"), 10), HashSet::new());
    // Erasing past the cells drawn, or after them on the row, counts too; passthrough moves nothing.
    assert_eq!(erased_and_written(&format!("\x1b[3;5H{p}\x1b[3;6H\x1b[2X"), 10), HashSet::from([(2, 5)]));
    assert_eq!(erased_and_written(&format!("\x1bPtmux;\x1b\x1b_Gi=1;x\x1b\x1b\\\x1b\\\x1b[1;1H{p}\x1b[1;2H\x1b[K"), 10), HashSet::from([(0, 1)]));
}

#[test]
fn pages_turned_while_the_pane_is_hidden_arrive_once_it_shows() {
    let Some((server, output)) = start("hidden") else { return };
    // Another window in front: tmux throws away what goes through passthrough from the pane.
    server.tmux(&["new-window", "-t", "view", "sleep 600"]);
    std::thread::sleep(Duration::from_millis(300));
    // To the last pages, which weren't sent ahead: rendered and sent while the pane is hidden.
    server.tmux(&["send-keys", "-t", "view:0", "G"]);
    std::thread::sleep(Duration::from_millis(1500));
    server.tmux(&["select-window", "-t", "view:0"]);
    all_arrive(&server, &output, "after the pane showed again");
    server.tmux(&["send-keys", "-t", "view:0", "q"]);
}

#[test]
fn a_terminal_that_attaches_later_gets_the_pages_too() {
    let Some((mut server, _)) = start("second") else { return };
    // A second client on the same session: tmux sends it what goes through passthrough from now
    // on, and the pages were sent before.
    let second = server.client("attach-session -t view");
    all_arrive(&server, &second, "in the second terminal");
    server.tmux(&["send-keys", "-t", "view:0", "q"]);
}

/// Inside tmux, a page tinted for a search is another image, sent like any page: the pages on
/// screen are no longer the ones they were, and a terminal that attaches later gets them tinted.
#[test]
fn inside_tmux_a_tinted_page_reaches_a_terminal_that_attaches_later() {
    let Some((mut server, output)) = start("tinted") else { return };
    all_arrive(&server, &output, "before the search");
    let plain = server.on_screen();
    // Every page says "… page N": the first is the reader's match, the one beside it another's.
    server.tmux(&["send-keys", "-t", "view:0", "/page", "Enter"]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while server.on_screen().is_empty() || !server.on_screen().is_disjoint(&plain) {
        assert!(Instant::now() < deadline, "the pages on screen were never sent again, tinted");
        std::thread::sleep(Duration::from_millis(100));
    }
    all_arrive(&server, &output, "tinted");
    let second = server.client("attach-session -t view");
    all_arrive(&server, &second, "in the second terminal");
    // tmux hands its client's terminal what went through passthrough as it was written: the page
    // with the reader's match and the one beside it, each in its colour. Waited for, since what
    // tmux tells of an upload and what has reached this end of the client's terminal aren't one
    // moment, and a page tmux dropped on a busy machine is sent again.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let pages = crate::view_pager::pngs(&String::from_utf8_lossy(&second.lock().unwrap()));
        let has = |colour: [u8; 3]| pages.iter().any(|(_, page)| page.pixels().any(|pixel| pixel.0 == colour));
        if has([255, 170, 60]) && has([255, 236, 130]) {
            break;
        }
        let said = (pages.len(), has([255, 170, 60]), has([255, 236, 130]));
        assert!(
            Instant::now() < deadline,
            "of {} pages that reached the second terminal, the reader's match tinted: {}, another: {}",
            said.0,
            said.1,
            said.2
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    server.tmux(&["send-keys", "-t", "view:0", "BSpace", "q"]);
}

#[test]
fn an_off_allow_passthrough_is_left_as_it_was() {
    if !has_tmux() {
        eprintln!("warning: skipped: no tmux here");
        return;
    }
    let pdf = fixture("passthrough", 2);
    let dir = pdf.parent().unwrap().to_path_buf();
    // tmux's own defaults, under which `allow-passthrough` is off. No client: `clv` runs in
    // panes of a detached session, and is told the protocol.
    let mut server = Server::new("passthrough", PathBuf::from("/dev/null"));
    if server.run(&["-f", "/dev/null", "new-session", "-d", "-s", "pt", "sleep 600"]).is_none() {
        eprintln!("warning: skipped: tmux didn't start here");
        return;
    }
    server.started();
    let global = server.run(&["show-options", "-g", "allow-passthrough"]);
    if global.is_none() {
        eprintln!("warning: skipped: this tmux has no allow-passthrough (before 3.3, it passes everything)");
        return;
    }
    // The pane's own setting, if any, and whether stdout goes to a file: `clv` stops where
    // nothing would show, and goes on otherwise; never does the pane's setting change.
    let cases = [
        ("inherited off", None, false),
        ("off for the pane", Some("off"), false),
        ("inherited off, to a file", None, true),
        ("on for the pane", Some("on"), false),
    ];
    for (n, (what, own, to_file)) in cases.into_iter().enumerate() {
        let file = |name: &str| dir.join(format!("{name}-{n}")).display().to_string();
        let out = if to_file { format!(" >'{}'", file("out")) } else { String::new() };
        // The pane waits for its setting before `clv` runs.
        let line = format!(
            "while [ ! -e '{go}' ]; do sleep 0.1; done; '{BIN}' '{pdf}' --protocol kitty --no-pager 2>'{err}'{out}; \
             echo $? >'{status}.tmp'; mv '{status}.tmp' '{status}'; exec sleep 600",
            go = file("go"),
            pdf = pdf.display(),
            err = file("err"),
            status = file("status"),
        );
        let pane = server.tmux(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "pt", "sh", "-c", &line]);
        let pane = String::from_utf8_lossy(&pane).trim().to_string();
        assert!(pane.starts_with('%'), "{what}: no pane");
        if let Some(value) = own {
            server.tmux(&["set-option", "-p", "-t", &pane, "allow-passthrough", value]);
        }
        let setting = || String::from_utf8_lossy(&server.tmux(&["show-options", "-p", "-t", &pane, "allow-passthrough"])).into_owned();
        let before = setting();
        assert_eq!(before.is_empty(), own.is_none(), "{what}: {before:?}");
        std::fs::write(file("go"), "").unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Ok(status) = std::fs::read_to_string(file("status")) {
                break status.trim().to_string();
            }
            assert!(Instant::now() < deadline, "{what}: view didn't finish");
            std::thread::sleep(Duration::from_millis(50));
        };
        let err = std::fs::read_to_string(file("err")).unwrap_or_default();
        assert_eq!(setting(), before, "{what}: the pane's setting changed; {err}");
        let on = own == Some("on");
        assert_eq!(status == "0", on || to_file, "{what}: exit {status}; {err}");
        if !on {
            // It says how to turn it on, for this very pane.
            assert!(err.contains(&format!("`tmux set -p -t {pane} allow-passthrough on`")), "{what}: {err}");
        }
        if to_file {
            assert!(std::fs::metadata(file("out")).is_ok_and(|m| m.len() > 0), "{what}: nothing written");
        }
    }
    assert_eq!(server.run(&["show-options", "-g", "allow-passthrough"]), global, "the global setting changed");
}

/// A private tmux server with one client, its session `print` running a shell: the server, the
/// shell's pane, what the client's terminal gets, and a one-page document to print. `None`, with
/// a warning, where tmux or script(1) can't run.
fn shell(test: &str) -> Option<Shell> {
    shell_on(test, false)
}

/// [`shell`], its client saying it is kitty when `kitty` is set: tmux then says so too, as it does
/// for the real thing. `None`, with a warning, where no terminfo entry can be made for that.
fn shell_on(test: &str, kitty: bool) -> Option<Shell> {
    if let Some(what) = missing() {
        eprintln!("warning: skipped: {what} here");
        return None;
    }
    let pdf = fixture(test, 1);
    let config = pdf.with_file_name("tmux.conf");
    std::fs::write(&config, "set -g allow-passthrough on\n").unwrap();
    let mut server = Server::new(test, config);
    if kitty {
        let terminfo = pdf.with_file_name("terminfo");
        if !make_kitty_terminfo(&terminfo) {
            eprintln!("warning: skipped: infocmp and tic can't make a terminfo entry here");
            return None;
        }
        server.kitty_terminfo = Some(terminfo);
    }
    let output = server.client("new-session -s print sh");
    let deadline = Instant::now() + Duration::from_secs(20);
    while server.run(&["has-session"]).is_none() {
        if Instant::now() > deadline {
            eprintln!("warning: skipped: tmux didn't start here");
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    server.started();
    let pane = String::from_utf8_lossy(&server.tmux(&["display-message", "-p", "-t", "print", "#{pane_id}"])).trim().to_string();
    Some(Shell { server, pane, output, pdf })
}

/// What [`shell`] starts.
struct Shell {
    server: Server,
    pane: String,
    output: Arc<Mutex<Vec<u8>>>,
    pdf: PathBuf,
}

/// The graphics commands in `out` with action `action`: the image id of each, in order.
fn ids_of(out: &[u8], action: &str) -> Vec<u32> {
    let text = String::from_utf8_lossy(out);
    text.split("\x1b_G")
        .skip(1)
        .filter_map(|code| {
            let control = code.split([';', '\x1b']).next().unwrap_or_default();
            let keys: Vec<(&str, &str)> = control.split(',').filter_map(|kv| kv.split_once('=')).collect();
            let get = |k: &str| keys.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
            (get("a") == Some(action) && (action != "d" || get("d") == Some("I"))).then(|| get("i")?.parse().ok()).flatten()
        })
        .collect()
}

/// Run `line` in `pane`'s shell, and wait until it is done.
fn in_pane(server: &Server, pane: &str, line: &str, done: &std::path::Path) {
    let _ = std::fs::remove_file(done);
    server.tmux(&["send-keys", "-t", pane, &format!("{line}; touch '{}'", done.display()), "Enter"]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done.exists() {
        assert!(Instant::now() < deadline, "{line}: never done");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Print `pdf` in `pane`, and wait for its image to reach the terminal: what the terminal got from
/// this run (everything after `output`'s first `from` bytes), and the image's id.
fn print(server: &Server, pane: &str, output: &Mutex<Vec<u8>>, pdf: &std::path::Path) -> (Vec<u8>, u32) {
    let from = output.lock().unwrap().len();
    in_pane(server, pane, &format!("'{BIN}' '{}' --protocol kitty", pdf.display()), &pdf.with_file_name("done"));
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let got = output.lock().unwrap()[from..].to_vec();
        // Deletes go before the page, so once its image is in, they are too.
        if let Some(&id) = ids_of(&got, "t").last() {
            return (got, id);
        }
        assert!(Instant::now() < deadline, "the page never reached the terminal");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The records of pictures printed, as tmux keeps them.
fn recorded(server: &Server) -> String {
    String::from_utf8_lossy(&server.tmux(&["show-options", "-sqv", "@clv-printed"])).trim().to_string()
}

/// A page printed inside tmux stays in the terminal for its placeholder cells; once no pane holds
/// them (the history cleared), the next run deletes it from the terminal, and only it.
#[test]
fn a_page_printed_inside_tmux_goes_from_the_terminal_once_no_pane_holds_it() {
    let Some(Shell { server, pane, output, pdf }) = shell("printed") else { return };
    let (_, a) = print(&server, &pane, &output, &pdf);
    assert_eq!(recorded(&server), format!("{pane}:{a}"));
    // Still in the pane: kept.
    let (got, b) = print(&server, &pane, &output, &pdf);
    assert_eq!(ids_of(&got, "d"), [0u32; 0], "deleted while the pane shows it");
    assert_eq!(recorded(&server), format!("{pane}:{a} {pane}:{b}"));
    in_pane(&server, &pane, "clear && tmux clear-history", &pdf.with_file_name("cleared"));
    let (got, c) = print(&server, &pane, &output, &pdf);
    assert_eq!(ids_of(&got, "d"), [a, b]);
    assert_eq!(recorded(&server), format!("{pane}:{c}"));
}

/// A page behind a full-screen program (the pane on its alternate screen) is still the pane's,
/// even with no row of it left in the history; once the pane closes, the next run, in another
/// pane, deletes it.
#[test]
fn a_page_behind_a_full_screen_program_stays_until_its_pane_closes() {
    let Some(Shell { server, pane, output, pdf }) = shell("alternate") else { return };
    let (_, a) = print(&server, &pane, &output, &pdf);
    in_pane(&server, &pane, "tmux clear-history && printf '\\033[?1049h\\033[2J'", &pdf.with_file_name("alternate"));
    assert_eq!(String::from_utf8_lossy(&server.tmux(&["display-message", "-p", "-t", &pane, "#{alternate_on}"])).trim(), "1");
    let other = String::from_utf8_lossy(&server.tmux(&["split-window", "-t", &pane, "-P", "-F", "#{pane_id}", "sh"])).trim().to_string();
    let (got, b) = print(&server, &other, &output, &pdf);
    assert_eq!(ids_of(&got, "d"), [0u32; 0], "deleted from behind the alternate screen");
    server.tmux(&["kill-pane", "-t", &pane]);
    let (got, _) = print(&server, &other, &output, &pdf);
    assert_eq!(ids_of(&got, "d"), [a]);
    assert!(recorded(&server).contains(&format!("{other}:{b}")));
}

/// An `xterm-kitty` entry in the terminfo database `dir`, a copy of xterm-256color's under that
/// name: kitty's own isn't in every database, and tmux won't start on a terminal it can't look up.
fn make_kitty_terminfo(dir: &std::path::Path) -> bool {
    let Ok(entry) = Command::new("infocmp").args(["-x", "xterm-256color"]).env_remove("TERMINFO").output() else { return false };
    if !entry.status.success() {
        return false;
    }
    let source = dir.with_file_name("xterm-kitty.terminfo");
    let named: Vec<String> = String::from_utf8_lossy(&entry.stdout)
        .lines()
        .map(|line| if line.starts_with("xterm-256color|") { "xterm-kitty|a copy of xterm-256color,".to_string() } else { line.to_string() })
        .collect();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(&source, named.join("\n") + "\n").unwrap();
    Command::new("tic").args(["-x", "-o"]).arg(dir).arg(&source).output().is_ok_and(|out| out.status.success())
}

/// `--help` inside tmux: the image reaches the terminal, its placeholder cells sit to the right of
/// the first lines with those lines intact, and the cursor comes back for the rest. Run again, it
/// replaces the same image rather than adding one, and nothing is recorded to delete later.
#[test]
fn inside_tmux_help_shows_the_icon_beside_its_first_lines_and_keeps_one_image() {
    let Some(Shell { server, pane, output, pdf }) = shell_on("help", true) else { return };
    let plain = String::from_utf8(crate::bin::clv().arg("--help").output().unwrap().stdout).unwrap();
    let plain: Vec<&str> = plain.lines().collect();
    // What the terminal got from this run, once its image is in and placed: the placement comes after
    // the image, perhaps in a later read.
    let help = |done: &str| {
        let from = output.lock().unwrap().len();
        in_pane(&server, &pane, &format!("'{BIN}' --help"), &pdf.with_file_name(done));
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let got = output.lock().unwrap()[from..].to_vec();
            if !ids_of(&got, "t").is_empty() && !ids_of(&got, "p").is_empty() {
                return got;
            }
            assert!(Instant::now() < deadline, "the icon never reached the terminal, or was never placed");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let first = help("first");
    let [id] = ids_of(&first, "t")[..] else { panic!("sent more than one image: {:?}", ids_of(&first, "t")) };
    assert_eq!(ids_of(&first, "p"), [id], "one virtual placement");

    let deadline = Instant::now() + Duration::from_secs(60);
    let screen = loop {
        let screen = String::from_utf8_lossy(&server.tmux(&["capture-pane", "-p", "-S", "-", "-t", &pane])).into_owned();
        if screen.lines().filter(|line| line.contains('\u{10EEEE}')).count() == 5 && screen.contains(plain[plain.len() - 1]) {
            break screen;
        }
        assert!(Instant::now() < deadline, "the icon's five rows never filled: {screen}");
        std::thread::sleep(Duration::from_millis(50));
    };
    let lines: Vec<&str> = screen.lines().collect();
    let at = lines.iter().position(|line| line.starts_with(plain[0])).unwrap();
    for row in 0..5 {
        let line = lines[at + row];
        assert!(line.starts_with(plain[row]), "row {row} lost its text: {line:?}");
        let cells = line.chars().filter(|c| *c == '\u{10EEEE}').count();
        let before = line.chars().position(|c| c == '\u{10EEEE}').unwrap();
        assert!(before >= plain[row].chars().count() + 2, "row {row} too close to its text: {line:?}");
        // Diacritics on the row's first cell take no cell of their own, so these count cells.
        assert_eq!(before + cells, 100, "row {row} doesn't end at the help's width: {line:?}");
    }
    for row in 5..plain.len() {
        assert_eq!(lines[at + row].trim_end(), plain[row], "the text after the icon moved");
    }
    assert!(server.on_screen_of(&pane).is_subset(&arrived(&first)), "cells for an image that never arrived");

    let second = help("second");
    assert_eq!(ids_of(&second, "t"), [id], "a second image in the terminal");
    assert_eq!(ids_of(&second, "d"), [0u32; 0]);
    assert_eq!(recorded(&server), "", "the icon needs no record: it replaces itself");
}

/// A terminal not known to show images, inside tmux, gets text cells and is told why: tmux keeps
/// them as it keeps any text, nothing goes through passthrough, and there is nothing to record.
#[test]
fn inside_tmux_a_terminal_without_the_protocol_gets_text_cells_the_pane_keeps() {
    let Some(Shell { server, pane, output, pdf }) = shell("text") else { return };
    let err = pdf.with_file_name("err");
    let from = output.lock().unwrap().len();
    in_pane(&server, &pane, &format!("'{BIN}' '{}' 2>'{}'", pdf.display(), err.display()), &pdf.with_file_name("done"));
    let said = std::fs::read_to_string(&err).unwrap();
    assert!(said.contains("not known to show images") && said.contains("drawing text cells instead"), "{said}");
    let capture = String::from_utf8_lossy(&server.tmux(&["capture-pane", "-p", "-e", "-t", &pane])).into_owned();
    assert!(capture.contains("\x1b[48;") || capture.contains("\x1b[38;"), "{capture:?}");
    assert!(!String::from_utf8_lossy(&output.lock().unwrap()[from..]).contains("\x1bPtmux;"));
    assert_eq!(recorded(&server), "");
}

/// A terminal known to show images, in a pane that doesn't pass them, stops rather than falling back
/// to text cells: one command gets the images.
#[test]
fn inside_tmux_a_pane_without_passthrough_stops_rather_than_drawing_text() {
    let Some(Shell { server, pane, pdf, .. }) = shell_on("text-off", true) else { return };
    server.tmux(&["set-option", "-p", "-t", &pane, "allow-passthrough", "off"]);
    let err = pdf.with_file_name("err");
    in_pane(&server, &pane, &format!("clear; '{BIN}' '{}' 2>'{}'", pdf.display(), err.display()), &pdf.with_file_name("done"));
    let said = std::fs::read_to_string(&err).unwrap();
    assert!(said.contains("allow-passthrough"), "{said}");
    let capture = String::from_utf8_lossy(&server.tmux(&["capture-pane", "-p", "-e", "-t", &pane])).into_owned();
    assert!(!capture.contains("\x1b[48;"), "{capture:?}");
}

/// Inside tmux it is tmux that answers about the background, with the pane's own colour; and asking
/// leaves the pager's keys working: `D` turns the page and says so, and `q` quits.
#[cfg(feature = "word")]
#[test]
fn inside_tmux_markdown_takes_the_panes_colour_and_d_turns_it() {
    let Some(Shell { server, pane, pdf, .. }) = shell("dark-pane") else { return };
    let notes = pdf.with_file_name("notes.md");
    std::fs::write(&notes, "# One\n\nSome text.\n").unwrap();
    server.tmux(&["select-pane", "-t", &pane, "-P", "bg=#000000"]);
    let capture = || String::from_utf8_lossy(&server.tmux(&["capture-pane", "-p", "-e", "-t", &pane])).into_owned();
    let until = |what: &str, done: &dyn Fn(&str) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(&capture()) {
            assert!(Instant::now() < deadline, "{what} never happened: {:?}", capture());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let white = |c: &str| ["48;2;255;255;255", "48;5;231", "48;5;15"].iter().any(|code| c.contains(code));
    server.tmux(&["send-keys", "-t", &pane, &format!("'{BIN}' '{}' --protocol blocks --pager", notes.display()), "Enter"]);
    until("the page", &|c| c.contains("page 1/1"));
    assert!(!white(&capture()), "white on a black pane: {:?}", capture());
    server.tmux(&["send-keys", "-t", &pane, "D"]);
    until("turned to white", &|c| c.contains("dark on light") && white(c));
    server.tmux(&["send-keys", "-t", &pane, "D"]);
    until("turned back", &|c| c.contains("light on dark") && !white(c));
    server.tmux(&["send-keys", "-t", &pane, "q"]);
    until("the shell back", &|c| !c.contains("light on dark"));
}

/// Each image whose upload arrived whole in `out`, its size in pixels: the chunks of one (`a=t`, then
/// those with only `m` and `q`, to `m=0`) gathered from wherever tmux put them among its own output.
#[cfg(feature = "word")]
fn sizes_sent(out: &[u8]) -> Vec<(u32, u32)> {
    use base64::Engine as _;
    let text = String::from_utf8_lossy(out);
    let (mut sizes, mut payload) = (Vec::new(), None::<String>);
    for code in text.split("\x1b_G").skip(1) {
        let body = code.split('\x1b').next().unwrap_or_default();
        let (control, data) = body.split_once(';').unwrap_or((body, ""));
        let keys: Vec<(&str, &str)> = control.split(',').filter_map(|kv| kv.split_once('=')).collect();
        let get = |k: &str| keys.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
        if get("a") == Some("t") && get("f") == Some("100") {
            payload = Some(data.to_owned());
        } else if keys.iter().all(|(k, _)| matches!(*k, "m" | "q")) {
            if let Some(payload) = payload.as_mut() {
                payload.push_str(data);
            }
        } else {
            payload = None;
        }
        if get("m") == Some("0")
            && let Some(payload) = payload.take()
            && let Ok(png) = base64::engine::general_purpose::STANDARD.decode(&payload)
        {
            sizes.push(crate::view::png_size(&png));
        }
    }
    sizes
}

/// Inside tmux the pane is the window: a Markdown page is the pane's shape (at the cell tmux says, or
/// the one assumed), and the pane resized lays the document out again once it has held, the new pages
/// the new pane's shape.
#[cfg(feature = "word")]
#[test]
fn inside_tmux_a_pane_resized_lays_the_document_out_again() {
    let Some(Shell { server, pane, output, pdf }) = shell("resize") else { return };
    let notes = pdf.with_file_name("long.md");
    let long: String = (1..=60).map(|n| format!("Paragraph {n}, with words enough in it to fill a line or two of a page.\n\n")).collect();
    std::fs::write(&notes, long).unwrap();
    let from = output.lock().unwrap().len();
    // The pages sent so far, by their shape: tmux hands its client what was passed through, unwrapped.
    let shapes = || sizes_sent(&output.lock().unwrap()[from..]);
    let shaped = |(x, y): &(u32, u32), w: f32, h: f32| (*x as f32 / *y as f32 - w / h).abs() < 0.01;
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < deadline, "{what} never happened");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // The pane's columns and rows, as tmux has them.
    let pane_size = || {
        let size = String::from_utf8_lossy(&server.tmux(&["display-message", "-p", "-t", &pane, "#{pane_width} #{pane_height}"])).into_owned();
        let mut parts = size.split_whitespace().map(|n| n.parse::<f32>().unwrap());
        (parts.next().unwrap(), parts.next().unwrap())
    };
    // The client is 200 × 58, the pane 200 columns, which hold a book of two pages, each
    // (200 − 2) / 2 = 99 columns wide, as tall as the pane less the status line; the cell is the 10 × 20
    // assumed, tmux's client being on a pseudo-terminal that reports no pixels.
    let (cols, rows) = pane_size();
    assert!(cols >= 200.0 && rows >= 40.0, "{cols} × {rows}");
    server.tmux(&["send-keys", "-t", &pane, &format!("'{BIN}' '{}' --protocol kitty", notes.display()), "Enter"]);
    until("a book's page", &|| shapes().iter().any(|s| shaped(s, ((cols - 2.0) / 2.0).floor() * 5.64, (rows - 1.0) * 11.28)));
    // Resized to 100 × 30: one page as wide as the pane, as tall as it less the status line, after the
    // hold.
    server.tmux(&["set-option", "-g", "window-size", "manual"]);
    server.tmux(&["resize-window", "-t", &pane, "-x", "100", "-y", "30"]);
    let (cols, rows) = pane_size();
    assert!(cols < 200.0 && rows < 40.0, "{cols} × {rows}");
    until("the resized pane's page", &|| shapes().iter().any(|s| shaped(s, cols * 5.64, (rows - 1.0) * 11.28)));
    server.tmux(&["send-keys", "-t", &pane, "q"]);
}

/// Inside tmux, `3.` lays a Markdown file out in three columns of the pane, as tall as it, at once.
#[cfg(feature = "word")]
#[test]
fn inside_tmux_a_count_to_a_row_lays_markdown_out_in_columns_of_the_pane() {
    let Some(Shell { server, pane, output, pdf }) = shell("columns") else { return };
    let notes = pdf.with_file_name("long.md");
    let long: String = (1..=60).map(|n| format!("Paragraph {n}, with words enough in it to fill a line or two of a page.\n\n")).collect();
    std::fs::write(&notes, long).unwrap();
    let from = output.lock().unwrap().len();
    let shapes = || sizes_sent(&output.lock().unwrap()[from..]);
    let shaped = |(x, y): &(u32, u32), w: f32, h: f32| (*x as f32 / *y as f32 - w / h).abs() < 0.01;
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < deadline, "{what} never happened: {:?}", shapes());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let size = String::from_utf8_lossy(&server.tmux(&["display-message", "-p", "-t", &pane, "#{pane_width} #{pane_height}"])).into_owned();
    let mut parts = size.split_whitespace().map(|n| n.parse::<u16>().unwrap());
    let (cols, rows) = (parts.next().unwrap(), parts.next().unwrap());
    server.tmux(&["send-keys", "-t", &pane, &format!("'{BIN}' '{}' --protocol kitty", notes.display()), "Enter"]);
    until("the first pages", &|| !shapes().is_empty());
    server.tmux(&["send-keys", "-t", &pane, "3."]);
    // (cols − 2 × 2) / 3 columns each, as tall as the pane less the status line.
    let column = f32::from((cols - 4) / 3) * 5.64;
    until("three columns", &|| shapes().iter().any(|s| shaped(s, column, f32::from(rows - 1) * 11.28)));
    server.tmux(&["send-keys", "-t", &pane, "q"]);
}

/// A count to a row follows the window's size as the size does: once it has held, in the new room. At
/// three to a row in 100 columns, a pane resized to 26 (which takes two) lays out two columns of 26, and
/// never two of the old 100 first; back at 100, three of 100, never three of 26 first.
#[cfg(feature = "word")]
#[test]
fn inside_tmux_a_count_to_a_row_follows_a_resize_once_it_has_held() {
    let Some(Shell { server, pane, output, pdf }) = shell("columns-resize") else { return };
    let notes = pdf.with_file_name("long.md");
    let long: String = (1..=60).map(|n| format!("Paragraph {n}, with words enough in it to fill a line or two of a page.\n\n")).collect();
    std::fs::write(&notes, long).unwrap();
    let shapes = |from: usize| sizes_sent(&output.lock().unwrap()[from..]);
    let shaped = |(x, y): &(u32, u32), w: f32, h: f32| (*x as f32 / *y as f32 - w / h).abs() < 0.01;
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < deadline, "{what} never happened");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let resize = |cols: u16| {
        server.tmux(&["set-option", "-g", "window-size", "manual"]);
        server.tmux(&["resize-window", "-t", &pane, "-x", &cols.to_string(), "-y", "40"]);
        let size = String::from_utf8_lossy(&server.tmux(&["display-message", "-p", "-t", &pane, "#{pane_width} #{pane_height}"])).into_owned();
        let mut parts = size.split_whitespace().map(|n| n.parse::<u16>().unwrap());
        (parts.next().unwrap(), parts.next().unwrap())
    };
    // A column of `per_row` to a row of `cols`, as tall as `rows` less the status line, by its shape.
    let column = |cols: u16, rows: u16, per_row: u16| (f32::from((cols - 2 * (per_row - 1)) / per_row) * 5.64, f32::from(rows - 1) * 11.28);
    let (cols, rows) = resize(100);
    assert_eq!(cols, 100);
    let from = output.lock().unwrap().len();
    server.tmux(&["send-keys", "-t", &pane, &format!("'{BIN}' '{}' --protocol kitty --per-row 3", notes.display()), "Enter"]);
    let three = column(cols, rows, 3);
    until("three columns of 100", &|| shapes(from).iter().any(|s| shaped(s, three.0, three.1)));
    let from = output.lock().unwrap().len();
    let (narrow, rows) = resize(26);
    let (two, old_two) = (column(narrow, rows, 2), column(cols, rows, 2));
    until("two columns of 26", &|| shapes(from).iter().any(|s| shaped(s, two.0, two.1)));
    assert!(!shapes(from).iter().any(|s| shaped(s, old_two.0, old_two.1)), "two columns of the old room first: {:?}", shapes(from));
    let from = output.lock().unwrap().len();
    let (cols, rows) = resize(100);
    let (three, three_narrow) = (column(cols, rows, 3), column(narrow, rows, 3));
    until("three columns of 100 again", &|| shapes(from).iter().any(|s| shaped(s, three.0, three.1)));
    assert!(!shapes(from).iter().any(|s| shaped(s, three_narrow.0, three_narrow.1)), "three columns of 26 first: {:?}", shapes(from));
    server.tmux(&["send-keys", "-t", &pane, "q"]);
}

/// The pager's text cells are the pane's, however tmux shows it: drawn and turned with no passthrough
/// and nothing asked of tmux about what reached the terminal.
#[test]
fn inside_tmux_the_pager_draws_text_cells_in_the_pane() {
    let Some(Shell { server, pane, output, pdf }) = shell("text-pager") else { return };
    std::fs::write(&pdf, crate::fixtures::letter("Two", 2)).unwrap();
    let from = output.lock().unwrap().len();
    let capture = || String::from_utf8_lossy(&server.tmux(&["capture-pane", "-p", "-e", "-t", &pane])).into_owned();
    let until = |what: &str, done: &dyn Fn(&str) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(&capture()) {
            assert!(Instant::now() < deadline, "{what} never happened: {:?}", capture());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    server.tmux(&["send-keys", "-t", &pane, &format!("'{BIN}' '{}' --protocol blocks --per-row 1", pdf.display()), "Enter"]);
    until("page 1", &|c| c.contains("page 1/2") && c.contains("\x1b[48;"));
    server.tmux(&["send-keys", "-t", &pane, "n"]);
    until("page 2", &|c| c.contains("page 2/2") && c.contains("\x1b[48;"));
    server.tmux(&["send-keys", "-t", &pane, "q"]);
    until("the shell back", &|c| !c.contains("page 2/2"));
    assert!(!String::from_utf8_lossy(&output.lock().unwrap()[from..]).contains("\x1bPtmux;"));
    assert_eq!(recorded(&server), "");
}

/// What a stream shows, once its escape sequences are taken out: control sequences, the string
/// ones (passthrough among them, its ESCs doubled), which end with ST, and a character set named.
fn visible(text: &str) -> String {
    let (mut out, mut chars) = (String::new(), text.chars());
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                chars.by_ref().find(|c| ('@'..='~').contains(c));
            }
            Some(']' | '_' | 'P') => {
                while let Some(c) = chars.next() {
                    if c == '\x1b' && chars.next() == Some('\\') {
                        break;
                    }
                }
            }
            // A character set named, as tmux does around its own drawing: `ESC ( B`.
            Some('(' | ')') => {
                chars.next();
            }
            _ => {}
        }
    }
    out
}

/// The marks of the placeholder cell that follows the first `before` in `shown`, a capture with
/// its escape sequences taken out: the combining characters after it, which name its row, its
/// column and its image's high byte.
fn marks_after(shown: &str, before: &str) -> Option<Vec<char>> {
    let rest = &shown[shown.find(before)? + before.len()..];
    Some(rest.chars().take_while(|c| !c.is_ascii() && *c != '\u{10EEEE}').collect())
}

/// What the pane `view:0` shows, its escape sequences taken out.
fn shown(server: &Server) -> String {
    visible(&String::from_utf8_lossy(&server.tmux(&["capture-pane", "-p", "-e", "-t", "view:0"])))
}

/// Wait until `done` holds for what the pane `view:0` shows.
fn until(server: &Server, what: &str, done: &dyn Fn(&str) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(&shown(server)) {
        assert!(Instant::now() < deadline, "{what} never happened: {:?}", shown(server));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Inside tmux a link's label is written over the page's placeholder cells: at a row's first cell
/// and in a row's middle, the page still showing around it, since the placeholder after a label
/// names its row and column outright where a bare one would take them from the label. `Esc` writes
/// the rows as they were, and a terminal that attaches later gets the labels too.
#[test]
fn links_inside_tmux_are_written_over_the_placeholders_and_the_cell_after_names_its_place() {
    if let Some(what) = missing() {
        eprintln!("warning: skipped: {what} here");
        return;
    }
    // Rows and columns as marks: the first two of the protocol's table.
    const FIRST: char = '\u{0305}';
    const SECOND: char = '\u{030D}';
    const CELL: &str = "\u{10EEEE}";
    let pdf = fixture("links", 1);
    std::fs::write(&pdf, crate::fixtures::linked_at_its_edges()).unwrap();
    let config = pdf.with_file_name("tmux.conf");
    std::fs::write(&config, "set -g allow-passthrough on\n").unwrap();
    let mut server = Server::new("links", config);
    let output = server.client(&format!("new-session -s view \"'{BIN}' '{}' --protocol kitty --pager\"", pdf.display()));
    let deadline = Instant::now() + Duration::from_secs(20);
    while server.run(&["has-session"]).is_none() {
        if Instant::now() > deadline {
            eprintln!("warning: skipped: tmux didn't start here");
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    server.started();
    all_arrive(&server, &output, "the page");
    let page = server.on_screen();
    // As drawn: every row starts with a cell that names its row and column 0, and goes on bare.
    let plain = shown(&server);
    let first_row = marks_after(&plain, CELL).unwrap();
    assert_eq!(first_row.get(..2), Some(&[FIRST, FIRST][..]), "{first_row:?}");
    assert!(plain.contains(&format!("{CELL}{CELL}{CELL}")));
    server.tmux(&["send-keys", "-t", "view:0", "f"]);
    until(&server, "the labels", &|c| c.contains(&format!("S{CELL}")) && c.contains(&format!("{CELL}A{CELL}")) && c.contains(&format!("{CELL}D")));
    let labelled = shown(&server);
    // `S` over the page's first cell: the cell after it is its first row's second.
    let after_s = marks_after(&labelled, &format!("S{CELL}")).unwrap();
    assert_eq!(after_s.get(..2), Some(&[FIRST, SECOND][..]), "{after_s:?}");
    assert_eq!(after_s.get(2), first_row.get(2), "the same image");
    // `A` in a row's middle: bare cells before it, and after it a cell with its row, and a column
    // that is neither the first nor the second.
    let row = labelled.lines().find(|line| line.contains(&format!("{CELL}A{CELL}"))).unwrap();
    let row_starts = marks_after(row, CELL).unwrap();
    let after_a = marks_after(row, &format!("A{CELL}")).unwrap();
    assert!(
        after_a.len() >= 2 && after_a[0] == row_starts[0] && after_a[1] != FIRST && after_a[1] != SECOND,
        "{after_a:?} in a row of {row_starts:?}"
    );
    assert_eq!(after_a.get(2), first_row.get(2), "the same image");
    assert!(row.contains(&format!("{CELL}{CELL}A")), "bare cells before the label");
    // `D` at the page's last cell: nothing after it to name.
    let row = labelled.lines().find(|line| line.contains(&format!("{CELL}D"))).unwrap();
    assert!(row.trim_end().ends_with('D'), "{row:?}");
    // The page is the image it was, around the labels.
    assert_eq!(server.on_screen(), page);
    // Esc: the rows as they were.
    server.tmux(&["send-keys", "-t", "view:0", "Escape"]);
    // But for the status line, the last, which the first key changed.
    let rows = |shown: &str| shown.trim_end().rsplit_once('\n').map(|(rows, _)| rows.to_owned());
    until(&server, "the rows as they were", &|c| rows(c).is_some() && rows(c) == rows(&plain));
    assert_eq!(server.on_screen(), page);
    // A terminal that attaches while they show is drawn the labels with the page; the page is
    // sent again for it, and the labels stay through that.
    server.tmux(&["send-keys", "-t", "view:0", "f"]);
    until(&server, "the labels again", &|c| c.contains(&format!("S{CELL}")) && c.contains(&format!("{CELL}A{CELL}")));
    let second = server.client("attach-session -t view");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let drawn = visible(&String::from_utf8_lossy(&second.lock().unwrap()));
        if drawn.contains(&format!("S{CELL}")) && drawn.contains(&format!("A{CELL}")) {
            break;
        }
        assert!(Instant::now() < deadline, "the labels never reached the second terminal: {drawn:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    all_arrive(&server, &second, "in the second terminal");
    until(&server, "the labels still", &|c| c.contains(&format!("S{CELL}")) && c.contains(&format!("{CELL}A{CELL}")) && c.contains("esc cancel"));
    // And still take the keys: `a` is the middle link, to the page's own top, and the labels go.
    server.tmux(&["send-keys", "-t", "view:0", "a"]);
    until(&server, "the labels gone", &|c| !c.is_empty() && !c.contains(&format!("S{CELL}")) && !c.contains(&format!("A{CELL}")));
    server.tmux(&["send-keys", "-t", "view:0", "q"]);
}
