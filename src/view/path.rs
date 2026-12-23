//! The path that the pager's `P` copies ([`copied`]): a file's or a folder's as the reader names it,
//! not its real path. ADR-0059 has why.
//!
//! A relative path starts from the working directory as the shell names it (`$PWD`), since the
//! system gives that directory with every link followed. Each link the path goes through stays, and
//! each `..` goes with the name before it only where the path then leads to the same file. A file in
//! an archive has the archive's path, `:`, and its path from the archive's top:
//! `/home/me/photos.zip:/2024/beach.jpg`.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use super::Place;

/// Why nothing is copied for what has no path on disk: a pipe, a device, a file read through `/dev`
/// or `/proc`, a file in an archive that came through one, or a file gone since it was opened.
const NO_PATH: &str = "it has no path on disk to copy";
/// Why a path isn't copied when a character in it doesn't show: pasted into a shell, a newline in a
/// name runs what follows it.
const UNSHOWN: &str = "its path has a character that doesn't show, so it isn't copied";
/// Why a path isn't copied when it isn't UTF-8, which the clipboard takes text in.
const NOT_UTF8: &str = "its path isn't UTF-8, so it isn't copied";

/// The path that a file or a folder was opened by, as given or as its container named it, whether
/// it has a file of its own or not.
pub(super) fn opened_by(place: &Place) -> &Path {
    match place {
        Ok(on_disk) => &on_disk.opened,
        Err(elsewhere) => &elsewhere.opened,
    }
}

/// The path to copy for what was opened by `opened`, from the working directory as the shell names
/// it ([`working`]); or why there is none ([`copied_from`]).
pub(super) fn copied(opened: &Path) -> Result<String, String> {
    copied_from(opened, working(std::env::var_os("PWD"), std::env::current_dir().ok()).as_deref())
}

/// The path to copy for what was opened by `opened`, a relative path starting from `working`:
///
/// - A file or a folder on disk: absolute, each link kept ([`absolute`]).
/// - A file or a folder in an archive on disk: the archive's path so, `:`, and its path from the
///   archive's top. An archive in that archive is a name in that path.
/// - Anything else: none, and why ([`NO_PATH`]). A path that isn't UTF-8, or has a character that
///   doesn't show, isn't copied either.
fn copied_from(opened: &Path, working: Option<&Path>) -> Result<String, String> {
    let path = match working {
        Some(working) if opened.is_relative() => working.join(opened),
        _ => opened.to_path_buf(),
    };
    if path.to_str().is_none() {
        return Err(NOT_UTF8.into());
    }
    let (on_disk, inside) = split(&path).ok_or(NO_PATH)?;
    let mut copied = absolute(&on_disk).ok_or(NO_PATH)?.into_os_string();
    if let Some(inside) = inside {
        copied.push(":/");
        copied.push(inside);
    }
    let copied = copied.into_string().map_err(|_| NOT_UTF8.to_owned())?;
    match super::printable(&copied) == copied {
        true => Ok(copied),
        false => Err(UNSHOWN.into()),
    }
}

/// Where `path` is on disk: itself, a file or a folder of its own; or else the archive that holds
/// it, a file of its own, and its path from the archive's top. The archive is the nearest of the
/// path's parents that is there: a folder there instead holds no archive. None for what is
/// neither, and none through `/dev` or `/proc` ([`crate::source::real`]), where `/dev/stdin` is a
/// file only while a file is redirected to it.
fn split(path: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    let own = |path: &Path, kind: fn(&std::fs::Metadata) -> bool| {
        std::fs::metadata(path).is_ok_and(|m| kind(&m)) && path.to_str().is_some_and(|path| crate::source::real(path).is_ok())
    };
    if own(path, |m| m.is_file() || m.is_dir()) {
        return Some((path.to_path_buf(), None));
    }
    for archive in path.ancestors().skip(1).take_while(|parent| !parent.as_os_str().is_empty()) {
        // Within a file, the system finds no name: the file may be the archive.
        let Ok(metadata) = std::fs::metadata(archive) else { continue };
        let inside = path.strip_prefix(archive).ok()?;
        return (metadata.is_file() && own(archive, std::fs::Metadata::is_file)).then(|| (archive.to_path_buf(), Some(inside.to_path_buf())));
    }
    None
}

/// `path`, absolute, each link it goes through kept: `.` taken out, and each `..` with the name
/// before it, where the path then leads to the same file or folder. Through a link, `..` leads up
/// from the link's target, not from the link, and then each `..` stays. None where the working
/// directory is needed and can't be had.
fn absolute(path: &Path) -> Option<PathBuf> {
    // `.` taken out, and the separators that repeat; `..` kept.
    let given = std::path::absolute(path).ok()?;
    let mut tidy = PathBuf::new();
    for component in given.components() {
        match component {
            Component::ParentDir => {
                tidy.pop();
            }
            component => tidy.push(component),
        }
    }
    Some(if tidy != given && same(&tidy, &given) { tidy } else { given })
}

/// The working directory as the shell names it: `$PWD`, where it is absolute, has no `..` and is
/// `physical`, as `pwd` takes it; else `physical`, the system's, which follows every link.
fn working(pwd: Option<OsString>, physical: Option<PathBuf>) -> Option<PathBuf> {
    let physical = physical?;
    let named = |pwd: &PathBuf| pwd.is_absolute() && !pwd.components().any(|c| c == Component::ParentDir) && same(pwd, &physical);
    Some(pwd.map(PathBuf::from).filter(named).unwrap_or(physical))
}

/// Whether `a` and `b` lead to the same file or folder, which is there.
fn same(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// An empty directory for `test`.
    fn empty(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clview-path-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A file or a folder is copied by the path it was opened by, from the working directory given:
    /// a link as the link, not its target; a file through a folder's link, through the link. `.` goes,
    /// and `..` with the name before it where the file is the same; through a link it isn't, and
    /// `..` stays. On macOS, the temporary directory is itself through a link (`/var`), kept too.
    #[test]
    fn a_file_is_copied_by_the_path_it_was_opened_by_its_links_kept() {
        let dir = empty("named");
        std::fs::create_dir_all(dir.join("deep/inner")).unwrap();
        std::fs::write(dir.join("deep/report.pdf"), "report").unwrap();
        std::fs::write(dir.join("deep/inner/x.pdf"), "x").unwrap();
        symlink(dir.join("deep/report.pdf"), dir.join("latest.pdf")).unwrap();
        symlink(dir.join("deep/inner"), dir.join("jump")).unwrap();
        let copied = |opened: &str, working: &Path| copied_from(Path::new(opened), Some(working));
        let at = |name: &str| Ok(dir.join(name).to_str().unwrap().to_owned());
        assert_eq!(copied("latest.pdf", &dir), at("latest.pdf"));
        assert_eq!(copied(dir.join("latest.pdf").to_str().unwrap(), Path::new("/")), at("latest.pdf"));
        assert_eq!(copied("jump", &dir), at("jump"));
        assert_eq!(copied("x.pdf", &dir.join("jump")), at("jump/x.pdf"));
        assert_eq!(copied("./deep/./../latest.pdf", &dir), at("latest.pdf"));
        assert_eq!(copied("../report.pdf", &dir.join("deep/inner")), at("deep/report.pdf"));
        assert_eq!(copied("deep/inner/../..", &dir), Ok(dir.to_str().unwrap().to_owned()));
        // Through `jump`, `..` is `deep`, not `dir`.
        assert_eq!(copied("../report.pdf", &dir.join("jump")), at("jump/../report.pdf"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A file or a folder in an archive is copied as the archive's path, `:`, and its path from the
    /// archive's top; one in an archive in the archive, by the outer archive's path. The archive
    /// itself is a file like any other.
    #[test]
    fn a_file_in_an_archive_is_copied_by_the_archives_path_and_its_own_in_it() {
        let dir = empty("archive");
        std::fs::create_dir_all(dir.join("deep")).unwrap();
        std::fs::write(dir.join("deep/photos.zip"), "PK").unwrap();
        symlink(dir.join("deep/photos.zip"), dir.join("photos.zip")).unwrap();
        let copied = |opened: &str| copied_from(Path::new(opened), Some(&dir));
        let zip = dir.join("photos.zip").to_str().unwrap().to_owned();
        assert_eq!(copied("photos.zip"), Ok(zip.clone()));
        assert_eq!(copied("photos.zip/2024/beach.jpg"), Ok(format!("{zip}:/2024/beach.jpg")));
        assert_eq!(copied("photos.zip/2024"), Ok(format!("{zip}:/2024")));
        assert_eq!(copied("deep/../photos.zip/inner.zip/a.png"), Ok(format!("{zip}:/inner.zip/a.png")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Nothing is copied for what has no path on disk: a file gone, a file in an archive gone or in
    /// a folder, a device, a pipe, and a file read through `/dev`, which is a regular file there, and
    /// so might be taken for an archive. Nor for a path with a character that doesn't show, a file's
    /// or a name's in an archive.
    #[test]
    fn nothing_is_copied_without_a_path_on_disk_nor_a_path_that_doesnt_show() {
        use std::os::fd::AsRawFd as _;
        let dir = empty("none");
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("a.zip"), "PK").unwrap();
        assert!(std::process::Command::new("mkfifo").arg(dir.join("pipe")).status().unwrap().success());
        let open = std::fs::File::open(dir.join("a.zip")).unwrap();
        let fd = format!("/dev/fd/{}", open.as_raw_fd());
        let copied = |opened: &str| copied_from(Path::new(opened), Some(&dir));
        let none = Err(NO_PATH.to_owned());
        for opened in ["gone.pdf", "gone.zip/a.png", "folder/a.png", "/dev/null", "/dev/null/a.png", "pipe", &fd, &format!("{fd}/a.png")] {
            assert_eq!(copied(opened), none, "{opened}");
        }
        std::fs::write(dir.join("two\nlines.pdf"), "x").unwrap();
        assert_eq!(copied("two\nlines.pdf"), Err(UNSHOWN.to_owned()));
        assert_eq!(copied("a.zip/\x1b[31mred.png"), Err(UNSHOWN.to_owned()));
        assert_eq!(copied("a.zip/tab\tbed.png"), Err(UNSHOWN.to_owned()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The working directory is `$PWD` where that names it, through a link too, as the shell named
    /// it; else the system's, with every link followed.
    #[test]
    fn the_working_directory_is_named_as_the_shell_names_it_where_that_is_it() {
        let dir = empty("working");
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        symlink(dir.join("real"), dir.join("link")).unwrap();
        let real = std::fs::canonicalize(dir.join("real")).unwrap();
        let working = |pwd: Option<PathBuf>| working(pwd.map(PathBuf::into_os_string), Some(real.clone()));
        assert_eq!(working(Some(dir.join("link"))), Some(dir.join("link")));
        for pwd in [Some(dir.join("other")), Some(PathBuf::from("link")), Some(dir.join("other/../link")), Some(dir.join("gone")), None] {
            assert_eq!(working(pwd.clone()), Some(real.clone()), "{pwd:?}");
        }
        assert_eq!(super::working(Some(dir.join("link").into_os_string()), None), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
