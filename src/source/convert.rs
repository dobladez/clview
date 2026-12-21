//! Converters: a format shown through a program of the reader's, named in the config, that turns
//! it into one a backend shows (`dot -Tsvg`, `typst compile`). This file runs such a program
//! ([`run`]): without a shell and without a terminal, under a time limit and a cap on its output,
//! its whole process group killed past either.
//!
//! The program is started through clv itself, run again as a supervisor, `clv --run-capped <dir>
//! <stdin> <program> <args…>` ([`run_capped`]). The supervisor takes a session of its own
//! (`setsid`), so the program has no controlling terminal, and starts the program in a process group
//! of its own. std has no safe `setsid` before `exec`, and this crate has no `unsafe`. The
//! supervisor's stdin is a lifeline, a pipe whose one writer is clv: at its end, however clv ended,
//! the supervisor kills the program's group and removes clv's private directory for it. clv stops a
//! command the same way, by closing its lifeline.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

mod card;

use card::{Run, code, words};

use super::later::Reopen;
use super::{
    Again, BACKENDS, Backend, Basis, Beside, Claim, Consent, Data, Deferred, Format, HEAD, Input, Item, Opened, Pool, Render, Reopener, Room, Source,
    Stamp, Table, Tabled, Unopened, Values, opener,
};
use crate::args::{OptionSpec, OwnedOptions, Parsed, Settable, Shape};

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

/// The supervisor, `clv --run-capped <dir> <stdin> <program> <args…>`: a session of its own, so no
/// controlling terminal, and `program` started with `args` in a process group of its own, its stdin
/// the file `stdin` (`/dev/null` where it is empty), its stdout and stderr the supervisor's. The
/// supervisor's own stdin is the lifeline ([`Lifeline`]), which the program never gets. When the
/// program ends, its group is killed, so that nothing it left goes on, and then it is reaped. The
/// supervisor then exits as the program did: with its status, or by its signal. Before that, where
/// clv still holds the lifeline, it hands `dir` to a cleaner ([`cleaned`]), so that clv can read
/// the program's output there and still leave nothing behind if it is killed. Returns only when
/// the program can't be started.
///
/// `clv --run-capped <dir>`, with no program, is that cleaner.
pub(crate) fn run_capped(args: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt as _;
    if let [dir] = args {
        return cleaned(Path::new(dir));
    }
    let [dir, stdin, program, rest @ ..] = args else { return Err("--run-capped needs a directory, a file for stdin and a program".into()) };
    rustix::process::setsid().map_err(|e| format!("{program}: no session of its own ({e})"))?;
    capped_files().map_err(|e| format!("{program}: its files can't be capped ({e})"))?;
    let lifeline: &'static Lifeline = Box::leak(Box::new(Lifeline { watched: Mutex::new(Watched::default()), dir: PathBuf::from(dir) }));
    std::thread::Builder::new().name("lifeline".into()).spawn(move || lifeline.watch()).map_err(|e| format!("{program}: no lifeline ({e})"))?;
    let stdin = match stdin.is_empty() {
        true => Stdio::null(),
        false => Stdio::from(regular(Path::new(stdin)).map_err(|e| format!("{stdin}: {e}"))?),
    };
    let mut child = {
        let mut watched = lifeline.lock();
        if watched.gone {
            lifeline.clean();
            std::process::exit(1);
        }
        let child = Command::new(program).args(rest).stdin(stdin).process_group(0).spawn().map_err(|e| format!("{program}: {e}"))?;
        watched.child = Some(rustix::process::Pid::from_child(&child));
        child
    };
    let pid = rustix::process::Pid::from_child(&child);
    // Waited for without being reaped, so that its id, which its group's is, stays its own until the
    // group is killed.
    while let Err(rustix::io::Errno::INTR) = waited_for(pid) {}
    let (status, gone) = {
        let mut watched = lifeline.lock();
        kill(pid);
        let status = child.wait();
        watched.reaped = true;
        (status, watched.gone)
    };
    if gone {
        lifeline.clean();
    } else if !dir.is_empty() {
        // The cleaner gets the lifeline, the supervisor's stdin, and nothing else. Where it can't
        // start, clv removes the directory itself, unless it is killed first.
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(crate::NAME));
        let _ = Command::new(exe).arg("--run-capped").arg(dir).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
    match status {
        Ok(status) => exit_as(status),
        Err(e) => Err(format!("{program}: {e}")),
    }
}

/// The regular file at `path`, opened for reading: never through a link, and never a FIFO, whose
/// open would wait for a writer, or a device. Checked once it is open, so that it can't be swapped.
fn regular(path: &Path) -> Result<std::fs::File, String> {
    use rustix::fs::{Mode, OFlags};
    let how = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = std::fs::File::from(rustix::fs::open(path, how, Mode::empty()).map_err(|e| format!("no regular file to read ({e})"))?);
    match file.metadata().is_ok_and(|m| m.is_file()) {
        true => Ok(file),
        false => Err("no regular file to read".into()),
    }
}

/// The cleaner: its stdin, the lifeline, read to its end, which comes once clv has let go of `dir`
/// or is gone; then `dir` removed, if it is still there.
fn cleaned(dir: &Path) -> Result<(), String> {
    let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Until the process `pid` has exited, left unreaped.
fn waited_for(pid: rustix::process::Pid) -> rustix::io::Result<()> {
    use rustix::process::{WaitId, WaitIdOptions, waitid};
    waitid(WaitId::Pid(pid), WaitIdOptions::EXITED | WaitIdOptions::NOWAIT).map(|_| ())
}

/// The supervisor exited as `status` says its program did: by the same signal, raised on itself, or
/// with the same code. A signal that doesn't end it (one that Rust's runtime handles, as `SIGPIPE`)
/// gives the shell's code, 128 and the signal.
fn exit_as(status: ExitStatus) -> ! {
    use std::os::unix::process::ExitStatusExt as _;
    if let Some(signal) = status.signal().and_then(rustix::process::Signal::from_named_raw) {
        let _ = rustix::process::kill_process(rustix::process::getpid(), signal);
    }
    std::process::exit(status.code().unwrap_or_else(|| status.signal().map_or(1, |signal| signal.saturating_add(128))))
}

/// What the supervisor's lifeline watches over: the program's process, once it is started, and
/// clv's private directory for it, removed if clv is gone.
struct Lifeline {
    watched: Mutex<Watched>,
    dir: PathBuf,
}

#[derive(Default)]
struct Watched {
    child: Option<rustix::process::Pid>,
    /// Whether the program has been reaped: its id is no longer its own.
    reaped: bool,
    /// Whether the lifeline has ended: clv is gone, or has stopped the command.
    gone: bool,
}

impl Lifeline {
    fn lock(&self) -> std::sync::MutexGuard<'_, Watched> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The supervisor's stdin read to its end, which clv never writes to: its end, or a failure,
    /// means that clv is gone, or has stopped the command. Then the program's group is killed, if it
    /// is running; the supervisor reaps it and exits.
    fn watch(&self) {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let mut watched = self.lock();
        watched.gone = true;
        if let (Some(pid), false) = (watched.child, watched.reaped) {
            kill(pid);
        }
    }

    /// clv's private directory for the command removed, if it named one.
    fn clean(&self) {
        if !self.dir.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// The most a file the program writes may hold ([`MAX_OUTPUT`] and a byte, so that `{out}` past it
/// is told), set as its `RLIMIT_FSIZE`: the system stops a write past it, where a poll of `{out}`
/// would come too late for a fast writer. A lower limit already set stays.
fn capped_files() -> std::io::Result<()> {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let cap = MAX_OUTPUT.saturating_add(1);
    let now = getrlimit(Resource::Fsize);
    let lower = |limit: Option<u64>| Some(limit.map_or(cap, |limit| limit.min(cap)));
    setrlimit(Resource::Fsize, Rlimit { current: lower(now.current), maximum: lower(now.maximum) }).map_err(std::io::Error::from)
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
    /// `{outdir}`: that private directory.
    OutDir,
    /// `{stem}`: the name of `{in}`'s file without its last extension, in `output` alone.
    Stem,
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
            _ if from.starts_with("{outdir}") => (Some(Piece::OutDir), 8),
            _ if from.starts_with("{out}") => (Some(Piece::Out), 5),
            _ if from.starts_with("{stem}") => (Some(Piece::Stem), 6),
            _ => {
                return Err(format!("{arg:?} has a {{ that starts no placeholder: {{in}}, {{dir}}, {{out}}, {{outdir}}, {{stem}}, or {{{{ for a {{"));
            }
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

/// The paths a command's placeholders stand for, and the name `{stem}` does.
pub(super) struct Places<'a> {
    pub(super) input: &'a str,
    pub(super) dir: &'a str,
    pub(super) out: &'a str,
    pub(super) outdir: &'a str,
    pub(super) stem: &'a str,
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
            Piece::OutDir => places.outdir,
            Piece::Stem => places.stem,
        })
        .collect()
}

/// What a command reads on its stdin.
pub(super) enum Feed {
    /// Nothing: `/dev/null`.
    Null,
    /// The file at this path, from its start, which the supervisor opens.
    File(PathBuf),
}

/// A command to run, its placeholders filled.
pub(super) struct Job<'a> {
    /// The program, then its arguments.
    pub(super) argv: &'a [String],
    /// Where it runs.
    pub(super) dir: &'a Path,
    /// clv's private directory for it, which its supervisor removes if clv is gone.
    pub(super) private: Option<&'a Path>,
    /// The environment it gets beside clv's.
    pub(super) env: &'a [(String, String)],
    pub(super) stdin: Feed,
    /// Where it writes its output, `{out}` or the table's `output`: `None` for its stdout.
    pub(super) out: Option<Out<'a>>,
    /// How long it may take, wall-clock.
    pub(super) time: Duration,
    /// The most output read: past it, its group is killed.
    pub(super) most: u64,
}

/// The file a command writes its output to, and how messages name it.
#[derive(Clone, Copy)]
pub(super) struct Out<'a> {
    pub(super) path: &'a Path,
    /// As the reader wrote it: `{out}`, or the table's `output`, `{out}.pdf`.
    pub(super) named: &'a str,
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
    // Run by the path found here, never looked up again by `exec`: a `PATH` with `.` or an empty
    // entry in it would find a program beside the input, in `{dir}`, where the command runs.
    let Some(resolved) = resolved(program, job.dir) else { return Err(Failure::NotFound(program.clone())) };
    let (lifeline, line) = std::io::pipe().map_err(|e| Failure::Broken(format!("no lifeline ({e})")))?;
    let mut command = started(&resolved, args, job.private, &job.stdin, lifeline)?;
    let stdout = match job.out {
        Some(_) => Stdio::null(),
        None => Stdio::piped(),
    };
    command.current_dir(job.dir).envs(job.env.iter().map(|(key, value)| (key, value))).stdout(stdout).stderr(Stdio::piped());
    let (mut child, group) = Group::spawned(&mut command, line, job.private, &ACTIVE)?;
    let stderr = child.stderr.take().map(read_stderr);
    let stdout = child.stdout.take().map(|stdout| read_stdout(stdout, job.most));
    let deadline = Instant::now().checked_add(job.time);
    let (ended, read) = waited(&mut child, &group, stdout, job.out.map(|out| out.path), job.most, deadline);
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
        (None, Some(out)) => read_out(out.path, out.named, job.most).map_err(|failure| match failure {
            Failure::TooMuch(most, _) => Failure::TooMuch(most, said(stderr)),
            failure => failure,
        }),
        (None, None) => Err(Failure::Broken("its output was lost".into())),
    }
}

/// The command that starts `program` with `args`: through the supervisor ([`run_capped`]), this
/// clv run again, so that it has a session of its own, with `lifeline` for its stdin.
#[cfg(not(test))]
fn started(program: &Path, args: &[String], private: Option<&Path>, stdin: &Feed, lifeline: std::io::PipeReader) -> Result<Command, Failure> {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(crate::NAME));
    let mut command = Command::new(exe);
    let stdin = match stdin {
        Feed::Null => Path::new(""),
        Feed::File(path) => path.as_path(),
    };
    command.arg("--run-capped").arg(private.unwrap_or(Path::new(""))).arg(stdin).arg(program).args(args).stdin(Stdio::from(lifeline));
    Ok(command)
}

/// The command that starts `program` with `args`, for the tests, whose binary can't be run again as
/// `clv --run-capped`: in a process group of its own at once, as the supervisor starts it (its
/// session, which the integration tests see, apart), with no lifeline.
#[cfg(test)]
fn started(program: &Path, args: &[String], _private: Option<&Path>, stdin: &Feed, _lifeline: std::io::PipeReader) -> Result<Command, Failure> {
    use std::os::unix::process::CommandExt as _;
    let mut command = Command::new(program);
    let stdin = match stdin {
        Feed::Null => Stdio::null(),
        Feed::File(path) => Stdio::from(std::fs::File::open(path).map_err(|e| Failure::Broken(e.to_string()))?),
    };
    command.args(args).process_group(0).stdin(stdin);
    Ok(command)
}

/// Whether a command runs under a supervisor, which kills its group when it ends or when its lifeline
/// does: not in the unit tests, where clv kills the group itself.
const SUPERVISED: bool = !cfg!(test);

/// How long a supervisor has to end once its lifeline is closed, before clv kills it.
const GRACE: Duration = Duration::from_secs(1);

/// What runs for the converters now, for [`Backend::stop`] to stop as clv exits: the commands not
/// yet reaped, by their supervisors' ids, each with the writer of its lifeline, and the private
/// directories not yet removed. A command is started and a directory made under this lock, and
/// listed before it is let go of, so that clv can't exit between the two with one unlisted. A
/// command is let go of here before it is reaped, under the lock too, so that its id is never
/// another process's when it is signalled from here.
struct Active {
    groups: Vec<(rustix::process::Pid, std::io::PipeWriter)>,
    /// Each private directory, with the lifelines of the commands that ran for it and ended: held
    /// until the directory is removed, so that their cleaners wait for it.
    dirs: Vec<(PathBuf, Vec<std::io::PipeWriter>)>,
    /// Whether clv is exiting: no command is started from now on, and no directory made.
    stopped: bool,
}

static ACTIVE: Mutex<Active> = Mutex::new(Active { groups: Vec::new(), dirs: Vec::new(), stopped: false });

/// The list `active`, locked.
fn locked(active: &Mutex<Active>) -> std::sync::MutexGuard<'_, Active> {
    active.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What clv says of a command or a directory refused as it exits.
const STOPPED: &str = "clv is exiting";

/// Every command still running in `active` stopped ([`stopped`]), all at once, and every private
/// directory removed; and none started or made from now on. The lock is held throughout, so that no
/// command is reaped while it is signalled.
fn stop_all(active: &Mutex<Active>) {
    let mut active = locked(active);
    active.stopped = true;
    let pids: Vec<rustix::process::Pid> = std::mem::take(&mut active.groups).into_iter().map(|(pid, _lifeline)| pid).collect();
    let deadline = Instant::now().checked_add(GRACE);
    for pid in pids {
        stopped(pid, deadline);
    }
    for (dir, _lifelines) in std::mem::take(&mut active.dirs) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A command: its supervisor's id, the list it is in with its lifeline, and its private directory,
/// which holds the lifeline once the command has ended.
struct Group(rustix::process::Pid, &'static Mutex<Active>, Option<PathBuf>);

impl Group {
    /// `command` started, and listed in `active` with `lifeline`, the writer of its lifeline, under
    /// the same lock; or refused, once clv is exiting.
    fn spawned(
        command: &mut Command,
        lifeline: std::io::PipeWriter,
        private: Option<&Path>,
        active: &'static Mutex<Active>,
    ) -> Result<(Child, Self), Failure> {
        let mut list = locked(active);
        if list.stopped {
            return Err(Failure::Broken(STOPPED.into()));
        }
        let child = command.spawn().map_err(|e| Failure::Broken(e.to_string()))?;
        let pid = rustix::process::Pid::from_child(&child);
        list.groups.push((pid, lifeline));
        Ok((child, Self(pid, active, private.map(Path::to_path_buf))))
    }

    /// `child`, this command, reaped, once it is let go of as running. Its lifeline, if it is still
    /// open, goes to its private directory, and is closed once the directory is removed: its
    /// supervisor's cleaner waits for that ([`run_capped`]).
    fn reap(&self, child: &mut Child) -> std::io::Result<ExitStatus> {
        let lifeline = {
            let mut list = locked(self.1);
            let at = list.groups.iter().position(|(group, _)| *group == self.0);
            let lifeline = at.map(|at| list.groups.swap_remove(at).1);
            let dir = self.2.as_ref().and_then(|private| list.dirs.iter_mut().find(|(dir, _)| dir == private));
            match (lifeline, dir) {
                (Some(lifeline), Some((_, lifelines))) => {
                    lifelines.push(lifeline);
                    None
                }
                (lifeline, _) => lifeline,
            }
        };
        drop(lifeline);
        child.wait()
    }

    /// The command ended by itself: its supervisor has killed its group. Unsupervised, in the unit
    /// tests, clv kills the group itself, so that nothing the command left goes on.
    fn ended_by_itself(&self) {
        if !SUPERVISED {
            kill(self.0);
        }
    }

    /// The command stopped: its lifeline closed, and its supervisor waited for ([`stopped`]).
    fn kill(&self) {
        let lifeline = {
            let mut list = locked(self.1);
            let at = list.groups.iter().position(|(group, _)| *group == self.0);
            at.map(|at| list.groups.swap_remove(at))
        };
        drop(lifeline);
        stopped(self.0, Instant::now().checked_add(GRACE));
    }

    /// Whether the command has ended ([`ended`]).
    fn ended(&self) -> std::io::Result<bool> {
        ended(self.0)
    }
}

/// Whether the process `pid` has ended, left unreaped (`WNOWAIT`), so that its id stays its own
/// until [`Child::wait`] reaps it. Interrupted, it hasn't yet.
fn ended(pid: rustix::process::Pid) -> std::io::Result<bool> {
    use rustix::process::{WaitId, WaitIdOptions, waitid};
    match waitid(WaitId::Pid(pid), WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT) {
        Ok(status) => Ok(status.is_some()),
        Err(rustix::io::Errno::INTR) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// The command whose supervisor is `pid`, its lifeline closed, stopped: its supervisor kills the
/// program's group and ends, and clv waits for that until `deadline`. Past it, clv kills the
/// supervisor ([`kill`]), and the program, in a group of its own, may outlive it. Unsupervised, in
/// the unit tests, clv kills the program's group itself. Asked before the command is reaped.
fn stopped(pid: rustix::process::Pid, deadline: Option<Instant>) {
    if SUPERVISED {
        while !ended(pid).unwrap_or(true) && deadline.is_some_and(|deadline| Instant::now() < deadline) {
            std::thread::sleep(POLL);
        }
        if ended(pid).unwrap_or(true) {
            return;
        }
    }
    kill(pid);
}

/// The process `pid` killed, then every process in its group. Its own process first: it may lead no
/// group yet, before the supervisor's `setsid`. Asked before the process is reaped, so that its id
/// can't be another process's meanwhile.
fn kill(pid: rustix::process::Pid) {
    use rustix::process::{Signal, kill_process, kill_process_group};
    let _ = kill_process(pid, Signal::KILL);
    let _ = kill_process_group(pid, Signal::KILL);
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
/// its stdout or its `{out}` past `most`, where it is stopped ([`Group::kill`]). When it ends, its
/// supervisor has killed the program's group, so that a process the program left can't go on
/// writing, and its lifeline stays open until its private directory is removed ([`Group::reap`]).
/// It is reaped either way. How it ended, and what its stdout came to, if it came to anything.
fn waited(
    child: &mut Child,
    group: &Group,
    stdout: Option<Receiver<Output>>,
    out: Option<&Path>,
    most: u64,
    deadline: Option<Instant>,
) -> (Ended, Option<Output>) {
    let mut status: Option<ExitStatus> = None;
    let mut read: Option<Output> = None;
    // Once reaped, its group is signalled no more.
    let stop = |child: &mut Child, reaped: bool, ended: Ended| {
        if !reaped {
            group.kill();
            let _ = group.reap(child);
        }
        ended
    };
    loop {
        if status.is_none() {
            match group.ended() {
                Ok(false) => {}
                Ok(true) => {
                    group.ended_by_itself();
                    match group.reap(child) {
                        Ok(ended) => status = Some(ended),
                        Err(e) => return (Ended::Broken(e.to_string()), read),
                    }
                }
                Err(e) => return (stop(child, false, Ended::Broken(e.to_string())), read),
            }
        }
        let reaped = status.is_some();
        let past = matches!(read, Some(Output::TooMuch)) || out.is_some_and(|out| std::fs::metadata(out).is_ok_and(|m| m.len() > most));
        if past {
            return (stop(child, reaped, Ended::TooMuch), read);
        }
        if let Some(status) = status
            && (stdout.is_none() || read.is_some())
        {
            return (Ended::Status(status), read);
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return (stop(child, reaped, Ended::Time), read);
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
    if let Err(e) = std::thread::Builder::new().name("a tool's output".into()).spawn(read) {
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
    let _ = std::thread::Builder::new().name("a tool's stderr".into()).spawn(read);
    take
}

/// The file `out`, which a command wrote, if it is a regular file of no more than `most` bytes; the
/// messages name it as `named`. Opened without following a link and without waiting, then asked
/// what it is: a FIFO left there would never end, and a link may lead anywhere.
fn read_out(out: &Path, named: &str, most: u64) -> Result<Vec<u8>, Failure> {
    use rustix::fs::{Mode, OFlags};
    let how = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let not_a_file = || Failure::Broken(format!("what it left at {named} is no regular file"));
    let file = match rustix::fs::open(out, how, Mode::empty()) {
        Ok(fd) => std::fs::File::from(fd),
        Err(_) if std::fs::symlink_metadata(out).is_ok() => return Err(not_a_file()),
        Err(_) => return Err(Failure::Broken(format!("it wrote nothing to {named}"))),
    };
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(not_a_file());
    }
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

/// Whether `program` is there to run from `dir` ([`resolved`]).
pub(super) fn found(program: &str, dir: &Path) -> bool {
    resolved(program, dir).is_some()
}

/// Where `program` is, to run from `dir`: a name without a `/`, in the first of `PATH`'s absolute
/// directories that has it; a path with one, from `dir`; an executable file either way.
fn resolved(program: &str, dir: &Path) -> Option<PathBuf> {
    match program.contains('/') {
        true => Some(dir.join(program)).filter(|path| executable(path)),
        false => on_path(program),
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
pub(super) struct Private(PathBuf, &'static Mutex<Active>);

impl Private {
    pub(super) fn new() -> std::io::Result<Self> {
        Self::listed_in(&ACTIVE)
    }

    /// A directory made and listed in `active` under the same lock; or refused, once clv is exiting.
    fn listed_in(active: &'static Mutex<Active>) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt as _;
        let mut list = locked(active);
        if list.stopped {
            return Err(std::io::Error::other(STOPPED));
        }
        static MADE: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        let mut tries = 0u32;
        loop {
            let n = MADE.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("clv-convert-{}-{n}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {
                    list.dirs.push((dir.clone(), Vec::new()));
                    return Ok(Self(dir, active));
                }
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
        locked(self.1).dirs.retain(|(dir, _)| *dir != self.0);
    }
}

// The backend.

/// The converters' backend: the reader's converters, and the presets that are active.
pub(super) struct Converters;

/// What `--help` and messages call what it shows: a converter is an external tool to the reader.
const SHOWS: &str = "external tools";

/// The table of the config it reads: `[tool.<Name>]`.
const TABLE: &str = "tool";

/// The keys of a converter's table.
const EXTENSIONS: &str = "extensions";
const STARTS_WITH: &str = "starts-with";
const RUN: &str = "run";
const FENCES: &str = "fences";
const TIME: &str = "time";
const ENV: &str = "env";
const OUTPUT: &str = "output";
const KEYS: &[&str] = &[EXTENSIONS, STARTS_WITH, RUN, FENCES, TIME, ENV, OUTPUT];

/// The option that approves the presets, which lets them run, by their names in lowercase.
const ALLOW: &str = "--approve-tools";

/// The wall-clock seconds a converter's command may take unless its `time` says otherwise.
const TIME_DEFAULT: u64 = 10;
/// The most seconds a `time` may say.
const MAX_TIME: i64 = 3600;
/// The most converters a config may have.
const MAX_CONVERTERS: usize = 64;
/// The most extensions or fences one converter may list, and the longest of each, in bytes.
const MAX_NAMES: usize = 64;
const MAX_NAME: usize = 64;
/// The most arguments a command may have, the program among them, and the longest, in bytes.
const MAX_ARGS: usize = 256;
const MAX_ARG: usize = 4096;
/// The most a file read whole to be converted may be: a file of its own is never read here.
const MAX_INPUT: u64 = 128 << 20;

/// A converter: a format, the program that turns its files into one that a backend shows, and how
/// long that may take.
pub(super) struct Converter {
    /// What `--help`, the table and the reader call it: `Graphviz`.
    name: &'static str,
    /// Its format: its name, its extensions in lowercase, its fences.
    format: Format,
    /// What its files' first bytes may start with, one of them, if that is said too.
    starts_with: Vec<Vec<u8>>,
    /// The program, then its arguments, each cut into its text and its placeholders.
    run: Vec<Vec<Piece>>,
    /// The program, as messages name it.
    program: &'static str,
    time: Duration,
    /// The environment its command gets beside clv's, each value cut into its placeholders.
    env: Vec<(String, Vec<Piece>)>,
    /// The file its command writes its output to, as the table writes it and cut into its
    /// placeholders ([`output`]). Without it, `{out}` where the command names it, else its stdout.
    output: Option<(String, Vec<Piece>)>,
    /// Whether clv ships it, and runs it only once the reader allows it ([`ALLOW`]).
    preset: bool,
    /// The name a preset is allowed by ([`ALLOW`]), in lowercase: its own, or its program's where
    /// presets share a program ([`presets`]). A reader's own table has its own, and never asks.
    approval: String,
    /// What a file can make its program do, for a preset whose files can turn it against the
    /// reader ([`WARNINGS`]): its card says it, and `A` allows it for that file alone.
    warning: Option<&'static str>,
}

impl Converter {
    /// The extension by which it converts the file at `path`, which starts with `head`: the longest
    /// of those the name ends with, if its first bytes start as it says.
    fn converts(&self, path: &str, head: &[u8]) -> Option<&'static str> {
        let starts = self.starts_with.is_empty() || self.starts_with.iter().any(|prefix| head.starts_with(prefix));
        starts.then(|| self.named(path)).flatten()
    }

    /// The longest of its extensions that the file name at the end of `path` ends with, after a dot
    /// and at least a character before it, in any case: `1.gz` in `ls.1.gz`, never in `.1.gz`.
    fn named(&self, path: &str) -> Option<&'static str> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let ends = |extension: &&'static str| {
            let cut = name.len().checked_sub(extension.len())?;
            let before = cut.checked_sub(1).filter(|before| *before > 0)?;
            let dot = name.as_bytes().get(before).is_some_and(|byte| *byte == b'.');
            (dot && name.get(cut..).is_some_and(|end| end.eq_ignore_ascii_case(extension))).then_some(())
        };
        self.format.extensions.iter().filter(|extension| ends(extension).is_some()).max_by_key(|extension| extension.len()).copied()
    }

    /// Whether its command takes `piece` anywhere.
    fn takes(&self, piece: &Piece) -> bool {
        self.run.iter().flatten().chain(self.env.iter().flat_map(|(_, pieces)| pieces)).any(|p| p == piece)
    }

    /// Its name in lowercase with its program, which tells it from every other converter: two
    /// presets may show one format, each through its own program.
    fn id(&self) -> String {
        format!("{} by {}", self.name.to_lowercase(), self.program)
    }

    /// How ready a preset is to show the file at `place` ([`Ready`], [`chosen`]).
    fn ready(&self, place: Option<&str>) -> Ready {
        (on_path_or_there(self.program), self.allowed(place))
    }

    /// The name [`ALLOW`] allows it by, in lowercase: its own, `graphviz`, or its program's where
    /// presets share one, `pandoc`.
    fn key(&self) -> String {
        self.approval.clone()
    }

    /// What the reader allows, as they are told it: its format, `Graphviz`, or its program where
    /// allowing it allows every preset of that program, `pandoc`.
    fn approved(&self) -> &'static str {
        if self.approval == self.name.to_lowercase() { self.name } else { self.short() }
    }

    /// Whether it may run for the file at `place` ([`Input::place`]): the reader's own always, a
    /// preset once allowed, and one with a warning once allowed for that file too.
    fn allowed(&self, place: Option<&str>) -> bool {
        let here = || self.warning.is_some() && place.is_some_and(|place| allowed_here(&self.key(), place));
        !self.preset || allowed(&self.key()) || here()
    }

    /// What the reader allows to run it ([`Consent`]), for a file that `again` opens again. One with
    /// a warning is allowed for the file at `place` alone, where it has one.
    fn consent(&self, again: Option<Reopener>, place: Option<&str>) -> Consent {
        let key = self.key();
        let here = place.filter(|_| self.warning.is_some()).map(str::to_owned);
        let allowing: Arc<dyn Fn() + Send + Sync> = {
            let (key, here) = (key.clone(), here.clone());
            match here {
                Some(place) => Arc::new(move || allow_here(&key, &place)),
                None => Arc::new(move || allow(&key)),
            }
        };
        let given: Arc<dyn Fn() -> bool + Send + Sync> = {
            let (key, here) = (key.clone(), here.clone());
            Arc::new(move || allowed(&key) || here.as_deref().is_some_and(|place| allowed_here(&key, place)))
        };
        Consent {
            name: self.approved().to_owned(),
            subject: self.quoted(),
            option: ALLOW,
            value: key,
            allow: allowing,
            once: here.is_some(),
            given,
            again,
        }
    }

    /// Its program as a card names it: the file's name alone, of a path.
    fn short(&self) -> &'static str {
        self.program.rsplit('/').next().unwrap_or(self.program)
    }

    /// Its program's name as the reader is shown it: in straight double quotes, `"dot"`.
    fn quoted(&self) -> String {
        format!("\"{}\"", self.short())
    }

    /// The article before its name: "a" Graphviz file, "an" OPML file.
    fn article(&self) -> &'static str {
        if self.name.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }
    }

    /// What it shows, as a card says it: "a Graphviz file", and the program that shows it.
    fn a_file(&self) -> Vec<Run> {
        vec![
            words(format!("This is {} {} file. {} can show it by running the ", self.article(), self.name, crate::NAME)),
            code(self.quoted()),
            words(" command, an external program."),
        ]
    }

    /// The card that asks for it ([`Notice`]). A program's name is quoted, and code on the card. One
    /// with a warning says it, and is allowed for the file alone; where `A` can't open the file
    /// again (`asks` false: a pipe), it asks for nothing and names the option.
    fn unapproved(&self, asks: bool) -> Notice {
        let program = self.short();
        let (option, key) = (ALLOW.trim_start_matches('-'), self.key());
        // The key bound by default: a backend can't see the keymap.
        let press = |end: &str| vec![words(format!("Press \"A\" to allow {} to use the ", crate::NAME)), code(self.quoted()), words(end.to_owned())];
        let a = self.article();
        let paragraphs = match self.warning {
            None => vec![
                self.a_file(),
                press(" command to show it."),
                vec![words(format!("{} remembers it as ", crate::NAME)), code(format!("{option} = [\"{key}\"]")), words(".")],
            ],
            Some(effect) => {
                let warns = vec![
                    words(format!("{} {} file can make ", capitalized(a), self.name)),
                    code(self.quoted()),
                    words(format!(" {effect}. Approve it only for a file that you trust.")),
                ];
                let every = match asks {
                    true => vec![
                        words(format!("To allow it for every {} file, set ", self.name)),
                        code(format!("{option} = [\"{key}\"]")),
                        words(" in your config."),
                    ],
                    false => vec![words("To run it, give "), code(format!("{ALLOW} {key}")), words(".")],
                };
                let mut paragraphs = vec![self.a_file(), warns];
                if asks {
                    paragraphs.push(press(" command for this file alone."));
                }
                paragraphs.push(every);
                paragraphs
            }
        };
        let line = match self.warning {
            None => format!("{} is not approved yet. It shows {} files: give {ALLOW} {key}, or press A in the pager.", self.quoted(), self.name),
            Some(effect) => format!(
                "{} is not approved yet. {} {} file can make {} {effect}: give {ALLOW} {key} to run it.",
                self.quoted(),
                capitalized(a),
                self.name,
                self.quoted()
            ),
        };
        Notice {
            title: vec![code(self.quoted()), words(" is not approved yet")],
            paragraphs,
            tile: vec![code(program), words(" not approved")],
            line,
        }
    }

    /// Whether its program is there to run for a file in `dir` ([`found`]): asked as each file
    /// opens, so that a program installed meanwhile is found.
    fn installed(&self, dir: &Path) -> bool {
        found(self.program, dir)
    }

    /// The card that says its program isn't there ([`Notice`]). It asks for nothing.
    fn uninstalled(&self) -> Notice {
        let program = self.short();
        let path = format!("\"{}\"", self.program);
        let (where_not, on_path) = match self.program.contains('/') {
            true => (vec![words(format!("{} can't find ", crate::NAME)), code(path.clone()), words(".")], ""),
            false => (vec![words(format!("{} can't find ", crate::NAME)), code(self.quoted()), words(" on your PATH.")], " on your PATH"),
        };
        Notice {
            title: vec![code(self.quoted()), words(" is not installed")],
            // The key bound by default, as for `A`.
            paragraphs: vec![self.a_file(), where_not, vec![words("Install it, then press \"r\" to open the file again.")]],
            tile: vec![code(program), words(" not installed")],
            line: format!(
                "{} is not installed. {} shows {} files by running {path}, and can't find it{on_path}.",
                self.quoted(),
                crate::NAME,
                self.name
            ),
        }
    }

    /// What is said of a document's block or picture that it didn't draw, its program missing.
    fn not_run(&self) -> String {
        format!("{} not run: {} is not installed", self.name, self.quoted())
    }
}

/// `word` with its first letter in upper case: "An", of "an".
fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// A card shown in place of a file: what its band says, its paragraphs, what a list's tile says,
/// each in runs of words and code ([`card::Run`]), and the one line that says it where no card is
/// drawn.
struct Notice {
    title: Vec<Run>,
    paragraphs: Vec<Vec<Run>>,
    tile: Vec<Run>,
    line: String,
}

/// The presets the reader allowed, by the names that allow them ([`Converter::key`]): the option's,
/// then each allowed in this run ([`Consent::allow`]).
static ALLOWED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The presets refused for want of consent where no page could ask for it (a document's pictures),
/// by their names in lowercase.
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The converters whose program was missing where no page could say so (a document's pictures),
/// by their own names in lowercase ([`Converter::id`]).
static MISSING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The presets with a warning refused where no page could ask (a document's pictures), by their own
/// names ([`Converter::id`]): `A` never allows them for a file that the reader didn't see, so the
/// reader is told the option ([`Backend::not_run`]).
static WARNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The presets with a warning that the reader allowed for one file each ([`Converter::warning`]):
/// the name that allows each, and the file's place ([`Input::place`]).
static ALLOWED_HERE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// `key` added to `list`, once.
fn noted(list: &Mutex<Vec<String>>, key: String) {
    let mut list = list.lock().unwrap_or_else(PoisonError::into_inner);
    if !list.contains(&key) {
        list.push(key);
    }
}

fn allowed(key: &str) -> bool {
    ALLOWED.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|name| name == key)
}

fn allow(key: &str) {
    let mut allowed = ALLOWED.lock().unwrap_or_else(PoisonError::into_inner);
    if !allowed.iter().any(|name| name == key) {
        allowed.push(key.to_owned());
    }
}

/// Whether `key` is allowed for the file at `place` alone.
fn allowed_here(key: &str, place: &str) -> bool {
    ALLOWED_HERE.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|(name, at)| name == key && at == place)
}

/// `key` allowed for the file at `place` alone, for the rest of the run.
fn allow_here(key: &str, place: &str) {
    let mut allowed = ALLOWED_HERE.lock().unwrap_or_else(PoisonError::into_inner);
    if !allowed.iter().any(|(name, at)| name == key && at == place) {
        allowed.push((key.to_owned(), place.to_owned()));
    }
}

/// The converters of this run, once the config is read ([`Backend::configure`]); none until then.
static CONVERTERS: OnceLock<Vec<Converter>> = OnceLock::new();

/// The converters of this run.
fn converters() -> &'static [Converter] {
    CONVERTERS.get_or_init(Vec::new)
}

impl Backend for Converters {
    fn name(&self) -> &'static str {
        "converters"
    }

    fn shows(&self) -> &'static str {
        SHOWS
    }

    fn formats(&self) -> Vec<Format> {
        converters().iter().map(|converter| converter.format).collect()
    }

    fn credits(&self) -> &[&'static str] {
        static CREDITS: OnceLock<Vec<&'static str>> = OnceLock::new();
        CREDITS.get_or_init(|| {
            let mut programs: Vec<&'static str> = Vec::new();
            // The programs that are there: one missing shows nothing.
            for converter in converters().iter().filter(|converter| on_path_or_there(converter.program)) {
                if !programs.contains(&converter.program) {
                    programs.push(converter.program);
                }
            }
            programs
        })
    }

    fn options(&self) -> &'static [OptionSpec] {
        &[OptionSpec {
            name: ALLOW,
            short: None,
            value: Some("NAMES"),
            help: "the external tools clv ships that may run, as graphviz,pandoc (press A in the pager to approve one)",
            alias: None,
            shape: Shape::Names,
            config: Settable::Yes,
        }]
    }

    /// A document's blocks and a list's files may be any file's, so `--approve-tools` holds for any.
    fn options_apply_to_all(&self) -> bool {
        true
    }

    /// The claim of the converter that converts the file ([`chosen`]). A table of the reader's
    /// claims by the config, which no other claim outranks: the reader named the format. A preset
    /// claims by the name alone, whatever `starts-with` it has, so a backend that knows the file by
    /// its first bytes wins: a Word 97-2003 template named `.dot` is Word's, not Graphviz's.
    fn claim(&self, path: &str, head: &[u8]) -> Option<Claim> {
        // The presets of a format make one claim, so the file's own approval doesn't matter here.
        let (_, converter, extension) = chosen(converters(), None, |converter| converter.converts(path, head))?;
        Some(match converter.preset {
            true => Claim::by(Basis::Name, converter.name, "").named(extension),
            false => Claim::by(Basis::Config, converter.name, "a table of your config").named(extension),
        })
    }

    /// A document may show what a converter makes as a picture: a fenced block in one of its fences,
    /// or a picture by path. What it makes goes to another backend, never to a converter.
    fn draws_pictures(&self) -> bool {
        true
    }

    /// It runs a program to open a file: a list's tile runs it once the tile is wanted.
    fn deferred(&self, _path: &str, _head: &[u8]) -> Option<Deferred> {
        Some(Deferred { settings: &[] })
    }

    fn open(&self, input: Input, options: &Parsed<'_>) -> Result<Opened, String> {
        converted(input, options, Open::Whole)
    }

    fn open_at(&self, input: Input, options: &Parsed<'_>, room: Room) -> Result<Opened, String> {
        converted(input, options, Open::At(room))
    }

    fn open_tile(&self, input: Input, options: &Parsed<'_>, room: Room) -> Result<Opened, String> {
        converted(input, options, Open::Tile(room))
    }

    fn table(&self) -> Option<&'static str> {
        Some(TABLE)
    }

    fn configure(&self, table: Option<&Table>, options: &Parsed<'_>) -> Result<(), (usize, String)> {
        let mut read = table.map(read).transpose()?.unwrap_or_default();
        let own = |name: &str| read.iter().any(|converter| converter.name.eq_ignore_ascii_case(name));
        // Each preset, its program found or not: it claims its files, and says when it is missing.
        let presets: Vec<Converter> = presets().into_iter().filter(|preset| !own(preset.name)).collect();
        read.extend(presets);
        let names = options.value(ALLOW).map(crate::args::names).transpose().map_err(|why| (0, format!("{ALLOW}: {why}")))?;
        names.unwrap_or_default().iter().for_each(|name| allow(name));
        CONVERTERS.set(read).map_err(|_| (0, "the external tools were set already".to_owned()))
    }

    fn template(&self) -> Table {
        Table(presets_written().into_iter().map(|(name, keys)| Item { key: name.to_owned(), line: 0, value: Data::Table(keys) }).collect())
    }

    /// Each converter of the config, and each preset, as a row: its format, its program, whether the
    /// program is found (on `PATH`, or where the config names it), whether it is approved (`your
    /// config` for the reader's own), and its files, the extensions then the fences.
    fn tabled(&self, _options: &Parsed<'_>) -> Option<Tabled> {
        let row = |converter: &Converter| {
            let installed = if on_path_or_there(converter.program) { "yes" } else { "no" };
            let approved = match (converter.preset, allowed(&converter.key())) {
                (false, _) => "your config",
                (true, true) => "yes",
                (true, false) => "not yet",
            };
            let extensions = converter.format.extensions.iter().map(|extension| format!(".{extension}"));
            let fences = converter.format.fences.iter().map(|fence| format!("```{fence}"));
            let files = extensions.chain(fences).collect::<Vec<_>>().join(" ");
            vec![converter.name.to_owned(), converter.program.to_owned(), installed.into(), approved.into(), files]
        };
        let rows: Vec<Vec<String>> = converters().iter().map(row).collect();
        Some(Tabled {
            heading: format!("External tools (press A in the pager, or give {ALLOW} NAME, to approve one):"),
            columns: vec!["Format", "Program", "Installed", "Approved", "Files"],
            rows,
        })
    }

    fn stop(&self) {
        stop_all(&ACTIVE);
    }

    fn runs_programs(&self) -> bool {
        true
    }

    fn refused(&self) -> Vec<Consent> {
        let refused = REFUSED.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let wanted = |converter: &&Converter| refused.contains(&converter.id()) && !converter.allowed(None);
        // One for each name to allow: the presets of one program ask for it once.
        let mut asked: Vec<Consent> = Vec::new();
        for converter in converters().iter().filter(wanted) {
            if !asked.iter().any(|consent| consent.value == converter.approval) {
                asked.push(converter.consent(None, None));
            }
        }
        asked
    }

    /// Then the presets with a warning that a document's pictures were refused for, once for each
    /// name that allows them, with the option: `A` allows none of them.
    fn not_run(&self) -> Vec<String> {
        let missing = MISSING.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut said: Vec<String> = converters().iter().filter(|converter| missing.contains(&converter.id())).map(Converter::not_run).collect();
        let warned = WARNED.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let option = ALLOW.trim_start_matches('-');
        for converter in converters().iter().filter(|converter| warned.contains(&converter.id()) && !converter.allowed(None)) {
            let line = format!("{} not run: give {ALLOW} {}, or set {option} in the config", converter.approved(), converter.key());
            if !said.contains(&line) {
                said.push(line);
            }
        }
        said
    }

    /// Its command runs again on a file that it failed on: the cause may be in another file, such as a
    /// chapter that a LaTeX document includes.
    fn forget_failures(&self) {
        CACHE.forget_failures();
    }
}

/// Whether `program`, a name or an absolute path, is there to run.
fn on_path_or_there(program: &str) -> bool {
    found(program, Path::new("/"))
}

/// How a file is opened, by the backend that shows what its converter made of it.
#[derive(Clone, Copy)]
enum Open {
    Whole,
    At(Room),
    Tile(Room),
}

/// How ready a preset is to show a file ([`Converter::ready`]): whether its program is there, then
/// whether the reader allowed it. The first counts more: a program that is there can ask, and one
/// that is missing can't run, allowed or not.
type Ready = (bool, bool);

/// Of `all`, the converter whose extension `matched` matches more of a file's name, with its place
/// among them and that extension. Of those that match as much, the first: a table of the reader's,
/// which come before the presets. Where the first is a preset and other presets match as much,
/// the readiest of them ([`readiest`]): two presets may show one format through two programs, as
/// Weavon and pandoc do, and the reader may have one of the programs alone
/// ([ADR-0051](../../docs/adr/0051-of-two-presets-for-a-file-the-readiest-runs.md)). A program is
/// looked for on disk only then. A preset allowed for the file at `place` alone is as allowed.
fn chosen<'a>(
    all: &'a [Converter],
    place: Option<&str>,
    matched: impl Fn(&Converter) -> Option<&'static str>,
) -> Option<(usize, &'a Converter, &'static str)> {
    let matches: Vec<(usize, &Converter, &'static str)> =
        all.iter().enumerate().filter_map(|(at, converter)| Some((at, converter, matched(converter)?))).collect();
    let longest = matches.iter().map(|(_, _, extension)| extension.len()).max()?;
    let mut equal = matches.into_iter().filter(|(_, _, extension)| extension.len() == longest);
    let first = equal.next()?;
    let mut presets: Vec<(usize, &Converter, &'static str)> = equal.filter(|(_, converter, _)| converter.preset).collect();
    if presets.is_empty() || !first.1.preset {
        return Some(first);
    }
    presets.insert(0, first);
    let at = readiest(presets.iter().map(|(_, converter, _)| converter.ready(place)))?;
    presets.get(at).copied()
}

/// The place of the readiest of `ready`, the first of those as ready: a preset whose program is
/// there and allowed, else one whose program is there, else one that the reader allowed, else the
/// first.
fn readiest(ready: impl Iterator<Item = Ready>) -> Option<usize> {
    let mut best: Option<(usize, Ready)> = None;
    for (at, ready) in ready.enumerate() {
        if best.is_none_or(|(_, most)| ready > most) {
            best = Some((at, ready));
        }
    }
    best.map(|(at, _)| at)
}

/// `input` converted by the converter that converts it: a fenced block, by the first that lists its
/// language, as [`super::fenced`] chose it, and its extension by the block's name; and what that made
/// opened by the backend that opens it by its first bytes, as `how` says.
fn converted(input: Input, options: &Parsed<'_>, how: Open) -> Result<Opened, String> {
    let all = converters();
    let lists = |converter: &Converter, language: &str| converter.format.fences.iter().any(|fence| fence.eq_ignore_ascii_case(language));
    let by_fence = |language: &str| {
        let (at, converter) = all.iter().enumerate().find(|(_, converter)| lists(converter, language))?;
        Some((at, converter, converter.named(&input.path).or_else(|| converter.format.extensions.first().copied())?))
    };
    // A document's picture has no card to read, so a preset allowed for its file alone doesn't run
    // for it: only one allowed for every file does.
    let place = input.place().filter(|_| !matches!(how, Open::Whole));
    let (at, converter, extension) = match input.fence() {
        Some(language) => by_fence(language),
        None => chosen(all, place.as_deref(), |converter| converter.converts(&input.path, &input.head)),
    }
    .ok_or_else(|| format!("{}: no external tool shows it", input.path))?;
    let path = input.path.clone();
    // Where its command would run: beside the file on disk, else nowhere a path leads.
    let dir = input.on_disk().ok().and_then(|real| real.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("/"));
    if !converter.installed(&dir) {
        return missing(&path, converter, options, how);
    }
    if !converter.allowed(place.as_deref()) {
        if matches!(how, Open::Whole) {
            input.refuse(converter.consent(None, None));
        }
        return asked(&path, converter, place.as_deref(), reopener(input), options, how);
    }
    // What a document made of it reads its pictures from: what is beside the file, never what is
    // beside what the command wrote.
    let beside = input.beside();
    let made = made(at, converter, extension, input).map_err(|why| format!("{path}: {why}"))?;
    shown(&path, converter, made, beside, options, how)
}

/// How `input`, a file held in another, is opened again once its converter is allowed: from its
/// holder, as a list's tile is ([`Reopen`]). None for a file on disk, which is opened again by its
/// path, and for one that can't be come back to, such as a pipe.
fn reopener(input: Input) -> Option<Reopener> {
    let held = input.later().ok().filter(|reopen| matches!(reopen, Reopen::Held { .. }))?;
    Some(Arc::new(move |options: &Parsed<'_>, room: Room| match converted(held.input()?, options, Open::At(room))? {
        Opened::Pages(pages) => Ok(pages),
        Opened::Files(_) => Err("it holds files".into()),
    }))
}

/// A file of `converter`'s, at `place`, a preset not yet allowed: a card that asks for it, shown as
/// a file or a tile is ([`carded`]). A document's picture can't ask: it is refused, and the reader
/// is told through [`Backend::refused`], or for a preset with a warning through
/// [`Backend::not_run`]. A preset with a warning is allowed for a file alone, so a file with no
/// place (a pipe) asks for nothing.
fn asked(
    path: &str,
    converter: &Converter,
    place: Option<&str>,
    reopen: Option<Reopener>,
    options: &Parsed<'_>,
    how: Open,
) -> Result<Opened, String> {
    let asks = place.is_some() || converter.warning.is_none();
    let notice = converter.unapproved(asks);
    if matches!(how, Open::Whole) {
        match converter.warning {
            Some(_) => noted(&WARNED, converter.id()),
            None => noted(&REFUSED, converter.id()),
        }
        return Err(format!("{path}: {}", notice.line));
    }
    carded(path, converter, notice, asks.then(|| converter.consent(reopen, place)), options, how)
}

/// A file of `converter`'s, whose program isn't there: a card that says so, shown as a file or a
/// tile is ([`carded`]), which asks for nothing. A document's picture can't say it: it is left out,
/// and the reader is told through [`Backend::not_run`].
fn missing(path: &str, converter: &Converter, options: &Parsed<'_>, how: Open) -> Result<Opened, String> {
    let notice = converter.uninstalled();
    if matches!(how, Open::Whole) {
        noted(&MISSING, converter.id());
        return Err(format!("{path}: {}", notice.line));
    }
    carded(path, converter, notice, None, options, how)
}

/// `notice` drawn as a card ([`card`]) in place of `converter`'s file at `path`, as a page or a list's
/// tile, by the backend that shows drawings; with `consent`, what it asks for, if anything ([`Carded`]). A
/// tile's card keeps the page's, for the file gone into from its tile ([`Source::tile`]).
fn carded(path: &str, converter: &Converter, notice: Notice, consent: Option<Consent>, options: &Parsed<'_>, how: Open) -> Result<Opened, String> {
    let refused = format!("{path}: {}", notice.line);
    let others: Vec<&'static dyn Backend> = BACKENDS.iter().copied().filter(|backend| backend.name() != Converters.name()).collect();
    let name = format!("{path} (card)");
    let (path, tool) = (path.to_owned(), converter.quoted());
    let page = card::page(&notice.title, &notice.paragraphs);
    let head = |drawing: &[u8]| drawing.get(..HEAD as usize).unwrap_or(drawing).to_vec();
    let Some(backend) = opener(&others, &name, &head(&page)) else { return Err(refused) };
    let card = Card { path, tool, name, page, backend, options: Arc::new(options.owned()), consent, line: notice.line };
    match how {
        Open::Tile(room) => {
            let tile = card::tile(&notice.tile);
            let first = head(&tile);
            let again: Again = Arc::new(move || Ok(tile.clone()));
            match backend.open_tile(Input::held(card.name.clone(), first, again), options, room)? {
                Opened::Pages(pages) => Ok(Opened::Pages(Box::new(Carded { pages, whole: Some(Arc::new(card.clone())), card }))),
                Opened::Files(_) => Err(refused),
            }
        }
        Open::At(room) => card.opened(Some(room)).map(|carded| Opened::Pages(Box::new(carded))).map_err(|_| refused),
        Open::Whole => card.opened(None).map(|carded| Opened::Pages(Box::new(carded))).map_err(|_| refused),
    }
}

/// What a card in place of a file is made of: the file's path, its external tool as the reader is
/// told it, the card's page, as SVG, the backend that draws it with the options it was opened with, the [`Consent`] it asks for, if any, and the line that says it where
/// no page is drawn ([`Source::stands_in`]).
#[derive(Clone)]
struct Card {
    path: String,
    tool: String,
    name: String,
    page: Vec<u8>,
    backend: &'static dyn Backend,
    options: Arc<OwnedOptions>,
    consent: Option<Consent>,
    line: String,
}

impl Card {
    /// This card once the file couldn't be opened, for `why`: it says that, and asks for nothing.
    fn failed(self, why: &str) -> Self {
        // The file is the one on screen: what names it is left out.
        let why = why.strip_prefix(&format!("{}: ", self.path)).unwrap_or(why);
        let title = [code(self.tool.clone()), words(" can't show this file")];
        // The key bound by default, as for `A`.
        let page = card::page(&title, &[vec![code(why)], vec![words("Press \"r\" to try again.")]]);
        Self { page, consent: None, line: why.to_owned(), ..self }
    }

    /// The card's page, opened for `room`, or as the backend opens a file without one.
    fn opened(self, room: Option<Room>) -> Result<Carded, String> {
        let page = self.page.clone();
        let head = page.get(..HEAD as usize).unwrap_or(&page).to_vec();
        let again: Again = Arc::new(move || Ok(page.clone()));
        let input = Input::held(self.name.clone(), head, again);
        let opened = match room {
            Some(room) => self.backend.open_at(input, &self.options.parsed(), room)?,
            None => self.backend.open(input, &self.options.parsed())?,
        };
        match opened {
            Opened::Pages(pages) => Ok(Carded { pages, whole: None, card: self }),
            Opened::Files(_) => Err("it holds files".into()),
        }
    }
}

/// A card in place of a file ([`Card`]): its pages, and for a list's tile, the card whose page the
/// file shows once gone into.
struct Carded {
    pages: Box<dyn Source + Send>,
    whole: Option<Arc<Card>>,
    card: Card,
}

impl Source for Carded {
    fn pages(&self) -> usize {
        self.pages.pages()
    }

    fn size(&self, page: usize) -> Option<(f32, f32)> {
        self.pages.size(page)
    }

    fn natural(&self, page: usize) -> bool {
        self.pages.natural(page)
    }

    fn renderer(&self) -> Result<Box<dyn Render + '_>, String> {
        self.pages.renderer()
    }

    fn pool(&self, threads: usize) -> Box<dyn Pool> {
        self.pages.pool(threads)
    }

    fn consent(&self) -> Option<Consent> {
        self.card.consent.clone()
    }

    fn stands_in(&self) -> Option<String> {
        Some(self.card.line.clone())
    }

    /// Not while it asks for what isn't allowed yet: it goes on asking.
    fn unopened(&self, room: Room) -> Option<Unopened> {
        let card = self.card.clone();
        card.consent.as_ref().is_none_or(|consent| (consent.given)()).then(|| -> Unopened {
            Box::new(move |why| {
                // `r` runs the tool again on the file as it is: what it failed on may be in another
                // file, such as a chapter that a LaTeX document includes.
                CACHE.forget_failures();
                card.failed(why).opened(Some(room)).map(|carded| Box::new(carded) as Box<dyn Source + Send>)
            })
        })
    }

    /// A tile's card, gone into: the card's page, opened for `room`.
    fn relayout(&self, _values: Values, room: Room) -> Option<super::Job> {
        let card = Card::clone(self.whole.as_deref()?);
        Some(Box::new(move || card.opened(Some(room)).map(|carded| Box::new(carded) as Box<dyn Source + Send>)))
    }

    fn tile(&self) -> bool {
        self.whole.is_some()
    }
}

/// What `converter`, the `at`th, made of `input`: kept from before, or its command run now.
fn made(at: usize, converter: &Converter, extension: &'static str, input: Input) -> Result<Arc<Vec<u8>>, String> {
    let of = match input.on_disk() {
        Ok(real) => match Stamp::of(&real) {
            Some(stamp) => Of::Disk(real, stamp),
            None => return Err("it can't be found again".into()),
        },
        Err(_) => match input.at_most(MAX_INPUT)? {
            Some(bytes) => Of::Bytes(hashed(&bytes), Arc::new(bytes)),
            None => return Err(format!("it is more than {} MiB to convert", MAX_INPUT >> 20)),
        },
    };
    CACHE.made(Key { converter: at, extension, of: of.clone() }, || ran(converter, extension, &of))
}

/// What `converter`'s command makes of the file `of`, which it converts by `extension`, or why
/// nothing, for the reader.
fn ran(converter: &Converter, extension: &str, of: &Of) -> Result<Arc<Vec<u8>>, String> {
    let private = Private::new().map_err(|e| format!("no temporary directory for {} ({e})", converter.program))?;
    // `{outdir}`, a directory of the private one: `{out}` and whatever `output` names are in it, and
    // nothing else. The input with no path of its own is written beside it, never in it.
    let outdir = private.path().join("out");
    std::fs::create_dir(&outdir).map_err(|e| format!("no temporary directory for {} ({e})", converter.program))?;
    let out = outdir.join("out");
    let (input, dir, stdin) = match of {
        Of::Disk(real, _) => {
            let dir = real.parent().unwrap_or(Path::new("/")).to_path_buf();
            let stdin = match converter.takes(&Piece::In) {
                true => Feed::Null,
                false => {
                    // Opened here too, to say plainly why it can't be: the supervisor opens it again.
                    std::fs::File::open(real).map_err(|e| format!("it can't be read ({e})"))?;
                    Feed::File(real.clone())
                }
            };
            (real.clone(), dir, stdin)
        }
        Of::Bytes(_, bytes) => {
            // Written to a file of its own, given by `{in}` or for its stdin, in a directory of the
            // private one beside `{outdir}`: `output` names a file in `{outdir}`, so a command that
            // writes nothing never has the input read as its output, and every name there is free.
            let staged = private.path().join("in");
            let file = staged.join(format!("in.{extension}"));
            std::fs::create_dir(&staged)
                .and_then(|()| std::fs::write(&file, bytes.as_slice()))
                .map_err(|e| format!("it can't be written for {} ({e})", converter.program))?;
            let stdin = match converter.takes(&Piece::In) {
                true => Feed::Null,
                false => Feed::File(file.clone()),
            };
            (file, staged, stdin)
        }
    };
    let text =
        |path: &Path| path.to_str().map(str::to_owned).ok_or_else(|| format!("its path isn't UTF-8, so {} can't be given it", converter.program));
    let (input, dir_text, out_text, outdir) = (text(&input)?, text(&dir)?, text(&out)?, text(&outdir)?);
    let places = Places { input: &input, dir: &dir_text, out: &out_text, outdir: &outdir, stem: stem(&input) };
    let argv: Vec<String> = converter.run.iter().map(|pieces| filled(pieces, &places)).collect();
    let env: Vec<(String, String)> = converter.env.iter().map(|(key, pieces)| (key.clone(), filled(pieces, &places))).collect();
    let output = converter.output.as_ref().map(|(named, pieces)| (named, PathBuf::from(filled(pieces, &places))));
    // `{stem}` may make `.` or `..` of a name after `{outdir}/`: a file named `...` or `..x`.
    let no_file = |path: &PathBuf| path.to_str().and_then(|path| path.rsplit('/').next()).is_none_or(|name| matches!(name, "" | "." | ".."));
    if let Some((named, _)) = output.as_ref().filter(|(_, path)| no_file(path)) {
        return Err(format!("{OUTPUT} = {named:?} names no file for it"));
    }
    let out = match &output {
        Some((named, path)) => Some(Out { path, named }),
        None => converter.takes(&Piece::Out).then_some(Out { path: &out, named: "{out}" }),
    };
    let job = Job { env: &env, argv: &argv, dir: &dir, private: Some(private.path()), stdin, out, time: converter.time, most: MAX_OUTPUT };
    run(job).map(Arc::new).map_err(|failure| failure.said(converter.program))
}

/// What `{stem}` stands for: the name of the file at `input` without its last extension, as LilyPond
/// and Tectonic name what they write. A name with a leading dot and no other is its own stem.
fn stem(input: &str) -> &str {
    Path::new(input).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or_default()
}

/// What `converter` made of the file at `path`, opened by the backend that opens it by its first
/// bytes, never a converter, under a name that no backend goes by: so a converter's HTML from a
/// `.md` is HTML. A document among what is made reads its pictures from `beside`, what is beside
/// the file ([`Input::beside`]), and through no program, since a program made it.
fn shown(path: &str, converter: &Converter, made: Arc<Vec<u8>>, beside: Option<Beside>, options: &Parsed<'_>, how: Open) -> Result<Opened, String> {
    let head = made.get(..HEAD as usize).unwrap_or(&made).to_vec();
    let path = format!("{path} (converted)");
    let others: Vec<&dyn Backend> = BACKENDS.iter().copied().filter(|backend| backend.name() != Converters.name()).collect();
    let Some(backend) = opener(&others, &path, &head) else {
        return Err(format!(
            "{path}: what {} wrote is no format {} shows (the external tool {} in [{TABLE}.{}])",
            converter.program,
            crate::NAME,
            converter.name,
            converter.name
        ));
    };
    let again: Again = Arc::new(move || Ok(made.to_vec()));
    let mut input = Input::held(path, head, again).made_by_a_program(true);
    if let Some((near, from_top)) = beside {
        input = input.held_near(near, from_top);
    }
    match how {
        Open::Whole => backend.open(input, options),
        Open::At(room) => backend.open_at(input, options, room),
        Open::Tile(room) => backend.open_tile(input, options, room),
    }
}

// The config.

/// The converters `table`, the config's `[tool]`, sets: each `[tool.<Name>]`, in the order of
/// the file; or the line where one is wrong, and why.
fn read(table: &Table) -> Result<Vec<Converter>, (usize, String)> {
    if table.0.len() > MAX_CONVERTERS {
        return Err((table.0.first().map_or(0, |item| item.line), format!("more than {MAX_CONVERTERS} external tools")));
    }
    let mut read: Vec<Converter> = Vec::new();
    for item in &table.0 {
        let name = item.key.as_str();
        let wrong = |why: String| (item.line, format!("{TABLE}.{name}: {why}"));
        let Data::Table(keys) = &item.value else {
            return Err((item.line, format!("{TABLE}.{name}: expected a table, [{TABLE}.{name}], got {}", item.value.got())));
        };
        if name.is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(wrong(format!("an external tool's name is 1 to {MAX_NAME} bytes, none of them a control character")));
        }
        if read.iter().any(|other| other.name.eq_ignore_ascii_case(name)) {
            return Err(wrong("another external tool has this name".into()));
        }
        read.push(converter(name, keys).map_err(|(line, why)| (line.unwrap_or(item.line), format!("{TABLE}.{name}: {why}")))?);
    }
    Ok(read)
}

/// The converter called `name`, from its table's `keys`; or the line where it is wrong (`None`, the
/// table's own), and why.
fn converter(name: &str, keys: &Table) -> Result<Converter, (Option<usize>, String)> {
    let mut extensions = None;
    let mut starts_with = Vec::new();
    let mut run = None;
    let mut fences = Vec::new();
    let mut time = Duration::from_secs(TIME_DEFAULT);
    let mut env = Vec::new();
    let mut written = None;
    for item in &keys.0 {
        let wrong = |why: String| (Some(item.line), format!("{}: {why}", item.key));
        match item.key.as_str() {
            EXTENSIONS => extensions = Some(names(&item.value, "an extension", true, true).map_err(wrong)?),
            FENCES => fences = names(&item.value, "a fence's language", false, false).map_err(wrong)?,
            STARTS_WITH => starts_with = prefixes(&item.value).map_err(wrong)?,
            RUN => run = Some(command(&item.value).map_err(wrong)?),
            TIME => match &item.value {
                Data::Integer(seconds @ 1..=MAX_TIME) => time = Duration::from_secs(seconds.unsigned_abs()),
                other => return Err(wrong(format!("expected the seconds the command may take, 1 to {MAX_TIME}, got {}", other.got()))),
            },
            ENV => env = environment(&item.value).map_err(wrong)?,
            OUTPUT => written = Some((item.line, output(&item.value).map_err(wrong)?)),
            other => return Err((Some(item.line), format!("{other} is no key of an external tool's (they are {})", KEYS.join(", ")))),
        }
    }
    let extensions = extensions.ok_or((None, format!("{EXTENSIONS} is missing: the extensions of its files, as [\"dot\"]")))?;
    let run = run.ok_or((None, format!("{RUN} is missing: the program, then its arguments, as [\"dot\", \"-Tsvg\"]")))?;
    let program = match run.first().map(Vec::as_slice) {
        Some([Piece::Text(program)]) => leaked(program),
        _ => return Err((None, format!("{RUN}: its first is the program, without a placeholder"))),
    };
    // A command that is told no place to write can't write where `output` says.
    let told = run.iter().flatten().chain(env.iter().flat_map(|(_, pieces)| pieces)).any(|piece| matches!(piece, Piece::Out | Piece::OutDir));
    if let Some((line, _)) = written.as_ref().filter(|_| !told) {
        return Err((
            Some(*line),
            format!("{OUTPUT}: neither {RUN} nor {ENV} names {{out}} or {{outdir}}, so the command can't know where to write it"),
        ));
    }
    let output = written.map(|(_, output)| output);
    // The desktop goes by the last part of a name alone: `gz` for `ls.1.gz`.
    let mut names: Vec<String> = Vec::new();
    for last in extensions.iter().filter_map(|extension| extension.rsplit('.').next()) {
        if !names.iter().any(|name| name == last) {
            names.push(last.to_owned());
        }
    }
    let format =
        Format { name: leaked(name), extensions: leaked_all(extensions), fences: leaked_all(fences), settings: &[], names: leaked_all(names) };
    Ok(Converter {
        name: format.name,
        format,
        starts_with,
        run,
        program,
        time,
        env,
        output,
        preset: false,
        approval: name.to_lowercase(),
        warning: None,
    })
}

/// `value` as a list of extensions or fences (each `what`): an array of words, in lowercase here;
/// ASCII alone, since names are matched in ASCII's case, as every backend's are;
/// at least one where `required`. Where `dotted`, a name may be words between dots (`1.gz`), but
/// never starts or ends with one.
fn names(value: &Data, what: &str, required: bool, dotted: bool) -> Result<Vec<String>, String> {
    let shape = match dotted {
        true => "words of ASCII letters, digits, -, _ or + between dots, without a leading dot",
        false => "a word of ASCII letters, digits, -, _ or +, without a dot",
    };
    let expected = || format!("expected an array of strings, each {what}: {shape}, got {}", value.got());
    let Data::Array(items) = value else { return Err(expected()) };
    if items.len() > MAX_NAMES || (required && items.is_empty()) {
        return Err(format!("expected 1 to {MAX_NAMES} of them, got {}", items.len()));
    }
    let mut names: Vec<String> = Vec::new();
    for item in items {
        let Data::Text(name) = item else { return Err(expected()) };
        let word = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_+".contains(c));
        let parts = match dotted {
            true => name.split('.').all(word),
            false => word(name),
        };
        if !parts || name.len() > MAX_NAME {
            return Err(format!("{:?} is not {what}: {shape}", name.chars().take(40).collect::<String>()));
        }
        let name = name.to_ascii_lowercase();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// `value` as what a file's first bytes may start with: an array of strings, each 1 to [`HEAD`]
/// bytes, at most [`MAX_NAMES`] of them.
fn prefixes(value: &Data) -> Result<Vec<Vec<u8>>, String> {
    let expected = || format!("expected an array of 1 to {MAX_NAMES} strings, each 1 to {HEAD} bytes, got {}", value.got());
    let Data::Array(items) = value else { return Err(expected()) };
    if items.is_empty() || items.len() > MAX_NAMES {
        return Err(expected());
    }
    let prefix = |item: &Data| match item {
        Data::Text(text) if !text.is_empty() && text.len() <= HEAD as usize => Some(text.as_bytes().to_vec()),
        _ => None,
    };
    items.iter().map(prefix).collect::<Option<Vec<_>>>().ok_or_else(expected)
}

/// `value` as a command: an array of strings, the program first, each cut into its placeholders. A
/// program is a name found on `PATH`, or an absolute path.
fn command(value: &Data) -> Result<Vec<Vec<Piece>>, String> {
    let expected = || format!("expected an array of strings, the program then its arguments, got {}", value.got());
    let Data::Array(items) = value else { return Err(expected()) };
    if items.is_empty() || items.len() > MAX_ARGS {
        return Err(format!("expected 1 to {MAX_ARGS} strings, got {}", items.len()));
    }
    let mut run = Vec::new();
    for item in items {
        let Data::Text(arg) = item else { return Err(expected()) };
        if arg.len() > MAX_ARG || arg.contains('\0') {
            return Err(format!("an argument is at most {MAX_ARG} bytes, none of them NUL"));
        }
        run.push(stemless(pieces(arg)?)?);
    }
    match items.first() {
        Some(Data::Text(program)) if program.is_empty() => Err("the program is named first".into()),
        Some(Data::Text(program)) if program.contains('/') && !program.starts_with('/') => {
            Err(format!("{program}: name a program on PATH, or by its absolute path"))
        }
        _ => Ok(run),
    }
}

/// `value` as a command's environment: a table of strings, each value cut into its placeholders.
fn environment(value: &Data) -> Result<Vec<(String, Vec<Piece>)>, String> {
    let expected = || format!("expected a table of strings, as {{ NAME = \"value\" }}, got {}", value.got());
    let Data::Table(table) = value else { return Err(expected()) };
    if table.0.len() > MAX_ARGS {
        return Err(format!("expected at most {MAX_ARGS} variables, got {}", table.0.len()));
    }
    let mut env = Vec::new();
    for item in &table.0 {
        let Data::Text(text) = &item.value else { return Err(expected()) };
        let name = !item.key.is_empty() && item.key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !name || text.len() > MAX_ARG || text.contains('\0') {
            return Err(format!("{}: a variable's name is letters, digits and _, and its value at most {MAX_ARG} bytes, none of them NUL", item.key));
        }
        env.push((item.key.clone(), stemless(pieces(text)?)?));
    }
    Ok(env)
}

/// `pieces`, of `run` or `env`, if `{stem}` is not among them: a file's name may start with `-`, and
/// the program would read it as an option. `output` alone names it.
fn stemless(pieces: Vec<Piece>) -> Result<Vec<Piece>, String> {
    match pieces.contains(&Piece::Stem) {
        true => Err(format!("{{stem}} stands in {OUTPUT} alone: a file's name may start with -, which a program reads as an option")),
        false => Ok(pieces),
    }
}

/// `value` as the file that a command writes its output to, `output`: a string that starts with
/// `{out}`, or with `{outdir}/`, then text without a `/` and `{stem}`. So it names a file in clv's
/// private directory and nowhere else. The string, and its pieces.
fn output(value: &Data) -> Result<(String, Vec<Piece>), String> {
    let Data::Text(text) = value else {
        return Err(format!(
            "expected a string, the file that the command writes, as \"{{out}}.pdf\" or \"{{outdir}}/{{stem}}.pdf\", got {}",
            value.got()
        ));
    };
    if text.len() > MAX_ARG || text.contains('\0') {
        return Err(format!("it is at most {MAX_ARG} bytes, none of them NUL"));
    }
    let pieces = pieces(text)?;
    // What follows `{out}`, or `{outdir}/`, and whether it was the latter.
    let (rest, in_dir): (Vec<Piece>, bool) = match pieces.as_slice() {
        [Piece::Out, rest @ ..] => (rest.to_vec(), false),
        [Piece::OutDir, Piece::Text(after), rest @ ..] if after.starts_with('/') => {
            let after = after.get(1..).unwrap_or_default();
            let first = (!after.is_empty()).then(|| Piece::Text(after.to_owned()));
            (first.into_iter().chain(rest.iter().cloned()).collect(), true)
        }
        _ => return Err(format!("{text:?} starts with {{out}}, or with {{outdir}}/")),
    };
    if rest.iter().any(|piece| matches!(piece, Piece::Text(text) if text.contains('/'))) {
        return Err(format!("{text:?} has a / after its start: it names a file in {{outdir}} itself"));
    }
    if rest.iter().any(|piece| !matches!(piece, Piece::Text(_) | Piece::Stem)) {
        return Err(format!("{text:?} names {{in}}, {{dir}}, or {{out}} or {{outdir}} again: after its start, only text and {{stem}}"));
    }
    let name: Option<String> = rest
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    if in_dir && name.is_some_and(|name| matches!(name.as_str(), "" | "." | "..")) {
        return Err(format!("{text:?} names no file after {{outdir}}/"));
    }
    Ok((text.clone(), pieces))
}

// The presets.

/// The presets' tables, as a config would write them, and as the template has them: each active
/// when its program is on `PATH`, and run only once allowed ([`ALLOW`]). A table's name is there
/// once, so that the template is a config: of the two presets for a format that pandoc reads,
/// pandoc's is written, and Weavon's is made beside it ([`presets`]).
fn presets_written() -> Vec<(&'static str, Table)> {
    let item = |key: &str, value: Data| Item { key: key.to_owned(), line: 0, value };
    let texts = |texts: &[&str]| Data::Array(texts.iter().map(|text| Data::Text((*text).to_owned())).collect());
    let seconds = |seconds: i64| Data::Integer(seconds);
    let mut presets = vec![
        (
            "Graphviz",
            Table(vec![
                item(EXTENSIONS, texts(&["dot", "gv"])),
                item(FENCES, texts(&["dot", "graphviz"])),
                item(RUN, texts(&["dot", "-Tsvg"])),
                item(TIME, seconds(10)),
            ]),
        ),
        (
            "PlantUML",
            Table(vec![
                item(EXTENSIONS, texts(&["puml", "plantuml", "pu"])),
                item(FENCES, texts(&["plantuml", "puml"])),
                item(RUN, texts(&["plantuml", "-tsvg", "-pipe"])),
                item(TIME, seconds(30)),
                // Its `!include` reads no file and no URL; its standard library still works.
                item(ENV, Data::Table(Table(vec![item("PLANTUML_SECURITY_PROFILE", Data::Text("ALLOWLIST".into()))]))),
            ]),
        ),
        (
            "D2",
            Table(vec![
                item(EXTENSIONS, texts(&["d2"])),
                item(FENCES, texts(&["d2"])),
                // Without a bundle, it fetches no icon. An empty target is the root board alone: it
                // refuses to write a diagram of several boards to stdout.
                item(RUN, texts(&["d2", "--bundle=false", "--target=", "{in}", "-"])),
                item(TIME, seconds(10)),
            ]),
        ),
        (
            "Typst",
            Table(vec![
                item(EXTENSIONS, texts(&["typ"])),
                item(RUN, texts(&["typst", "compile", "--root", "{dir}", "--format", "pdf", "{in}", "{out}"])),
                item(TIME, seconds(20)),
            ]),
        ),
        (
            "LilyPond",
            Table(vec![
                item(EXTENSIONS, texts(&["ly"])),
                // Without point and click, no note carries a link to its place in the score's text,
                // which `f` would label and no viewer follows.
                item(RUN, texts(&["lilypond", "--pdf", "-dno-point-and-click", "-o", "{out}", "{in}"])),
                item(OUTPUT, Data::Text("{out}.pdf".into())),
                item(TIME, seconds(120)),
            ]),
        ),
    ];
    presets.extend(read_by(&["pandoc"]));
    presets
}

/// A table for each format that pandoc reads ([`READ`]), which shows it as HTML through `program`:
/// pandoc, or Weavon, which takes pandoc's arguments and behaves as pandoc does with
/// `--compat=pandoc`. The sandbox keeps the program to its input: no other file, and no address.
/// The format is named, since pandoc reads an extension it doesn't know as Markdown.
fn read_by(program: &[&str]) -> Vec<(&'static str, Table)> {
    let item = |key: &str, value: Data| Item { key: key.to_owned(), line: 0, value };
    let texts = |texts: &[&str]| Data::Array(texts.iter().map(|text| Data::Text((*text).to_owned())).collect());
    let table = |(name, extensions, from, more): &Readable| {
        let run = [program, &["--sandbox", "--standalone"][..], more, &["--from", from, "--to", "html", "{in}"][..]].concat();
        (*name, Table(vec![item(EXTENSIONS, texts(extensions)), item(RUN, texts(&run)), item(TIME, Data::Integer(30))]))
    };
    READ.iter().map(table).collect()
}

/// A format that pandoc reads: its name, its extensions, pandoc's name for it, and what its
/// command adds.
type Readable = (&'static str, &'static [&'static str], &'static str, &'static [&'static str]);

/// The formats that pandoc and Weavon show, each through a preset of each program ([`read_by`]).
const READ: [Readable; 8] = [
    ("reStructuredText", &["rst"], "rst", &[]),
    ("LaTeX", &["tex", "latex"], "latex", &[]),
    ("Textile", &["textile"], "textile", &[]),
    ("MediaWiki", &["mediawiki", "wiki"], "mediawiki", &[]),
    // A notebook's plots are its cells' outputs: written into the HTML as `data:` pictures, not
    // named as files that the program never writes.
    ("Jupyter", &["ipynb"], "ipynb", &["--embed-resources"]),
    ("DocBook", &["dbk"], "docbook", &[]),
    ("OPML", &["opml"], "opml", &[]),
    ("AsciiDoc", &["adoc", "asciidoc"], "asciidoc", &[]),
];

/// The presets, read from their tables: each that reads, which is each ([`tests`]). Tectonic's
/// LaTeX, then Weavon's presets, come before pandoc's, which are the last written: with the
/// programs there and allowed, Tectonic shows a LaTeX file, and Weavon the others ([`chosen`]).
/// Those that run one program are allowed together, by that program's name: the reader allows a
/// program, and pandoc is one program for eight formats, as Weavon is. A preset that shares its
/// format's name with another is allowed by its program's name too: `latex` would be one program
/// of three. Any other is allowed by its own name.
fn presets() -> Vec<Converter> {
    let mut written = presets_written();
    let pandocs = written.len().saturating_sub(READ.len());
    let before_pandoc: Vec<(&'static str, Table)> = std::iter::once(tectonic()).chain(read_by(&["weavon", "--compat=pandoc"])).collect();
    written.splice(pandocs..pandocs, before_pandoc);
    let mut presets: Vec<Converter> =
        written.into_iter().filter_map(|(name, keys)| converter(name, &keys).ok()).map(|converter| Converter { preset: true, ..converter }).collect();
    let programs: Vec<&'static str> = presets.iter().map(|preset| preset.program).collect();
    let names: Vec<&'static str> = presets.iter().map(|preset| preset.name).collect();
    for preset in &mut presets {
        let shared = programs.iter().filter(|program| **program == preset.program).count() > 1
            || names.iter().filter(|name| name.eq_ignore_ascii_case(preset.name)).count() > 1;
        if shared {
            preset.approval = preset.program.to_lowercase();
        }
        preset.warning = WARNINGS.iter().find(|(program, _)| *program == preset.program).map(|(_, effect)| *effect);
    }
    presets
}

/// What a file can make a preset's program do, by the program, for those whose files can turn
/// them against the reader: LilyPond runs a score's Scheme, which may run any program, and TeX's
/// `\openout` writes at any path, `--untrusted` or not
/// ([Spec-0025](../../docs/specs/0025-external-tools-without-a-shell.md)). Their cards say it, and
/// `A` allows them for one file alone
/// ([ADR-0058](../../docs/adr/0058-a-preset-that-a-file-can-turn-against-the-reader-is-approved-a-file-at-a-time.md)).
const WARNINGS: [(&str, &str); 2] = [("lilypond", "run any program"), ("tectonic", "write over any file that you can write")];

/// The LaTeX preset that runs Tectonic, which writes the document as a PDF into `{outdir}`, named
/// by its stem. It isn't among [`presets_written`]: a config has one `[tool.LaTeX]`, pandoc's, so
/// the template writes that one alone. `--untrusted` keeps the document from running a program;
/// Tectonic fetches the files it needs from its own bundle's address, and a document names no
/// other.
fn tectonic() -> (&'static str, Table) {
    let item = |key: &str, value: Data| Item { key: key.to_owned(), line: 0, value };
    let texts = |texts: &[&str]| Data::Array(texts.iter().map(|text| Data::Text((*text).to_owned())).collect());
    let keys = vec![
        item(EXTENSIONS, texts(&["tex", "latex"])),
        item(RUN, texts(&["tectonic", "--untrusted", "-o", "{outdir}", "{in}"])),
        item(OUTPUT, Data::Text("{outdir}/{stem}.pdf".into())),
        item(TIME, Data::Integer(120)),
    ];
    ("LaTeX", Table(keys))
}

/// `text`, kept for the rest of the run: the converters are read once, and a format's names are
/// `'static`.
fn leaked(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

/// `names`, kept for the rest of the run.
fn leaked_all(names: Vec<String>) -> &'static [&'static str] {
    Box::leak(names.iter().map(|name| leaked(name)).collect::<Vec<_>>().into_boxed_slice())
}

// What a converter made, kept.

/// What a conversion's input is: a file of its own, by its real path and its stamp, which change
/// when it is written; or bytes read whole (a pipe, an archive's file, a fenced block), by their
/// hash, then the bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Of {
    Disk(PathBuf, Stamp),
    Bytes(u64, Arc<Vec<u8>>),
}

/// A conversion: the converter, by its place among them, the extension it converts by (which names
/// the file `{in}` is, where the input has no path of its own), and its input.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    converter: usize,
    extension: &'static str,
    of: Of,
}

/// The most of what converters made that is kept, in bytes, and in conversions.
const MAX_CACHED_BYTES: usize = 256 << 20;
const MAX_CACHED: usize = 1024;

/// What each conversion came to, kept for the run, so that a relayout, a tile wanted again and a
/// document laid out again run no command: a failure too, which would fail again. A file of its own
/// changed on disk is another input. Those used longest ago are let go of past [`MAX_CACHED_BYTES`]
/// or [`MAX_CACHED`]. A conversion under way is waited for, never run twice at once.
struct Cache {
    kept: Mutex<Kept>,
    done: Condvar,
}

/// What a conversion came to: what the command wrote, or why nothing.
type Made = Result<Arc<Vec<u8>>, String>;

#[derive(Default)]
struct Kept {
    /// Each conversion and what it came to, the most recently used last.
    entries: Vec<(Key, Made)>,
    bytes: usize,
    /// The conversions under way.
    running: Vec<Key>,
}

static CACHE: Cache = Cache { kept: Mutex::new(Kept { entries: Vec::new(), bytes: 0, running: Vec::new() }), done: Condvar::new() };

/// The bytes an entry holds.
fn size(key: &Key, made: &Result<Arc<Vec<u8>>, String>) -> usize {
    let input = match &key.of {
        Of::Disk(..) => 0,
        Of::Bytes(_, bytes) => bytes.len(),
    };
    input.saturating_add(made.as_ref().map_or_else(String::len, |made| made.len()))
}

impl Cache {
    /// Let go of what failed, so that it is run again when it is next asked for.
    fn forget_failures(&self) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let failed: usize = kept.entries.iter().filter(|(_, made)| made.is_err()).map(|(key, made)| size(key, made)).sum();
        kept.entries.retain(|(_, made)| made.is_ok());
        kept.bytes = kept.bytes.saturating_sub(failed);
    }

    /// What `key` came to: kept, or `make` run now, and kept.
    fn made(&self, key: Key, make: impl FnOnce() -> Result<Arc<Vec<u8>>, String>) -> Result<Arc<Vec<u8>>, String> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(at) = kept.entries.iter().position(|(k, _)| *k == key) {
                let entry = kept.entries.remove(at);
                let made = entry.1.clone();
                kept.entries.push(entry);
                return made;
            }
            if !kept.running.contains(&key) {
                break;
            }
            kept = self.done.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
        kept.running.push(key.clone());
        drop(kept);
        // Let go of as running however `make` ends, a panic too, so that nothing waits on it for ever.
        let mut running = Running { cache: self, key: key.clone(), armed: true };
        let made = make();
        // Kept and let go of as running under one lock: one that waits on it, woken, finds it kept.
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.running.retain(|other| *other != key);
        let bytes = size(&key, &made);
        if bytes <= MAX_CACHED_BYTES {
            while !kept.entries.is_empty() && (kept.entries.len() >= MAX_CACHED || kept.bytes.saturating_add(bytes) > MAX_CACHED_BYTES) {
                let (old, old_made) = kept.entries.remove(0);
                kept.bytes = kept.bytes.saturating_sub(size(&old, &old_made));
            }
            kept.bytes = kept.bytes.saturating_add(bytes);
            kept.entries.push((key, made.clone()));
        }
        // Let go of here, so the guard must not: by its drop, another thread's run of the same
        // conversion, begun since, could be listed, and taken off in its place.
        running.armed = false;
        drop(kept);
        drop(running);
        made
    }
}

/// A conversion under way, let go of as such when dropped while `armed` (where `make` panicked),
/// and those waiting on it woken however it ends.
struct Running<'a> {
    cache: &'a Cache,
    key: Key,
    armed: bool,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut kept = self.cache.kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.running.retain(|key| *key != self.key);
        }
        self.cache.done.notify_all();
    }
}

/// `bytes`' hash, to find an input by.
fn hashed(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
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
        run(Job { env: &[], argv: &argv, dir: &std::env::temp_dir(), private: None, stdin, out: None, time, most })
    }

    /// The processes whose command line holds `marker`, as `ps` lists them.
    fn running(marker: &str) -> Vec<String> {
        let ps = Command::new("ps").args(["-axo", "pid=,command="]).output().unwrap();
        String::from_utf8_lossy(&ps.stdout).lines().filter(|line| line.contains(marker)).map(str::to_owned).collect()
    }

    #[test]
    fn a_placeholder_stands_anywhere_in_an_argument_and_two_braces_are_one() {
        let places = Places { input: "/a/b.dot", dir: "/a", out: "/t/out", outdir: "/t", stem: "b" };
        let made = |arg: &str| pieces(arg).map(|pieces| filled(&pieces, &places));
        assert_eq!(made("-Tsvg").as_deref(), Ok("-Tsvg"));
        assert_eq!(made("{in}").as_deref(), Ok("/a/b.dot"));
        assert_eq!(made("-Dplantuml.include.path={dir}").as_deref(), Ok("-Dplantuml.include.path=/a"));
        assert_eq!(made("{in}:{out}").as_deref(), Ok("/a/b.dot:/t/out"));
        assert_eq!(made("{{in}").as_deref(), Ok("{in}"), "two braces write one");
        assert_eq!(made("a}b{{").as_deref(), Ok("a}b{"));
        assert_eq!(made("").as_deref(), Ok(""));
        assert_eq!(pieces("{out}"), Ok(vec![Piece::Out]));
        // `{outdir}` is not `{out}` and `dir}`; `{stem}` is the name without its extension.
        assert_eq!(pieces("{outdir}/{stem}.pdf"), Ok(vec![Piece::OutDir, Piece::Text("/".into()), Piece::Stem, Piece::Text(".pdf".into())]));
        assert_eq!(made("-o{outdir}").as_deref(), Ok("-o/t"));
        assert_eq!(made("{out}.pdf {outdir}/{stem}.pdf").as_deref(), Ok("/t/out.pdf /t/b.pdf"));
        for wrong in ["{", "{input}", "a{b", "{In}", "{in", "{outdi}", "{Stem}", "{stem"] {
            assert!(pieces(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_command_writes_what_it_is_fed_and_its_output_is_read() {
        assert_eq!(ran(&["cat"], Feed::Null, Duration::from_secs(10), MAX_OUTPUT), Ok(Vec::new()), "stdin is null");
        // Fed a file of its own, from its start; and run from its directory.
        let dir = Private::new().unwrap();
        std::fs::write(dir.path().join("in"), b"from a file").unwrap();
        let argv = argv(&["sh", "-c", "cat; ls"]);
        let file = Feed::File(dir.path().join("in"));
        let job =
            Job { env: &[], argv: &argv, dir: dir.path(), private: None, stdin: file, out: None, time: Duration::from_secs(10), most: MAX_OUTPUT };
        assert_eq!(run(job), Ok(b"from a filein\n".to_vec()));
    }

    #[test]
    fn a_commands_out_is_read_once_it_has_exited() {
        let dir = Private::new().unwrap();
        let out = dir.path().join("out");
        let printed = argv(&["sh", "-c", "printf drawn > \"$0\"", out.to_str().unwrap()]);
        let job = Job {
            env: &[],
            argv: &printed,
            dir: dir.path(),
            private: None,
            stdin: Feed::Null,
            out: Some(Out { path: &out, named: "{out}" }),
            time: Duration::from_secs(10),
            most: MAX_OUTPUT,
        };
        assert_eq!(run(job), Ok(b"drawn".to_vec()));
        let truth = argv(&["true"]);
        let none = dir.path().join("none");
        let job = Job {
            env: &[],
            argv: &truth,
            dir: dir.path(),
            private: None,
            stdin: Feed::Null,
            out: Some(Out { path: &none, named: "{out}" }),
            time: Duration::from_secs(10),
            most: 10,
        };
        assert_eq!(run(job), Err(Failure::Broken("it wrote nothing to {out}".into())));
    }

    /// `{stem}` is the name of `{in}`'s file without its last extension, as the programs name what
    /// they write. A name with a leading dot and no other is its own.
    #[test]
    fn stem_is_the_name_without_its_last_extension() {
        let names = [("/a/a.b.tex", "a.b"), ("/a/notes", "notes"), ("/a/.hidden", ".hidden"), ("/t/in.1.gz", "in.1"), ("/a/-x.ly", "-x")];
        for (input, name) in names {
            assert_eq!(stem(input), name, "{input}");
        }
        assert_eq!((stem("/a/..."), stem("/a/..x")), ("..", "."), "names that `output` can't name a file by");
    }

    /// `output` is read once the command has exited: a file in clv's private directory, which it
    /// names by `{out}`, or by `{stem}` of a file on disk or of one written for `{in}`. A name
    /// that is no file's, and a file the command left unwritten, are said with `output` as the
    /// table writes it.
    #[test]
    fn output_is_read_from_the_private_directory_by_the_stem() {
        let made = |run: &[&str], output: &str| {
            let keys = table(&[("extensions", 3, texts(&["tex", "1.gz"])), ("run", 4, texts(run)), ("output", 5, Data::Text(output.into()))]);
            converter("T", &keys).unwrap()
        };
        let dir = Private::new().unwrap();
        let on_disk = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let real = std::fs::canonicalize(&path).unwrap();
            let stamp = Stamp::of(&real).unwrap();
            Of::Disk(real, stamp)
        };
        // Tectonic's way: a file in `{outdir}` named by the input's stem.
        let copied = made(&["sh", "-c", "cp \"$0\" \"$1/$(basename \"$0\" .tex).pdf\"", "{in}", "{outdir}"], "{outdir}/{stem}.pdf");
        assert_eq!(super::ran(&copied, "tex", &on_disk("a.b.tex", b"set")).unwrap().as_slice(), b"set");
        // LilyPond's: `{out}`, and an extension that it adds.
        let added = made(&["sh", "-c", "printf drawn > \"$0.pdf\"", "{out}"], "{out}.pdf");
        assert_eq!(super::ran(&added, "tex", &on_disk("b.tex", b"")).unwrap().as_slice(), b"drawn");
        // A file with no path of its own is written as `in.` and its extension, so its stem is `in.1`.
        // It is written beside `{outdir}`, not in it: a command that writes nothing never has it
        // read, and every name in `{outdir}` is the output's, `{outdir}/in` too.
        let held = Of::Bytes(hashed(b"held"), Arc::new(b"held".to_vec()));
        let named = made(&["sh", "-c", "cp \"$0\" \"$1/in.1.x\"", "{in}", "{outdir}"], "{outdir}/{stem}.x");
        assert_eq!(super::ran(&named, "1.gz", &held).unwrap().as_slice(), b"held");
        let stemmed = made(&["sh", "-c", "cp \"$0\" \"$1/in\"", "{in}", "{outdir}"], "{outdir}/{stem}");
        assert_eq!(super::ran(&stemmed, "tex", &held).unwrap().as_slice(), b"held");
        let unwritten = made(&["true", "{outdir}"], "{outdir}/{stem}.gz");
        assert_eq!(super::ran(&unwritten, "1.gz", &held), Err("true couldn't be run (it wrote nothing to {outdir}/{stem}.gz)".into()));
        // The stem of `...` is `..`, which names no file.
        let bare = made(&["true", "{outdir}"], "{outdir}/{stem}");
        assert_eq!(super::ran(&bare, "tex", &on_disk("...", b"")), Err("output = \"{outdir}/{stem}\" names no file for it".into()));
        let nothing = made(&["true", "{out}"], "{out}.pdf");
        assert_eq!(super::ran(&nothing, "tex", &on_disk("c.tex", b"")), Err("true couldn't be run (it wrote nothing to {out}.pdf)".into()));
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
        assert!(running("sleep 4714").is_empty(), "{:?}", running("sleep 4714"));
    }

    /// A command that ends is done with: what it left running in its group is killed then, whether
    /// it holds its stdout or writes to `{out}`, so nothing goes on past it.
    #[test]
    fn a_command_that_ends_takes_its_group_with_it() {
        let time = Duration::from_secs(10);
        let started = Instant::now();
        let early = ran(&["sh", "-c", "sleep 4714 & echo early"], Feed::Null, time, MAX_OUTPUT);
        assert_eq!(early, Ok(b"early\n".to_vec()), "the stdout it left open closes with its group");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(running("sleep 4714").is_empty(), "{:?}", running("sleep 4714"));
        let dir = Private::new().unwrap();
        let out = dir.path().join("out");
        let argv = argv(&["sh", "-c", "printf '<svg/>' > \"$1\"; sleep 4715 > /dev/null 2>&1 &", "sh", out.to_str().unwrap()]);
        let job = Job {
            env: &[],
            argv: &argv,
            dir: dir.path(),
            private: None,
            stdin: Feed::Null,
            out: Some(Out { path: &out, named: "{out}" }),
            time,
            most: MAX_OUTPUT,
        };
        assert_eq!(run(job), Ok(b"<svg/>".to_vec()));
        assert!(running("sleep 4715").is_empty(), "{:?}", running("sleep 4715"));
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
        let job = Job {
            env: &[],
            argv: &argv,
            dir: dir.path(),
            private: None,
            stdin: Feed::Null,
            out: Some(Out { path: &out, named: "{out}" }),
            time: Duration::from_secs(20),
            most: 1 << 20,
        };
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

    /// A config's table of `text`, as the viewer hands it on: each key on its line.
    fn table(items: &[(&str, usize, Data)]) -> Table {
        Table(items.iter().map(|(key, line, value)| Item { key: (*key).to_owned(), line: *line, value: value.clone() }).collect())
    }

    fn texts(words: &[&str]) -> Data {
        Data::Array(words.iter().map(|word| Data::Text((*word).to_owned())).collect())
    }

    /// A converter's table is read with its keys, its extensions and fences in lowercase; what is
    /// wrong is said with the line of the key, or of the table where a key is missing.
    #[test]
    fn a_converters_table_is_read_and_its_mistakes_said_with_their_lines() {
        let graph = |keys: Vec<(&str, usize, Data)>| table(&[("Graph", 2, Data::Table(table(&keys)))]);
        let good = vec![
            ("extensions", 3, texts(&["dot", "GV"])),
            ("starts-with", 4, texts(&["digraph", "strict digraph"])),
            ("run", 5, texts(&["dot", "-Tsvg", "{in}"])),
            ("fences", 6, texts(&["Dot"])),
            ("time", 7, Data::Integer(30)),
        ];
        let converters = read(&graph(good.clone())).unwrap();
        let [converter] = converters.as_slice() else { panic!("{}", converters.len()) };
        assert_eq!((converter.name, converter.format.extensions, converter.format.fences), ("Graph", &["dot", "gv"][..], &["dot"][..]));
        assert_eq!((converter.program, converter.time), ("dot", Duration::from_secs(30)));
        assert_eq!(converter.starts_with, [b"digraph".to_vec(), b"strict digraph".to_vec()]);
        assert!(converter.takes(&Piece::In) && !converter.takes(&Piece::Out));
        assert_eq!(converter.converts("a/b.GV", b"digraph {}"), Some("gv"));
        assert_eq!(converter.converts("a/b.dot", b"strict digraph {}"), Some("dot"), "one of the prefixes");
        assert_eq!((converter.converts("a/b.gv", b"graph {}"), converter.converts("b.dott", b"digraph")), (None, None));
        let wrong = |change: (&str, usize, Data)| {
            let mut keys: Vec<_> = good.iter().filter(|(key, _, _)| *key != change.0).cloned().collect();
            keys.push(change);
            read(&graph(keys)).err()
        };
        let said = |line: usize, why: &str| Some((line, format!("tool.Graph: {why}")));
        assert_eq!(
            wrong(("extensions", 9, texts(&[".dot"]))),
            said(9, "extensions: \".dot\" is not an extension: words of ASCII letters, digits, -, _ or + between dots, without a leading dot")
        );
        // Past ASCII, matched in no case: `é.gz` would miss `page.É.gz`.
        for not in ["1..gz", "gz.", "1/gz", ".", "é.gz", "Ω"] {
            assert_eq!(wrong(("extensions", 9, texts(&[not]))).map(|(line, _)| line), Some(9), "{not}");
        }
        assert_eq!(
            wrong(("fences", 9, texts(&["a.b"]))),
            said(9, "fences: \"a.b\" is not a fence's language: a word of ASCII letters, digits, -, _ or +, without a dot")
        );
        assert_eq!(wrong(("fences", 9, texts(&["grafo-é"]))).map(|(line, _)| line), Some(9));
        assert_eq!(wrong(("extensions", 9, texts(&[]))), said(9, "extensions: expected 1 to 64 of them, got 0"));
        assert_eq!(wrong(("extensions", 9, Data::Text("dot".into()))).map(|(line, _)| line), Some(9));
        assert_eq!(wrong(("run", 9, texts(&["{in}"]))), said(9, "run: its first is the program, without a placeholder").map(|(_, why)| (2, why)));
        assert_eq!(wrong(("run", 9, texts(&["bin/dot"]))), said(9, "run: bin/dot: name a program on PATH, or by its absolute path"));
        assert_eq!(wrong(("run", 9, texts(&["dot", "{input}"]))).map(|(line, _)| line), Some(9));
        assert_eq!(wrong(("time", 9, Data::Integer(0))), said(9, "time: expected the seconds the command may take, 1 to 3600, got 0"));
        assert_eq!(wrong(("time", 9, Data::Other("1.5".into()))).map(|(line, _)| line), Some(9));
        // `starts-with` is an array: a string is refused, as an empty one in it, or none.
        let prefixes = "starts-with: expected an array of 1 to 64 strings, each 1 to 1024 bytes, got";
        assert_eq!(wrong(("starts-with", 9, Data::Text("digraph".into()))), said(9, &format!("{prefixes} \"digraph\"")));
        assert_eq!(wrong(("starts-with", 9, texts(&["digraph", ""]))).map(|(line, _)| line), Some(9));
        assert_eq!(wrong(("starts-with", 9, texts(&[]))).map(|(line, _)| line), Some(9));
        assert_eq!(
            wrong(("shell", 9, Data::Boolean(true))),
            Some((9, "tool.Graph: shell is no key of an external tool's (they are extensions, starts-with, run, fences, time, env, output)".into()))
        );
        // `{stem}` stands in `output` alone.
        let stem = "{stem} stands in output alone: a file's name may start with -, which a program reads as an option";
        assert_eq!(wrong(("run", 9, texts(&["dot", "{stem}.gv"]))), said(9, &format!("run: {stem}")));
        let env = Data::Table(table(&[("NAME", 10, Data::Text("{stem}".into()))]));
        assert_eq!(wrong(("env", 9, env)), said(9, &format!("env: {stem}")));
        // `output` names one file in clv's private directory, and the command is told where.
        let output = |output: Data, run: &[&str]| {
            let mut keys: Vec<_> = good.iter().filter(|(key, _, _)| *key != "run").cloned().collect();
            keys.extend([("run", 5, texts(run)), ("output", 9, output)]);
            read(&graph(keys))
        };
        let lilypond = ["lilypond", "-o", "{out}", "{in}"];
        for good in ["{out}.pdf", "{out}", "{outdir}/{stem}.pdf", "{outdir}/a.pdf", "{out}-{stem}.{{x}"] {
            let read = output(Data::Text(good.into()), &lilypond).unwrap();
            assert_eq!(read.first().and_then(|converter| converter.output.as_ref()).map(|(text, _)| text.as_str()), Some(good));
        }
        let tectonic = ["tectonic", "-o", "{outdir}", "{in}"];
        assert!(output(Data::Text("{outdir}/{stem}.pdf".into()), &tectonic).is_ok());
        let in_env = |output: &str| {
            let mut keys = good.to_vec();
            keys.extend([("env", 6, Data::Table(table(&[("TO", 6, Data::Text("{outdir}".into()))]))), ("output", 9, Data::Text(output.into()))]);
            read(&graph(keys))
        };
        assert!(in_env("{outdir}/x.svg").is_ok(), "named in env alone");
        let wrong = |text: &str| output(Data::Text(text.into()), &lilypond).err();
        let starts = |text: &str| said(9, &format!("output: {text:?} starts with {{out}}, or with {{outdir}}/"));
        for text in ["{in}.pdf", "/tmp/a.pdf", "a.pdf", "{outdir}", "{outdir}{stem}.pdf", "{dir}/a.pdf", "{stem}.pdf", ""] {
            assert_eq!(wrong(text), starts(text), "{text}");
        }
        for text in ["{outdir}/a/b.pdf", "{out}/a", "{outdir}/{stem}/a", "{outdir}//a"] {
            assert_eq!(wrong(text), said(9, &format!("output: {text:?} has a / after its start: it names a file in {{outdir}} itself")), "{text}");
        }
        let again = |text: &str| {
            said(9, &format!("output: {text:?} names {{in}}, {{dir}}, or {{out}} or {{outdir}} again: after its start, only text and {{stem}}"))
        };
        for text in ["{outdir}/{in}", "{out}{out}", "{out}.{dir}", "{outdir}/{outdir}"] {
            assert_eq!(wrong(text), again(text), "{text}");
        }
        for text in ["{outdir}/", "{outdir}/.", "{outdir}/.."] {
            assert_eq!(wrong(text), said(9, &format!("output: {text:?} names no file after {{outdir}}/")), "{text}");
        }
        assert_eq!(wrong("{out}.{ext}").map(|(line, _)| line), Some(9), "a placeholder that is none");
        assert_eq!(wrong("{out}\0").map(|(line, _)| line), Some(9));
        assert_eq!(wrong(&format!("{{out}}{}", "a".repeat(4096))), said(9, "output: it is at most 4096 bytes, none of them NUL"));
        assert_eq!(
            output(texts(&["{out}.pdf"]), &lilypond).err(),
            said(9, "output: expected a string, the file that the command writes, as \"{out}.pdf\" or \"{outdir}/{stem}.pdf\", got an array")
        );
        assert_eq!(
            output(Data::Text("{out}.pdf".into()), &["lilypond", "{in}"]).err(),
            said(9, "output: neither run nor env names {out} or {outdir}, so the command can't know where to write it")
        );
        let missing: Vec<_> = good.iter().filter(|(key, _, _)| *key != "run").cloned().collect();
        assert!(read(&graph(missing)).is_err_and(|(line, why)| line == 2 && why.starts_with("tool.Graph: run is missing")));
        // A converter is a table, and a name once, in any case.
        assert!(read(&table(&[("Graph", 2, Data::Integer(1))])).is_err_and(|(line, _)| line == 2));
        let twice = table(&[("Graph", 2, Data::Table(table(&good))), ("graph", 8, Data::Table(table(&good)))]);
        assert_eq!(read(&twice).err(), Some((8, "tool.graph: another external tool has this name".into())));
        assert!(read(&Table::default()).unwrap().is_empty());
    }

    /// A conversion is run once and kept: asked again, or asked meanwhile from another thread, it
    /// is what the first run made; a failure too. Those used longest ago go past the most kept.
    #[test]
    fn a_conversion_is_kept_and_never_run_twice_at_once() {
        let cache = Cache { kept: Mutex::new(Kept::default()), done: Condvar::new() };
        let runs = std::sync::atomic::AtomicUsize::new(0);
        let key = |n: u8| Key { converter: 0, extension: "sk", of: Of::Bytes(hashed(&[n]), Arc::new(vec![n])) };
        let slow = || {
            runs.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(200));
            Ok(Arc::new(b"made".to_vec()))
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(|| cache.made(key(1), slow));
            std::thread::sleep(Duration::from_millis(50));
            let second = scope.spawn(|| cache.made(key(1), || Ok(Arc::new(b"again".to_vec()))));
            assert_eq!(first.join().unwrap().unwrap().as_slice(), b"made");
            assert_eq!(second.join().unwrap().unwrap().as_slice(), b"made", "waited for the first");
        });
        assert_eq!(cache.made(key(1), || Err("run".into())).unwrap().as_slice(), b"made");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(cache.made(key(2), || Err("bad".into())), Err("bad".into()));
        assert_eq!(cache.made(key(2), || Ok(Arc::new(Vec::new()))), Err("bad".into()), "a failure kept");
        // Another input, or another converter, is another conversion.
        let other = Key { converter: 1, ..key(1) };
        assert_eq!(cache.made(other, || Ok(Arc::new(b"other".to_vec()))).unwrap().as_slice(), b"other");
        // A panic leaves nothing waiting on it.
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cache.made(key(3), || panic!("broken"))));
        assert!(panicked.is_err());
        assert_eq!(cache.made(key(3), || Ok(Arc::new(b"after".to_vec()))).unwrap().as_slice(), b"after");
        let kept = cache.kept.lock().unwrap();
        assert!(kept.running.is_empty() && kept.entries.len() == 4, "{}", kept.entries.len());
    }

    /// An extension may have parts (`1.gz`). A name matches one when it ends with a dot and the
    /// extension, with something before the dot, in any case; the longest of a converter's that
    /// match is the one it converts by. Of two converters, the one whose extension matches more of
    /// the name wins, and the first of two that match as much; a name alone serves a fenced block.
    #[test]
    fn the_longest_extension_matched_wins() {
        let made = |name: &str, extensions: &[&str]| {
            let keys = table(&[("extensions", 3, texts(extensions)), ("run", 4, texts(&["cat"]))]);
            converter(name, &keys).unwrap()
        };
        let man = made("man", &["1", "1.gz"]);
        assert_eq!(man.format.extensions, ["1", "1.gz"]);
        assert_eq!(man.format.names, ["1", "gz"], "the desktop goes by the last part");
        for (path, by) in [("/m/ls.1.gz", Some("1.gz")), ("ls.1.GZ", Some("1.gz")), ("/m/ls.1", Some("1")), ("/m.1.gz/x", None)] {
            assert_eq!(man.converts(path, b"x"), by, "{path}");
        }
        for not in ["/m/.1.gz", "/m/1.gz", "/m/ls.gz", "/m/ls.11", "/m/ls1", "/m/ls.1.gz.x", "/m/é.1.gź"] {
            assert_eq!(man.converts(not, b"x"), None, "{not}");
        }
        assert_eq!(man.converts("/m/.1", b"x"), None, "a dot at the start is no extension's");
        assert_eq!(made("pages", &["gz", "1.gz"]).converts("ls.1.gz", b"x"), Some("1.gz"), "its own longest");
        let all = [made("gzip", &["gz"]), made("man", &["1.gz"]), made("again", &["2.gz", "1.gz"])];
        let picked = |path: &str| chosen(&all, None, |converter| converter.converts(path, b"x")).map(|(at, _, by)| (at, by));
        assert_eq!(picked("ls.1.gz"), Some((1, "1.gz")), "longer, though later");
        assert_eq!(picked("ls.2.gz"), Some((2, "2.gz")));
        assert_eq!(picked("ls.gz"), Some((0, "gz")));
        assert_eq!(picked("ls.txt"), None);
    }

    /// What a command leaves at `{out}`, or at `output`, is read only if it is a regular file: a
    /// FIFO, a link to one and a link to a file are refused at once, never waited on.
    #[test]
    fn out_is_read_only_as_a_regular_file() {
        let dir = Private::new().unwrap();
        let out = dir.path().join("out");
        let scripts = ["mkfifo \"$1\"", "mkfifo \"$1.fifo\" && ln -s \"$1.fifo\" \"$1\"", "echo '<svg/>' > \"$1.file\" && ln -s \"$1.file\" \"$1\""];
        // An `output` too, named in the message as the table writes it.
        for (script, named) in scripts.into_iter().map(|script| (script, "{out}")).chain([("mkfifo \"$1\"", "{outdir}/{stem}.pdf")]) {
            let _ = std::fs::remove_file(&out);
            let (argv, out_path) = (argv(&["sh", "-c", script, "sh", out.to_str().unwrap()]), out.clone());
            let (dir_path, (give, take)) = (dir.path().to_path_buf(), std::sync::mpsc::channel());
            std::thread::spawn(move || {
                let job = Job {
                    env: &[],
                    argv: &argv,
                    dir: &dir_path,
                    private: None,
                    stdin: Feed::Null,
                    out: Some(Out { path: &out_path, named }),
                    time: Duration::from_secs(10),
                    most: MAX_OUTPUT,
                };
                let _ = give.send(run(job));
            });
            let ran = take.recv_timeout(Duration::from_secs(5)).expect("never waits on what is at {out}");
            assert_eq!(ran, Err(Failure::Broken(format!("what it left at {named} is no regular file"))), "{script}");
            for left in ["", ".fifo", ".file"] {
                let _ = std::fs::remove_file(format!("{}{left}", out.display()));
            }
        }
    }

    /// Those waiting on a conversion find it kept once they wake: it is kept and let go of as running
    /// under one lock, so none of them runs it again. Many waiters, many times, for the race.
    #[test]
    fn those_waiting_on_a_conversion_find_it_kept() {
        let cache = Cache { kept: Mutex::new(Kept::default()), done: Condvar::new() };
        let runs = std::sync::atomic::AtomicUsize::new(0);
        for n in 0..200u8 {
            let key = || Key { converter: 0, extension: "sk", of: Of::Bytes(hashed(&[n]), Arc::new(vec![n])) };
            let make = || {
                runs.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
                Ok(Arc::new(vec![n]))
            };
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| cache.made(key(), make));
                }
            });
        }
        assert_eq!(runs.load(Ordering::SeqCst), 200);
    }

    /// A conversion runs once at a time, even when its output is too large to keep: the run that
    /// ends lets go of its mark only once, so it never takes off the mark of a run begun since.
    #[test]
    fn a_conversion_too_large_to_keep_still_runs_once_at_a_time() {
        let cache = Cache { kept: Mutex::new(Kept::default()), done: Condvar::new() };
        // Too large to keep, its pages never touched: each call runs it again.
        let input = Arc::new(vec![0u8; MAX_CACHED_BYTES + 1]);
        let key = || Key { converter: 0, extension: "sk", of: Of::Bytes(7, input.clone()) };
        let (now, most) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
        let make = || {
            most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_micros(50));
            now.fetch_sub(1, Ordering::SeqCst);
            Ok(Arc::new(Vec::new()))
        };
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| (0..400).for_each(|_| drop(cache.made(key(), make))));
            }
        });
        assert_eq!(most.load(Ordering::SeqCst), 1, "runs of one conversion at once");
    }

    /// As clv exits, what a list holds is stopped: its commands killed, its directories removed.
    /// From then on it starts no command and makes no directory, which nothing would stop.
    #[test]
    fn once_stopped_nothing_is_started_or_made() {
        let active: &'static Mutex<Active> = Box::leak(Box::new(Mutex::new(Active { groups: Vec::new(), dirs: Vec::new(), stopped: false })));
        let dir = Private::listed_in(active).unwrap();
        let (mut child, _group) = Group::spawned(Command::new("sleep").arg("1000044"), std::io::pipe().unwrap().1, None, active).unwrap();
        stop_all(active);
        assert!(!dir.path().exists());
        assert!(!child.wait().unwrap().success(), "killed");
        let sleeping = || {
            let ps = Command::new("ps").args(["-axo", "command="]).output().unwrap();
            String::from_utf8_lossy(&ps.stdout).lines().filter(|line| line.starts_with("sleep 1000045")).count()
        };
        assert!(Private::listed_in(active).is_err(), "no directory made");
        // Killed if it started, so that it can't hold the tests' output open.
        if let Ok((mut started, _)) = Group::spawned(Command::new("sleep").arg("1000045"), std::io::pipe().unwrap().1, None, active) {
            let _ = started.kill();
            let _ = started.wait();
            panic!("no command started");
        }
        assert_eq!(sleeping(), 0);
    }

    /// A card whose program's name holds characters that XML forbids still opens, as a page and as
    /// a tile: they are left out of its SVG.
    #[cfg(feature = "svg")]
    #[test]
    fn a_card_opens_whatever_its_program_is_named() {
        let name = "missing\u{FFFF}\u{FFFE}\u{1}";
        let notice = || Notice {
            title: vec![code(name), words(" is not installed")],
            paragraphs: vec![vec![words("by running "), code(name)]],
            tile: vec![code(name), words(" not installed")],
            line: String::new(),
        };
        let room = Room { cols: 80, rows: 24, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None };
        let options = OwnedOptions::default();
        let presets = presets();
        let Some(graphviz) = presets.first() else { panic!("Graphviz") };
        for how in [Open::At(room), Open::Tile(room), Open::Whole] {
            if let Err(why) = carded("a.dot", graphviz, notice(), None, &options.parsed(), how) {
                panic!("{why}");
            }
        }
    }

    /// A card that asks for nothing turns into one that says why its file didn't open, the file's
    /// path left out, and what the program said as code; one that asks for what isn't allowed yet
    /// goes on asking.
    #[cfg(feature = "svg")]
    #[test]
    fn a_card_says_why_its_file_did_not_open_unless_it_still_asks() {
        let room = Room { cols: 80, rows: 24, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None };
        let options = OwnedOptions::default();
        let presets = presets();
        let Some(graphviz) = presets.first() else { panic!("Graphviz") };
        let shown = |given: Option<bool>| {
            let consent = given.map(|given| Consent { given: Arc::new(move || given), ..graphviz.consent(None, None) });
            match carded("a.dot", graphviz, graphviz.unapproved(true), consent, &options.parsed(), Open::At(room)) {
                Ok(Opened::Pages(source)) => source,
                _ => panic!("no card"),
            }
        };
        assert!(shown(Some(false)).unopened(room).is_none(), "it still asks");
        for given in [None, Some(true)] {
            let Some(unopened) = shown(given).unopened(room) else { panic!("no card for {given:?}") };
            let failed = unopened("a.dot: dot failed: syntax error in line 1").unwrap();
            assert!(failed.consent().is_none());
            assert_eq!(failed.stands_in().as_deref(), Some("dot failed: syntax error in line 1"));
        }
    }

    /// The cards and their lines name the program in straight double quotes, `"dot"`: as code on a
    /// card, escaped for SVG, and as they are in a line. The card says what `A` allows, and the
    /// card for a program not installed says to press `"r"`.
    #[test]
    fn the_cards_quote_the_program_and_the_key() {
        let presets = presets();
        let Some(graphviz) = presets.first() else { panic!("Graphviz") };
        let svg = |notice: &Notice| String::from_utf8(card::page(&notice.title, &notice.paragraphs)).unwrap();
        let asks = svg(&graphviz.unapproved(true));
        for said in [
            "&quot;dot&quot;</tspan> is not approved yet",
            "running the <tspan",
            "Press &quot;A&quot; to allow clv to use the",
            "&quot;dot&quot;</tspan> command to show it.",
        ] {
            assert!(asks.contains(said), "{said}: {asks}");
        }
        assert!(graphviz.unapproved(true).line.starts_with("\"dot\" is not approved yet. It shows Graphviz files"));
        let missing = svg(&graphviz.uninstalled());
        assert!(missing.contains("Install it, then press &quot;r&quot; to open the file again."), "{missing}");
        assert_eq!(graphviz.not_run(), "Graphviz not run: \"dot\" is not installed");
        assert_eq!(graphviz.consent(None, None).subject, "\"dot\"");
    }

    /// A preset with a warning is approved for one file at a time: its consent allows that file's
    /// place alone, and says so to the viewer, which keeps none of it. Its card says the warning.
    /// A file with no place, from a pipe, gets a card that asks for nothing and names the option.
    #[test]
    fn a_preset_with_a_warning_is_approved_for_one_file() {
        let presets = presets();
        let Some(lilypond) = presets.iter().find(|preset| preset.name == "LilyPond") else { panic!("LilyPond") };
        let (score, other) = ("/scores/approved-for-one-file.ly", "/scores/another.ly");
        assert!(!lilypond.allowed(Some(score)) && !lilypond.allowed(None));
        let consent = lilypond.consent(None, Some(score));
        assert!(consent.once && !(consent.given)());
        assert_eq!((consent.name.as_str(), consent.value.as_str(), consent.option), ("LilyPond", "lilypond", "--approve-tools"));
        (consent.allow)();
        assert!((consent.given)() && lilypond.allowed(Some(score)));
        assert!(!lilypond.allowed(Some(other)) && !lilypond.allowed(None), "that file alone");
        assert!(!allowed("lilypond"), "not the program");
        assert!(lilypond.ready(Some(score)).1, "ready for that file");
        // Without a place, its consent is the program's, as any preset's; and a preset without a
        // warning is never approved for one file.
        assert!(!lilypond.consent(None, None).once);
        let Some(graphviz) = presets.first() else { panic!("Graphviz") };
        assert!(!graphviz.consent(None, Some("/g.dot")).once);
        let svg = |notice: &Notice| String::from_utf8(card::page(&notice.title, &notice.paragraphs)).unwrap();
        let asks = svg(&lilypond.unapproved(true));
        // Its lines, as the card wraps them.
        for said in [
            "A LilyPond file can make",
            "run any program. Approve it",
            "only for a file that you trust.",
            "command for this",
            "file alone.",
            "every LilyPond file",
            "[&quot;lilypond&quot;]</tspan> in your config.",
        ] {
            assert!(asks.contains(said), "{said}: {asks}");
        }
        assert!(!asks.contains("remembers"), "{asks}");
        let piped = svg(&lilypond.unapproved(false));
        assert!(piped.contains("To run it, give") && piped.contains("--approve-tools lilypond") && !piped.contains("Press"), "{piped}");
        assert_eq!(
            lilypond.unapproved(false).line,
            "\"lilypond\" is not approved yet. A LilyPond file can make \"lilypond\" run any program: give --approve-tools lilypond to run it."
        );
    }

    /// The presets that run pandoc are allowed together, by the program's name. A card names its
    /// own format, and the one name that allows all eight. Tectonic's shares a format's name with
    /// two others, so it is allowed by its program's name too. Every other preset keeps its own.
    #[test]
    fn the_presets_of_one_program_are_allowed_by_its_name() {
        let presets = presets();
        for preset in &presets {
            let by_program = ["pandoc", "weavon", "tectonic"].contains(&preset.program);
            let wanted = if by_program { preset.program.to_owned() } else { preset.name.to_lowercase() };
            assert_eq!(preset.key(), wanted, "{}", preset.name);
            assert_eq!(preset.id(), format!("{} by {}", preset.name.to_lowercase(), preset.program));
        }
        // No two presets are one: a format's name is Weavon's preset's and pandoc's.
        let ids: std::collections::HashSet<String> = presets.iter().map(Converter::id).collect();
        assert_eq!(ids.len(), presets.len());
        for program in ["pandoc", "weavon"] {
            assert_eq!(presets.iter().filter(|preset| preset.key() == program).count(), 8, "{program}");
        }
        let of = |program: &str| presets.iter().find(|preset| preset.name == "LaTeX" && preset.program == program);
        let (Some(latex), Some(weavon)) = (of("pandoc"), of("weavon")) else { panic!("LaTeX") };
        assert_eq!(
            weavon.unapproved(true).line,
            "\"weavon\" is not approved yet. It shows LaTeX files: give --approve-tools weavon, or press A in the pager."
        );
        assert_eq!(weavon.not_run(), "LaTeX not run: \"weavon\" is not installed");
        let asks = latex.unapproved(true);
        assert_eq!(asks.line, "\"pandoc\" is not approved yet. It shows LaTeX files: give --approve-tools pandoc, or press A in the pager.");
        let svg = String::from_utf8(card::page(&asks.title, &asks.paragraphs)).unwrap();
        for said in ["This is a LaTeX file.", "approve-tools = [&quot;pandoc&quot;]", "&quot;pandoc&quot;</tspan> is not approved yet"] {
            assert!(svg.contains(said), "{said}: {svg}");
        }
        let consent = latex.consent(None, None);
        assert_eq!((consent.name.as_str(), consent.value.as_str(), consent.subject.as_str()), ("pandoc", "pandoc", "\"pandoc\""));
        let Some(tectonic) = of("tectonic") else { panic!("Tectonic's LaTeX") };
        let consent = tectonic.consent(None, Some("/a.tex"));
        assert_eq!((consent.name.as_str(), consent.value.as_str(), consent.once), ("tectonic", "tectonic", true));
        assert_eq!(
            tectonic.unapproved(true).line,
            "\"tectonic\" is not approved yet. A LaTeX file can make \"tectonic\" write over any file that you can write: give --approve-tools tectonic to run it."
        );
        assert_eq!(latex.not_run(), "LaTeX not run: \"pandoc\" is not installed");
        let Some(graphviz) = presets.first() else { panic!("Graphviz") };
        let consent = graphviz.consent(None, None);
        assert_eq!((consent.name.as_str(), consent.value.as_str()), ("Graphviz", "graphviz"));
        // A table of the reader's is itself, whatever it runs.
        let keys = table(&[(EXTENSIONS, 1, Data::Array(vec![Data::Text("tex".into())])), (RUN, 2, Data::Array(vec![Data::Text("pandoc".into())]))]);
        let Ok(own) = converter("LaTeX", &keys) else { panic!("a table of the reader's") };
        assert_eq!((own.key().as_str(), own.preset, own.allowed(None)), ("latex", false, true));
    }

    /// Of the presets that match a file as much, the first whose program is there and allowed
    /// shows it; else the first whose program is there; else the first that the reader allowed;
    /// else the first.
    #[test]
    fn the_readiest_of_two_presets_is_the_first_of_those_as_ready() {
        // A program that is there and allowed, one that is there, one allowed and missing, and
        // one missing.
        let (both, there, allowed, neither): (Ready, Ready, Ready, Ready) = ((true, true), (true, false), (false, true), (false, false));
        let of = |ready: &[Ready]| readiest(ready.iter().copied());
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[both, both]), Some(0), "the first of two as ready");
        assert_eq!(of(&[there, both]), Some(1), "the one that the reader allowed");
        assert_eq!(of(&[neither, there]), Some(1), "the one that is there");
        assert_eq!(of(&[allowed, there]), Some(1), "one that is there asks, and one that is missing can't run");
        assert_eq!(of(&[there, there]), Some(0));
        assert_eq!(of(&[neither, allowed]), Some(1), "of two missing, the one that the reader allowed says so");
        assert_eq!(of(&[neither, neither]), Some(0));
        assert_eq!(of(&[neither, allowed, there, both, both]), Some(3));
    }

    /// The presets each read as a converter would from the config, each run only once allowed; and
    /// a table's `env` is read with its placeholders, and given to the command beside clv's own.
    #[test]
    fn the_presets_read_and_a_commands_env_is_its_own() {
        let presets = presets();
        let names: Vec<_> = presets.iter().map(|preset| (preset.name, preset.program, preset.time.as_secs(), preset.preset)).collect();
        let diagrams = [
            ("Graphviz", "dot", 10, true),
            ("PlantUML", "plantuml", 30, true),
            ("D2", "d2", 10, true),
            ("Typst", "typst", 20, true),
            ("LilyPond", "lilypond", 120, true),
        ];
        assert_eq!(names.get(..5), Some(&diagrams[..]));
        // Tectonic's LaTeX, then Weavon's presets, come before pandoc's.
        assert_eq!(names.get(5), Some(&("LaTeX", "tectonic", 120, true)));
        let formats = ["reStructuredText", "LaTeX", "Textile", "MediaWiki", "Jupyter", "DocBook", "OPML", "AsciiDoc"];
        assert_eq!(names.get(6..14), Some(&formats.map(|format| (format, "weavon", 30, true))[..]));
        assert_eq!(names.get(14..), Some(&formats.map(|format| (format, "pandoc", 30, true))[..]));
        let Some([plantuml, d2, typst, lilypond]) = presets.get(1..5) else { panic!("five") };
        // D2 is given its file by path, so that a diagram's imports are found beside it, and writes
        // to stdout: off the network, and the root board alone.
        let texts = |run: &[Vec<Piece>]| {
            run.iter()
                .map(|pieces| filled(pieces, &Places { input: "IN", dir: "DIR", out: "OUT", outdir: "OUTDIR", stem: "STEM" }))
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&d2.run), ["d2", "--bundle=false", "--target=", "IN", "-"]);
        // LilyPond adds `.pdf` to the path that it gets, and puts no link to the score's text on
        // its notes. Its warning says what a score can make it do.
        assert_eq!(texts(&lilypond.run), ["lilypond", "--pdf", "-dno-point-and-click", "-o", "OUT", "IN"]);
        let output = lilypond
            .output
            .as_ref()
            .map(|(text, pieces)| (text.as_str(), filled(pieces, &Places { input: "IN", dir: "DIR", out: "OUT", outdir: "OUTDIR", stem: "STEM" })));
        assert_eq!(output, Some(("{out}.pdf", "OUT.pdf".to_owned())));
        assert_eq!((lilypond.format.extensions, lilypond.key().as_str(), lilypond.warning), (&["ly"][..], "lilypond", Some("run any program")));
        // Tectonic writes the PDF into `{outdir}`, by the stem; a document can make it write any
        // file, which its warning says.
        let Some(tectonic) = presets.get(5) else { panic!("Tectonic") };
        assert_eq!(texts(&tectonic.run), ["tectonic", "--untrusted", "-o", "OUTDIR", "IN"]);
        let output = tectonic
            .output
            .as_ref()
            .map(|(text, pieces)| (text.as_str(), filled(pieces, &Places { input: "IN", dir: "DIR", out: "OUT", outdir: "OUTDIR", stem: "STEM" })));
        assert_eq!(output, Some(("{outdir}/{stem}.pdf", "OUTDIR/STEM.pdf".to_owned())));
        assert_eq!((tectonic.format.extensions, tectonic.warning), (&["tex", "latex"][..], Some("write over any file that you can write")));
        let warned: Vec<&str> = presets.iter().filter(|preset| preset.warning.is_some()).map(|preset| preset.program).collect();
        assert_eq!(warned, ["lilypond", "tectonic"]);
        assert_eq!((d2.format.extensions, d2.format.fences, d2.key().as_str()), (&["d2"][..], &["d2"][..], "d2"));
        // Each of pandoc's and of Weavon's names its format, and reads nothing but its input. A
        // notebook's plots are written into the HTML. Weavon is told to behave as pandoc does.
        let from = |name: &str, extensions: &[&str], format: &str, more: &[&str]| {
            for program in [&["pandoc"][..], &["weavon", "--compat=pandoc"][..]] {
                let Some(preset) = presets.iter().find(|preset| preset.name == name && Some(&preset.program) == program.first()) else {
                    panic!("{name}")
                };
                let wanted = [program, &["--sandbox", "--standalone"][..], more, &["--from", format, "--to", "html", "IN"][..]].concat();
                assert_eq!(texts(&preset.run), wanted, "{name}");
                assert_eq!(preset.format.extensions, extensions, "{name}");
                assert!(preset.format.fences.is_empty() && preset.env.is_empty(), "{name}");
            }
        };
        from("reStructuredText", &["rst"], "rst", &[]);
        from("LaTeX", &["tex", "latex"], "latex", &[]);
        from("Textile", &["textile"], "textile", &[]);
        from("MediaWiki", &["mediawiki", "wiki"], "mediawiki", &[]);
        from("Jupyter", &["ipynb"], "ipynb", &["--embed-resources"]);
        from("DocBook", &["dbk"], "docbook", &[]);
        from("OPML", &["opml"], "opml", &[]);
        from("AsciiDoc", &["adoc", "asciidoc"], "asciidoc", &[]);
        assert_eq!(plantuml.env, [("PLANTUML_SECURITY_PROFILE".to_owned(), vec![Piece::Text("ALLOWLIST".into())])]);
        assert!(typst.takes(&Piece::In) && typst.takes(&Piece::Out) && typst.takes(&Piece::Dir));
        let env = Data::Table(table(&[("ROOT", 4, Data::Text("{dir}/x".into())), ("bad name", 5, Data::Text(String::new()))]));
        assert!(environment(&env).is_err_and(|why| why.starts_with("bad name: ")));
        let env = Data::Table(table(&[("ROOT", 4, Data::Text("{dir}/x".into()))]));
        assert_eq!(environment(&env), Ok(vec![("ROOT".to_owned(), vec![Piece::Dir, Piece::Text("/x".into())])]));
        let dir = Private::new().unwrap();
        let (argv, env) = (argv(&["sh", "-c", "printf %s \"$CLV_TEST_VALUE\""]), [("CLV_TEST_VALUE".to_owned(), "given".to_owned())]);
        let job = Job {
            env: &env,
            argv: &argv,
            dir: dir.path(),
            private: None,
            stdin: Feed::Null,
            out: None,
            time: Duration::from_secs(10),
            most: MAX_OUTPUT,
        };
        assert_eq!(run(job), Ok(b"given".to_vec()));
    }
}
