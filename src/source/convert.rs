//! Converters: a format shown through a program of the reader's, named in the config, that turns
//! it into one a backend shows (`dot -Tsvg`, `typst compile`). This file runs such a program
//! ([`run`]): without a shell and without a terminal, under a time limit and a cap on its output,
//! its whole process group killed past either.
//!
//! The program is started through clv itself, run again as `clv --run-capped <program> <args…>`
//! ([`run_capped`]): that trampoline takes a session of its own (`setsid`), so the program has no
//! controlling terminal and leads a process group, then becomes the program (`exec`). std has no
//! safe `setsid` before `exec`, and this crate has no `unsafe`. Until the trampoline's `setsid` is
//! done, the trampoline leads no group, so a kill goes to its process alone.

#![cfg_attr(not(test), allow(dead_code, reason = "the converters' backend comes in the next commit"))]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The most output a command may write, to its stdout or to `{out}`: past it, its group is killed.
pub(super) const MAX_OUTPUT: u64 = 128 << 20;

/// The most of a command's stderr kept, to say why it failed.
const MAX_STDERR: usize = 1 << 10;

/// The most commands running at once, for all the files and blocks together. The others wait.
const MAX_RUNNING: usize = 4;

/// How often a running command is looked at: whether it has ended, and how large its `{out}` is.
const POLL: Duration = Duration::from_millis(10);

/// How long the rest of a command's stderr is waited for once it has ended: a child it left may
/// still hold the pipe.
const STDERR_GRACE: Duration = Duration::from_millis(100);

/// The trampoline, `clv --run-capped <program> <args…>`: a session of its own, so no controlling
/// terminal, then `program` run in its place with `args`. Returns only when either fails.
pub(crate) fn run_capped(args: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt as _;
    let Some((program, rest)) = args.split_first() else { return Err("--run-capped needs a program to run".into()) };
    rustix::process::setsid().map_err(|e| format!("{program}: no session of its own ({e})"))?;
    let error = Command::new(program).args(rest).exec();
    Err(format!("{program}: {error}"))
}

/// A piece of an argument of a converter's command: text, or a placeholder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Piece {
    Text(String),
    /// `{in}`: the input's absolute path.
    In,
    /// `{dir}`: the directory of `{in}`.
    Dir,
    /// `{out}`: a path in a private temporary directory, read once the command has exited.
    Out,
}

/// `arg` cut into its text and its placeholders, `{{` written as a `{`; or why not: a `{` that
/// starts none of them.
pub(super) fn pieces(arg: &str) -> Result<Vec<Piece>, String> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut rest = arg;
    while let Some(at) = rest.find('{') {
        text.push_str(rest.get(..at).unwrap_or_default());
        let from = rest.get(at..).unwrap_or_default();
        let (piece, len) = match from {
            _ if from.starts_with("{{") => (None, 2),
            _ if from.starts_with("{in}") => (Some(Piece::In), 4),
            _ if from.starts_with("{dir}") => (Some(Piece::Dir), 5),
            _ if from.starts_with("{out}") => (Some(Piece::Out), 5),
            _ => return Err(format!("{arg:?} has a {{ that starts no placeholder: {{in}}, {{dir}}, {{out}}, or {{{{ for a {{")),
        };
        match piece {
            None => text.push('{'),
            Some(piece) => {
                if !text.is_empty() {
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                }
                pieces.push(piece);
            }
        }
        rest = from.get(len..).unwrap_or_default();
    }
    text.push_str(rest);
    if !text.is_empty() || pieces.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

/// The paths a command's placeholders stand for.
pub(super) struct Places<'a> {
    pub(super) input: &'a str,
    pub(super) dir: &'a str,
    pub(super) out: &'a str,
}

/// The argument `pieces` make with `places` put in.
pub(super) fn filled(pieces: &[Piece], places: &Places<'_>) -> String {
    pieces
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.as_str(),
            Piece::In => places.input,
            Piece::Dir => places.dir,
            Piece::Out => places.out,
        })
        .collect()
}

/// What a command reads on its stdin.
pub(super) enum Feed {
    /// Nothing: `/dev/null`.
    Null,
    /// A file of its own, from its start.
    File(std::fs::File),
    /// These bytes, written to it through a pipe.
    Bytes(Arc<Vec<u8>>),
}

/// A command to run, its placeholders filled.
pub(super) struct Job<'a> {
    /// The program, then its arguments.
    pub(super) argv: &'a [String],
    /// Where it runs.
    pub(super) dir: &'a Path,
    pub(super) stdin: Feed,
    /// Where it writes its output, `{out}`: `None` for its stdout.
    pub(super) out: Option<&'a Path>,
    /// How long it may take, wall-clock.
    pub(super) time: Duration,
    /// The most output read: past it, its group is killed.
    pub(super) most: u64,
}

/// Why a command gave no output.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// Its program isn't there: on `PATH`, or at the path given.
    NotFound(String),
    /// It couldn't be started, or read.
    Broken(String),
    /// It ended otherwise than with success: how, and its stderr's first lines.
    Ended(String, String),
    /// It ran past its time: killed. Its stderr's first lines.
    Time(Duration, String),
    /// It wrote more than it may: killed. Its stderr's first lines.
    TooMuch(u64, String),
}

impl Failure {
    /// What the reader is told, for the command whose program is `program`.
    pub(super) fn said(&self, program: &str) -> String {
        let with = |why: String, stderr: &str| match stderr.is_empty() {
            true => why,
            false => format!("{why}: {stderr}"),
        };
        match self {
            Self::NotFound(program) => format!("its program, {program}, isn't found"),
            Self::Broken(why) => format!("{program} couldn't be run ({why})"),
            Self::Ended(how, stderr) => with(format!("{program} failed ({how})"), stderr),
            Self::Time(time, stderr) => with(format!("{program} took more than {}, and was stopped", seconds(*time)), stderr),
            Self::TooMuch(most, stderr) => with(format!("{program} wrote more than {} MiB, and was stopped", most >> 20), stderr),
        }
    }
}

/// `time` in seconds, as the reader set it.
fn seconds(time: Duration) -> String {
    match time.subsec_millis() {
        0 => format!("{} s", time.as_secs()),
        _ => format!("{:.1} s", time.as_secs_f32()),
    }
}

/// The places taken among the commands running ([`MAX_RUNNING`]).
struct Slots {
    taken: Mutex<usize>,
    freed: Condvar,
}

static SLOTS: Slots = Slots { taken: Mutex::new(0), freed: Condvar::new() };

/// A place among the commands running, given up when dropped.
struct Slot(&'static Slots);

impl Slots {
    /// A place, once one of `most` is free: waited for.
    fn take(&'static self, most: usize) -> Slot {
        let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        while *taken >= most {
            taken = self.freed.wait(taken).unwrap_or_else(PoisonError::into_inner);
        }
        *taken = taken.saturating_add(1);
        Slot(self)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut taken = self.0.taken.lock().unwrap_or_else(PoisonError::into_inner);
        *taken = taken.saturating_sub(1);
        self.0.freed.notify_one();
    }
}

/// `job` run, once a place among the commands running is free: what it wrote, or why nothing.
pub(super) fn run(job: Job<'_>) -> Result<Vec<u8>, Failure> {
    let _slot = SLOTS.take(MAX_RUNNING);
    run_now(job)
}

/// `job` run now.
fn run_now(job: Job<'_>) -> Result<Vec<u8>, Failure> {
    let Some((program, args)) = job.argv.split_first() else { return Err(Failure::Broken("no program".into())) };
    if !found(program, job.dir) {
        return Err(Failure::NotFound(program.clone()));
    }
    let mut command = started(program, args);
    let feed = match job.stdin {
        Feed::Null => {
            command.stdin(Stdio::null());
            None
        }
        Feed::File(file) => {
            command.stdin(Stdio::from(file));
            None
        }
        Feed::Bytes(bytes) => {
            command.stdin(Stdio::piped());
            Some(bytes)
        }
    };
    let stdout = match job.out {
        Some(_) => Stdio::null(),
        None => Stdio::piped(),
    };
    command.current_dir(job.dir).stdout(stdout).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| Failure::Broken(e.to_string()))?;
    let group = Group(rustix::process::Pid::from_child(&child));
    if let (Some(bytes), Some(mut stdin)) = (feed, child.stdin.take()) {
        // A program that doesn't read it all ends the write: its pipe closes.
        let _ = std::thread::Builder::new().name("to converter".into()).spawn(move || {
            use std::io::Write as _;
            let _ = stdin.write_all(&bytes);
        });
    }
    let stderr = child.stderr.take().map(read_stderr);
    let stdout = child.stdout.take().map(|stdout| read_stdout(stdout, job.most));
    let deadline = Instant::now().checked_add(job.time);
    let (ended, read) = waited(&mut child, &group, stdout, job.out, job.most, deadline);
    let said =
        |stderr: Option<Receiver<Vec<u8>>>| stderr.and_then(|r| r.recv_timeout(STDERR_GRACE).ok()).map_or_else(String::new, |s| first_lines(&s));
    match ended {
        Ended::Status(status) if status.success() => {}
        Ended::Status(status) => return Err(Failure::Ended(how(status), said(stderr))),
        Ended::Time => return Err(Failure::Time(job.time, said(stderr))),
        Ended::TooMuch => return Err(Failure::TooMuch(job.most, said(stderr))),
        Ended::Broken(why) => return Err(Failure::Broken(why)),
    }
    match (read, job.out) {
        (Some(Output::All(bytes)), _) => Ok(bytes),
        (Some(Output::TooMuch), _) => Err(Failure::TooMuch(job.most, said(stderr))),
        (Some(Output::Failed(why)), _) => Err(Failure::Broken(why)),
        (None, Some(out)) => read_out(out, job.most).map_err(|failure| match failure {
            Failure::TooMuch(most, _) => Failure::TooMuch(most, said(stderr)),
            failure => failure,
        }),
        (None, None) => Err(Failure::Broken("its output was lost".into())),
    }
}

/// The command that starts `program` with `args`: through the trampoline ([`run_capped`]), this
/// clv run again, so that it has a session of its own.
#[cfg(not(test))]
fn started(program: &str, args: &[String]) -> Command {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(crate::NAME));
    let mut command = Command::new(exe);
    command.arg("--run-capped").arg(program).args(args);
    command
}

/// The command that starts `program` with `args`, for the tests, whose binary can't be run again as
/// `clv --run-capped`: in a process group of its own at once, as the trampoline's `setsid` makes one
/// (its session, which the integration tests see, apart).
#[cfg(test)]
fn started(program: &str, args: &[String]) -> Command {
    use std::os::unix::process::CommandExt as _;
    let mut command = Command::new(program);
    command.args(args).process_group(0);
    command
}

/// A command's process group: its process's id, which the trampoline's `setsid` makes the group's.
struct Group(rustix::process::Pid);

impl Group {
    /// Every process in the group killed, and the command's own if it leads none yet (the
    /// trampoline before its `setsid`). Asked before the command is reaped, so that its id can't be
    /// another process's meanwhile.
    fn kill(&self) {
        use rustix::process::{Signal, kill_process, kill_process_group};
        let _ = kill_process_group(self.0, Signal::KILL);
        let _ = kill_process(self.0, Signal::KILL);
    }
}

/// How a command's run ended.
enum Ended {
    Status(ExitStatus),
    Time,
    TooMuch,
    Broken(String),
}

/// What a command's stdout came to.
enum Output {
    All(Vec<u8>),
    TooMuch,
    Failed(String),
}

/// `child` waited for: until it ends and its `stdout` is read, if it is read; or until `deadline`,
/// its stdout or its `{out}` past `most`, where its group is killed. It is reaped either way. How it
/// ended, and what its stdout came to, if it came to anything.
fn waited(
    child: &mut Child,
    group: &Group,
    stdout: Option<Receiver<Output>>,
    out: Option<&Path>,
    most: u64,
    deadline: Option<Instant>,
) -> (Ended, Option<Output>) {
    let mut status = None;
    let mut read: Option<Output> = None;
    let stop = |child: &mut Child, ended: Ended| {
        group.kill();
        let _ = child.wait();
        ended
    };
    loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(ended) => status = ended,
                Err(e) => return (stop(child, Ended::Broken(e.to_string())), read),
            }
        }
        let past = matches!(read, Some(Output::TooMuch)) || out.is_some_and(|out| std::fs::metadata(out).is_ok_and(|m| m.len() > most));
        if past {
            return (stop(child, Ended::TooMuch), read);
        }
        if let Some(status) = status
            && (stdout.is_none() || read.is_some())
        {
            return (Ended::Status(status), read);
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return (stop(child, Ended::Time), read);
        }
        let wait = deadline.map_or(POLL, |deadline| POLL.min(deadline.saturating_duration_since(Instant::now())));
        match (&stdout, &read) {
            (Some(stdout), None) => match stdout.recv_timeout(wait) {
                Ok(got) => read = Some(got),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => read = Some(Output::Failed("its output was lost".into())),
            },
            _ => std::thread::sleep(wait),
        }
    }
}

/// `stdout` read on a thread of its own, at most `most` bytes: past them, [`Output::TooMuch`] at
/// once, and the pipe closed.
fn read_stdout(stdout: std::process::ChildStdout, most: u64) -> Receiver<Output> {
    let (give, take) = channel();
    let read = move || {
        let mut bytes = Vec::new();
        let read = stdout.take(most.saturating_add(1)).read_to_end(&mut bytes);
        let output = match read {
            Ok(_) if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > most => Output::TooMuch,
            Ok(_) => Output::All(bytes),
            Err(e) => Output::Failed(e.to_string()),
        };
        let _ = give.send(output);
    };
    if let Err(e) = std::thread::Builder::new().name("converter's output".into()).spawn(read) {
        let (give, take) = channel();
        let _ = give.send(Output::Failed(e.to_string()));
        return take;
    }
    take
}

/// `stderr` read on a thread of its own: its first [`MAX_STDERR`] bytes kept, the rest read and
/// let go of, so the command never waits on a full pipe; given once it ends.
fn read_stderr(mut stderr: std::process::ChildStderr) -> Receiver<Vec<u8>> {
    let (give, take) = channel();
    let read = move || {
        let mut kept = Vec::new();
        let _ = Read::by_ref(&mut stderr).take(MAX_STDERR as u64).read_to_end(&mut kept);
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        let _ = give.send(kept);
    };
    let _ = std::thread::Builder::new().name("converter's stderr".into()).spawn(read);
    take
}

/// The file `out`, which a command wrote, if it is no more than `most` bytes.
fn read_out(out: &Path, most: u64) -> Result<Vec<u8>, Failure> {
    let file = std::fs::File::open(out).map_err(|_| Failure::Broken("it wrote nothing to {out}".into()))?;
    let mut bytes = Vec::new();
    file.take(most.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| Failure::Broken(e.to_string()))?;
    match u64::try_from(bytes.len()).unwrap_or(u64::MAX) > most {
        true => Err(Failure::TooMuch(most, String::new())),
        false => Ok(bytes),
    }
}

/// How a command ended, that ended otherwise than with success.
fn how(status: ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt as _;
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit status {code}"),
        (None, Some(signal)) => format!("killed by signal {signal}"),
        (None, None) => "no exit status".into(),
    }
}

/// The first lines of what a command wrote to its stderr, `stderr`, at most [`MAX_STDERR`] bytes of
/// it: as text, each line trimmed and the empty ones left out, joined by `; `, every control
/// character made U+FFFD, so that nothing raw reaches the terminal; at most [`MAX_STDERR`] bytes.
pub(super) fn first_lines(stderr: &[u8]) -> String {
    let kept = stderr.get(..MAX_STDERR).unwrap_or(stderr);
    let text = String::from_utf8_lossy(kept);
    let lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| line.chars().map(|c| if c.is_control() { '\u{FFFD}' } else { c }).collect())
        .collect();
    let mut said = lines.join("; ");
    let mut end = said.len().min(MAX_STDERR);
    while !said.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    said.truncate(end);
    said
}

/// Whether `program` is there to run from `dir`: a name without a `/` in one of `PATH`'s absolute
/// directories, as the trampoline's `exec` finds it; a path with one, from `dir`, an executable file.
pub(super) fn found(program: &str, dir: &Path) -> bool {
    match program.contains('/') {
        true => executable(&dir.join(program)),
        false => on_path(program).is_some(),
    }
}

/// The program called `name`, in the first of `PATH`'s absolute directories that has it as an
/// executable file.
pub(super) fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).find(|program| executable(program))
}

/// Whether `path` is an executable file.
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// A private temporary directory, its own and no one else's (mode 0700), removed with what is in it
/// when dropped: where a command's `{out}` is, and where a file with no path of its own is written
/// for `{in}`.
pub(super) struct Private(PathBuf);

impl Private {
    pub(super) fn new() -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt as _;
        static MADE: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        let mut tries = 0u32;
        loop {
            let n = MADE.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("clv-convert-{}-{n}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 100 => tries = tries.saturating_add(1),
                Err(e) => return Err(e),
            }
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_owned()).collect()
    }

    /// `args` run from the temporary directory, fed `stdin`, for at most `time`, reading at most
    /// `most` bytes of stdout.
    fn ran(args: &[&str], stdin: Feed, time: Duration, most: u64) -> Result<Vec<u8>, Failure> {
        let argv = argv(args);
        run(Job { argv: &argv, dir: &std::env::temp_dir(), stdin, out: None, time, most })
    }

    /// The processes whose command line holds `marker`, as `ps` lists them.
    fn running(marker: &str) -> Vec<String> {
        let ps = Command::new("ps").args(["-axo", "pid=,command="]).output().unwrap();
        String::from_utf8_lossy(&ps.stdout).lines().filter(|line| line.contains(marker)).map(str::to_owned).collect()
    }

    #[test]
    fn a_placeholder_stands_anywhere_in_an_argument_and_two_braces_are_one() {
        let places = Places { input: "/a/b.dot", dir: "/a", out: "/t/out" };
        let made = |arg: &str| pieces(arg).map(|pieces| filled(&pieces, &places));
        assert_eq!(made("-Tsvg").as_deref(), Ok("-Tsvg"));
        assert_eq!(made("{in}").as_deref(), Ok("/a/b.dot"));
        assert_eq!(made("-Dplantuml.include.path={dir}").as_deref(), Ok("-Dplantuml.include.path=/a"));
        assert_eq!(made("{in}:{out}").as_deref(), Ok("/a/b.dot:/t/out"));
        assert_eq!(made("{{in}").as_deref(), Ok("{in}"), "two braces write one");
        assert_eq!(made("a}b{{").as_deref(), Ok("a}b{"));
        assert_eq!(made("").as_deref(), Ok(""));
        assert_eq!(pieces("{out}"), Ok(vec![Piece::Out]));
        for wrong in ["{", "{input}", "a{b", "{In}", "{in"] {
            assert!(pieces(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_command_writes_what_it_is_fed_and_its_output_is_read() {
        let fed = Arc::new(b"<svg/>".to_vec());
        assert_eq!(ran(&["cat"], Feed::Bytes(fed), Duration::from_secs(10), MAX_OUTPUT), Ok(b"<svg/>".to_vec()));
        assert_eq!(ran(&["cat"], Feed::Null, Duration::from_secs(10), MAX_OUTPUT), Ok(Vec::new()), "stdin is null");
        // Fed a file of its own, from its start; and run from its directory.
        let dir = Private::new().unwrap();
        std::fs::write(dir.path().join("in"), b"from a file").unwrap();
        let file = std::fs::File::open(dir.path().join("in")).unwrap();
        let argv = argv(&["sh", "-c", "cat; ls"]);
        let job = Job { argv: &argv, dir: dir.path(), stdin: Feed::File(file), out: None, time: Duration::from_secs(10), most: MAX_OUTPUT };
        assert_eq!(run(job), Ok(b"from a filein\n".to_vec()));
        // Fed more than it reads: it ends all the same.
        let big = Arc::new(vec![b'x'; 4 << 20]);
        assert_eq!(ran(&["true"], Feed::Bytes(big), Duration::from_secs(10), MAX_OUTPUT), Ok(Vec::new()));
    }

    #[test]
    fn a_commands_out_is_read_once_it_has_exited() {
        let dir = Private::new().unwrap();
        let out = dir.path().join("out");
        let printed = argv(&["sh", "-c", "printf drawn > \"$0\"", out.to_str().unwrap()]);
        let job = Job { argv: &printed, dir: dir.path(), stdin: Feed::Null, out: Some(&out), time: Duration::from_secs(10), most: MAX_OUTPUT };
        assert_eq!(run(job), Ok(b"drawn".to_vec()));
        let truth = argv(&["true"]);
        let none = dir.path().join("none");
        let job = Job { argv: &truth, dir: dir.path(), stdin: Feed::Null, out: Some(&none), time: Duration::from_secs(10), most: 10 };
        assert_eq!(run(job), Err(Failure::Broken("it wrote nothing to {out}".into())));
    }

    /// A command that runs past its time is killed with every process of its group, none left in
    /// `ps`, and said with its time and its stderr's first lines.
    #[test]
    fn a_command_past_its_time_is_killed_with_its_group() {
        let started = Instant::now();
        let time = Duration::from_millis(500);
        let failed = ran(&["sleep", "4711"], Feed::Null, time, MAX_OUTPUT);
        assert_eq!(failed, Err(Failure::Time(time, String::new())));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(running("sleep 4711").is_empty(), "{:?}", running("sleep 4711"));
        // Its children too, and what it wrote to stderr before.
        let failed = ran(&["sh", "-c", "echo waiting >&2; sleep 4712 & sleep 4713 & wait"], Feed::Null, time, MAX_OUTPUT);
        assert_eq!(failed, Err(Failure::Time(time, "waiting".into())));
        assert!(running("sleep 4712").is_empty() && running("sleep 4713").is_empty(), "{:?}", running("sleep 471"));
        assert_eq!(Failure::Time(time, "waiting".into()).said("sh"), "sh took more than 0.5 s, and was stopped: waiting");
        // A child that holds its stdout after it has exited holds the run until its time.
        let failed = ran(&["sh", "-c", "sleep 4714 & echo early"], Feed::Null, time, MAX_OUTPUT);
        assert_eq!(failed, Err(Failure::Time(time, String::new())));
        assert!(running("sleep 4714").is_empty(), "{:?}", running("sleep 4714"));
    }

    /// A command that writes more than it may is killed past it, on its stdout and in its `{out}`.
    #[test]
    fn a_command_past_its_output_is_killed() {
        let started = Instant::now();
        let failed = ran(&["yes", "convert-past-its-output"], Feed::Null, Duration::from_secs(20), 1 << 20);
        assert_eq!(failed, Err(Failure::TooMuch(1 << 20, String::new())));
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
        assert!(running("yes convert-past-its-output").is_empty());
        assert_eq!(Failure::TooMuch(128 << 20, String::new()).said("yes"), "yes wrote more than 128 MiB, and was stopped");
        let dir = Private::new().unwrap();
        let out = dir.path().join("out");
        let argv = argv(&["sh", "-c", "yes convert-past-its-out > \"$0\"", out.to_str().unwrap()]);
        let job = Job { argv: &argv, dir: dir.path(), stdin: Feed::Null, out: Some(&out), time: Duration::from_secs(20), most: 1 << 20 };
        assert_eq!(run(job), Err(Failure::TooMuch(1 << 20, String::new())));
        assert!(running("yes convert-past-its-out").is_empty());
    }

    /// A command that fails is said with how it ended and the first lines of its stderr, at most
    /// 1 KiB of them, made printable; a program that isn't there, by its name.
    #[test]
    fn a_failure_is_said_with_its_stderr_made_printable() {
        let script = "printf 'bad\\n\\n  \\033]52;c;eA==\\007 input \\nmore' >&2; exit 3";
        let failed = ran(&["sh", "-c", script], Feed::Null, Duration::from_secs(10), 99);
        let Err(failure) = failed else { panic!("it succeeded") };
        assert_eq!(failure, Failure::Ended("exit status 3".into(), "bad; \u{FFFD}]52;c;eA==\u{FFFD} input; more".into()));
        assert_eq!(failure.said("sh"), "sh failed (exit status 3): bad; \u{FFFD}]52;c;eA==\u{FFFD} input; more");
        let long = ran(&["sh", "-c", "yes 0123456789 | head -c 100000 >&2; exit 1"], Feed::Null, Duration::from_secs(10), 99);
        let Err(Failure::Ended(_, stderr)) = long else { panic!("{long:?}") };
        assert!(stderr.len() <= MAX_STDERR && stderr.len() > 900, "{}", stderr.len());
        let killed = ran(&["sh", "-c", "kill -9 $$"], Feed::Null, Duration::from_secs(10), 99);
        assert_eq!(killed, Err(Failure::Ended("killed by signal 9".into(), String::new())));
        let missing = ran(&["clv-no-such-converter"], Feed::Null, Duration::from_secs(10), 99);
        assert_eq!(missing, Err(Failure::NotFound("clv-no-such-converter".into())));
        assert_eq!(Failure::NotFound("dot".into()).said("dot"), "its program, dot, isn't found");
        let here = ran(&["./clv-no-such-converter"], Feed::Null, Duration::from_secs(10), 99);
        assert_eq!(here, Err(Failure::NotFound("./clv-no-such-converter".into())));
    }

    /// No more than four commands run at once: the fifth waits for one to end.
    #[test]
    fn at_most_four_commands_run_at_once() {
        static TEST: Slots = Slots { taken: Mutex::new(0), freed: Condvar::new() };
        let held: Vec<Slot> = (0..4).map(|_| TEST.take(4)).collect();
        let (give, take) = channel();
        let waiting = std::thread::spawn(move || {
            let _slot = TEST.take(4);
            give.send(()).unwrap();
        });
        assert!(take.recv_timeout(Duration::from_millis(200)).is_err(), "a fifth ran");
        drop(held);
        take.recv_timeout(Duration::from_secs(5)).unwrap();
        waiting.join().unwrap();
        assert_eq!(*TEST.taken.lock().unwrap(), 0);
    }

    #[test]
    fn a_private_directory_is_its_own_and_goes_with_what_is_in_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = Private::new().unwrap();
        let path = dir.path().to_owned();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::write(path.join("in.dot"), b"digraph {}").unwrap();
        assert_ne!(Private::new().unwrap().path(), path);
        drop(dir);
        assert!(!path.exists());
    }
}
