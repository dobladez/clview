//! The autosave file: the settings that the reader changed in the pager, which clv writes when the
//! pager quits, for the config to import ([`super::config`]). clv never edits the config; it writes
//! this file only, and only one whose first line is its own comment ([`FIRST`]).
//!
//! [`merged`] makes the new text from the text as read at quit and this run's changes, a pure
//! function for the tests. [`write`] puts it in place: a new file beside the old one, renamed over
//! it. Why: [ADR-0046](../../docs/adr/0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md).

use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use toml::de::{DeTable, DeValue};

use super::config::{self, Autosave};
use crate::args::{Catalog, Settable};

/// The first line of the file. clv writes over a file only when its first line is this one.
pub(super) const FIRST: &str = "# clv wrote this file when the pager quit: the settings that you changed in the pager.";

/// What this run does to an option of the file, by the option's name in a config: writes it with
/// this value, as a config writes it ([`config::value_written`]), or removes it, since its value
/// is what the config gives without the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Write(String),
    Remove,
}

/// The new text of the file: its comment, which names `config` as the file to edit, then the
/// options in the order of `catalog`, each that `changes` writes and each that `old` sets and this
/// run leaves alone, as `old` has it; then the lines of `old` whose names this build does not know,
/// as they are, since another build may know them. Dropped: the options that `changes` removes, and
/// the lines that no imported file may hold, which no build takes there (`import`, `autosave-to`, a
/// table). An `old` that is not TOML is left out whole: the text is this run's changes alone.
pub(super) fn merged(old: Option<&str>, changes: &[(&'static str, Change)], catalog: &Catalog, config: &str) -> String {
    let changed = |name: &str| changes.iter().find(|(key, _)| *key == name).map(|(_, change)| change);
    let known = |name: &str| catalog.options().any(|entry| entry.spec.config == Settable::Yes && entry.spec.key() == name);
    let (mut kept, mut unknown): (Vec<(String, String)>, Vec<String>) = (Vec::new(), Vec::new());
    if let Some(old) = old
        && let Ok(table) = DeTable::parse(old)
    {
        let mut entries: Vec<_> = table.get_ref().iter().collect();
        entries.sort_by_key(|(key, _)| key.span().start);
        for (key, value) in entries {
            let name = key.get_ref().as_ref();
            if config::holds_no_option(name, value.get_ref()) || tables(value.get_ref()) || changed(name).is_some() {
                continue;
            }
            let Some(text) = lines(old, key.span().start, value.span().end) else { continue };
            match known(name) {
                true => kept.push((name.to_owned(), text)),
                false => unknown.push(text),
            }
        }
    }
    let mut out = format!("{FIRST}\n# Edit {} instead: clv writes over this file.\n", super::printable(config));
    for entry in catalog.options().filter(|entry| entry.spec.config == Settable::Yes) {
        let key = entry.spec.key();
        match changed(key) {
            Some(Change::Write(value)) => out.push_str(&format!("{key} = {value}\n")),
            Some(Change::Remove) => {}
            None => kept.iter().filter(|(name, _)| name == key).for_each(|(_, text)| out.push_str(text)),
        }
    }
    unknown.iter().for_each(|text| out.push_str(text));
    out
}

/// Whether `value` is an array of tables, which no option takes either.
fn tables(value: &DeValue<'_>) -> bool {
    matches!(value, DeValue::Array(items) if items.iter().any(|item| matches!(item.get_ref(), DeValue::Table(_))))
}

/// The whole lines of `text` from the one that `start` is on to the one that `end` is on, with a
/// line break at the end: a top-level line as written, its comment too. `None` where the places
/// are not in the text.
fn lines(text: &str, start: usize, end: usize) -> Option<String> {
    let from = text.get(..start)?.rfind('\n').map_or(0, |at| at.saturating_add(1));
    let to = text.get(end..)?.find('\n').map_or(text.len(), |at| end.saturating_add(at));
    text.get(from..to).map(|line| format!("{line}\n"))
}

/// The autosave file at quit, with `changes` made to it: read again just now, so that two `clv`
/// processes keep each other's changes, then merged ([`merged`]) and written ([`write`]). Nothing
/// is touched when nothing changed. Why it was not written, as the reader is told: a file there
/// whose first line is not [`FIRST`], which is the reader's; one that clv cannot read; a text larger
/// than a config may be, which the next run would refuse; a write that failed.
pub(super) fn save(autosave: &Autosave, changes: &[(&'static str, Change)], catalog: &Catalog, config: &str) -> Result<(), String> {
    if changes.is_empty() {
        return Ok(());
    }
    let shown = &autosave.shown;
    // Through a link, to the file it leads to: the link stays, as a reader who keeps the file in a
    // repository of dotfiles made it.
    let path = config::target(&autosave.path).map_err(|e| format!("{shown}: can't follow its link ({})", e.kind()))?;
    // Checked at startup too, but a link may have come since.
    if config::same_file(&path, &autosave.config) {
        return Err(format!("{shown}: not written: it leads to the config, which clv never writes"));
    }
    let old = config::load_bytes(&path, false).map_err(|why| format!("{shown}: {why}: not written"))?;
    if old.as_deref().is_some_and(|old| !clvs(old)) {
        return Err(format!("{shown}: not written: clv did not write it, so it is yours (its first line is not clv's)"));
    }
    // A file of clv's that is no text past its first line is broken, as one that is no TOML is:
    // written again from this run's changes alone.
    let old = old.and_then(|old| String::from_utf8(old).ok());
    let text = merged(old.as_deref(), changes, catalog, config);
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > config::MAX_SIZE {
        return Err(format!("{shown}: not written: it would be larger than 1 MiB, the most of a config that clv reads"));
    }
    write(&path, &text).map_err(|e| format!("{shown}: can't write it ({})", e.kind()))
}

/// Whether `bytes`, a file's, start with [`FIRST`], a line of its own: clv wrote it, whatever follows.
fn clvs(bytes: &[u8]) -> bool {
    let first = bytes.split(|byte| *byte == b'\n').next().unwrap_or_default();
    first.strip_suffix(b"\r").unwrap_or(first) == FIRST.as_bytes()
}

/// The number of the next temporary file this process makes, for a name of its own.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// `text` in place of the file at `path`: written to a new file in the same directory,
/// `.<name>-<pid>-<n>`, made with `create_new`, then renamed over it, so that a reader of the file
/// sees the old text or the new, never part of one. The new file is removed when the write fails,
/// and only one that this call made. The directory is made when there is none. `path` is no link:
/// [`save`] writes to the file a link leads to ([`config::target`]).
pub(super) fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().map_or_else(|| "autosave".to_owned(), |name| name.to_string_lossy().into_owned());
    let temporary = dir.join(format!(".{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    // A file there by that name is not this call's: it fails, and stays.
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all()).and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{OptionSpec, Shape};
    use crate::source::Numbers;
    use std::path::PathBuf;

    /// A catalog as a build's: a count, a theme, a width and a flag, and a password that a config
    /// may not set.
    fn catalog() -> Catalog {
        const fn option(name: &'static str, value: Option<&'static str>, shape: Shape) -> OptionSpec {
            OptionSpec { name, short: None, value, help: "", alias: None, shape, config: Settable::Yes }
        }
        let count = Shape::Value { named: &["auto", "width"], numbers: Some(Numbers { least: 1, most: 8, step: 1, unit: "" }) };
        let theme = Shape::Value { named: &["auto", "light", "dark"], numbers: None };
        let width = Shape::Value { named: &["window"], numbers: Some(Numbers { least: 20, most: 200, step: 1, unit: "" }) };
        let options = [
            option("--per-row", Some("N"), count),
            option("--theme", Some("T"), theme),
            option("--width", Some("W"), width),
            option("--auto-reload", None, Shape::Flag),
            OptionSpec { config: Settable::No("a secret"), ..option("--password", Some("PW"), Shape::Text) },
        ];
        Catalog::of(&options)
    }

    /// The options that `text` sets, read as clv reads the autosave file, by name: each value, and
    /// whether it is on.
    fn read(text: &str) -> Vec<(&'static str, Option<String>, bool)> {
        config::leniently(text, &catalog(), "a.toml").0.into_iter().map(|set| (set.name, set.value, set.on)).collect()
    }

    /// The top-level names that `text` sets, as TOML reads them.
    fn names(text: &str) -> Vec<String> {
        DeTable::parse(text).map(|table| table.get_ref().iter().map(|(key, _)| key.get_ref().to_string()).collect()).unwrap_or_default()
    }

    /// A file is its comment, then the options in the order of the catalog: what this run writes,
    /// and what the old file sets that this run leaves alone, as it was; then what this build does
    /// not know, as it was. What this run removes goes, and so do `import`, `autosave-to` and the
    /// tables.
    #[test]
    fn the_file_is_the_changes_and_what_the_old_file_set_that_this_run_left_alone() {
        let old = format!(
            "{FIRST}\n# Edit config.toml instead: clv writes over this file.\nwidth = 80  # mine\nfences = \"code\"\ntheme = \"dark\"\nimport = [\"x.toml\"]\nautosave-to = \"y\"\nper-row = 9\n[keys]\nx = \"quit\"\n"
        );
        let changes = [("theme", Change::Remove), ("auto-reload", Change::Write("true".into()))];
        let text = merged(Some(&old), &changes, &catalog(), "config.toml");
        assert_eq!(
            text,
            format!(
                "{FIRST}\n# Edit config.toml instead: clv writes over this file.\nper-row = 9\nwidth = 80  # mine\nauto-reload = true\nfences = \"code\"\n"
            )
        );
        // A value written in place of the old one, once.
        let text = merged(Some(&old), &[("width", Change::Write("72".into()))], &catalog(), "config.toml");
        assert!(text.contains("\nwidth = 72\n") && !text.contains("80") && text.contains("\ntheme = \"dark\"\n"), "{text}");
        // None there: the changes alone, and a value over lines of its own kept whole.
        assert_eq!(
            merged(None, &changes, &catalog(), "c.toml"),
            format!("{FIRST}\n# Edit c.toml instead: clv writes over this file.\nauto-reload = true\n")
        );
        let long = "frobnicate = [\n  1,\n  2,\n]\ntheme = \"\"\"\ndark\"\"\"\n";
        let text = merged(Some(long), &[], &catalog(), "c.toml");
        assert!(text.ends_with("theme = \"\"\"\ndark\"\"\"\nfrobnicate = [\n  1,\n  2,\n]\n"), "{text}");
    }

    /// A file that is not TOML is left out whole: the text is this run's changes alone. A line
    /// that no imported file may hold is dropped, whatever its value.
    #[test]
    fn a_file_not_toml_is_written_from_this_runs_changes_alone_and_import_and_a_table_are_dropped() {
        let changes = [("theme", Change::Write("\"dark\"".into()))];
        let text = merged(Some("width = 72\nthis is no TOML\n"), &changes, &catalog(), "config.toml");
        assert_eq!(read(&text), [("--theme", Some("dark".into()), true)]);
        for line in [
            "import = []",
            "import = [\"a.toml\"]",
            "autosave-to = false",
            "[keys]\nq = \"none\"",
            "keys = {}",
            "[other]",
            "[[many]]\na = 1",
            "x.y = 1",
        ] {
            let text = merged(Some(&format!("width = 72\n{line}\n")), &changes, &catalog(), "config.toml");
            assert_eq!(names(&text), ["theme", "width"], "{line}\n{text}");
        }
    }

    /// The file is written in place by a rename, its directory made, nothing left beside it; a file
    /// whose first line is not clv's is not written over, and nothing is touched when nothing
    /// changed; a text past the most of a config is not written either.
    #[test]
    fn the_file_is_written_by_a_rename_and_only_over_a_file_of_clvs() {
        let dir = std::env::temp_dir().join(format!("clview-autosave-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("deep/a.toml");
        let autosave =
            Autosave { shown: "a.toml".into(), path: path.clone(), imported: None, places: Vec::new(), config: PathBuf::from("/nonexistent/c.toml") };
        let theme = [("theme", Change::Write("\"dark\"".into()))];
        assert_eq!(save(&autosave, &[], &catalog(), "c.toml"), Ok(()));
        assert!(!path.exists(), "nothing changed: nothing written");
        assert_eq!(save(&autosave, &theme, &catalog(), "c.toml"), Ok(()));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(FIRST) && read(&text) == [("--theme", Some("dark".into()), true)], "{text}");
        assert_eq!(std::fs::read_dir(dir.join("deep")).unwrap().count(), 1, "no temporary file left");
        // Read again at quit: what another run wrote since stays. The old file, held open across the
        // save, still reads as it was, and the path reads the new: renamed over, not written in place.
        let old = format!("{text}width = 80\n");
        std::fs::write(&path, &old).unwrap();
        let mut held = std::fs::File::open(&path).unwrap();
        assert_eq!(save(&autosave, &[("theme", Change::Remove)], &catalog(), "c.toml"), Ok(()));
        assert_eq!(read(&std::fs::read_to_string(&path).unwrap()), [("--width", Some("80".into()), true)]);
        let mut was = String::new();
        std::io::Read::read_to_string(&mut held, &mut was).unwrap();
        assert_eq!(was, old, "the old file, as it was");
        // The reader's own file is left as it is.
        std::fs::write(&path, "theme = \"light\"\n").unwrap();
        assert!(save(&autosave, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("not written")));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "theme = \"light\"\n");
        // A file of clv's that is no UTF-8 past its first line: broken, and written again.
        std::fs::write(&path, [FIRST.as_bytes(), b"\nwidth = \"\xff\"\n"].concat()).unwrap();
        assert_eq!(save(&autosave, &theme, &catalog(), "c.toml"), Ok(()));
        assert_eq!(read(&std::fs::read_to_string(&path).unwrap()), [("--theme", Some("dark".into()), true)]);
        // And a file of another's that is no UTF-8: still the reader's.
        std::fs::write(&path, b"theme = \"\xff\"\n").unwrap();
        assert!(save(&autosave, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("clv did not write it")));
        assert_eq!(std::fs::read(&path).unwrap(), b"theme = \"\xff\"\n");
        // A file that would be past 1 MiB: not written, the old one left.
        let big = format!("{FIRST}\nfrobnicate = \"{}\"\n", "x".repeat(1 << 20));
        std::fs::write(dir.join("big.toml"), &big).unwrap();
        let big_autosave = Autosave { path: dir.join("big.toml"), ..autosave.clone() };
        assert!(save(&big_autosave, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("larger than 1 MiB")));
        let most = format!("{FIRST}\nfrobnicate = \"{}\"\n", "x".repeat((1 << 20) - FIRST.len() - 40));
        std::fs::write(dir.join("big.toml"), &most).unwrap();
        assert!(save(&big_autosave, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("would be larger than 1 MiB")));
        assert_eq!(std::fs::read_to_string(dir.join("big.toml")).unwrap(), most);
        // Where the directory can't be made, the write fails and says so.
        let under = Autosave { path: dir.join("big.toml/a.toml"), ..autosave };
        assert!(save(&under, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("can't write it")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A temporary file of the name clv would make, there already, is no file of this call's: the
    /// write fails, and leaves it as it was.
    #[test]
    fn a_temporary_name_taken_is_left_as_it_was() {
        let dir = std::env::temp_dir().join(format!("clview-autosave-taken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let next = NEXT.load(Ordering::Relaxed);
        // The next names this process makes, each taken by a file of another's.
        let taken: Vec<_> = (next..next + 64).map(|n| dir.join(format!(".a.toml-{}-{n}", std::process::id()))).collect();
        for file in &taken {
            std::fs::write(file, "not clv's").unwrap();
        }
        assert!(write(&dir.join("a.toml"), "text").is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists));
        assert!(taken.iter().all(|file| std::fs::read_to_string(file).is_ok_and(|text| text == "not clv's")), "a file clv did not make, removed");
        assert!(!dir.join("a.toml").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link at the file's path is never replaced: clv writes to the file it leads to, the link
    /// that leads nowhere too, and the check of the first line is the target's.
    #[test]
    fn a_link_is_kept_and_the_file_it_leads_to_written() {
        let dir = std::env::temp_dir().join(format!("clview-autosave-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dotfiles")).unwrap();
        let (link, real) = (dir.join("auto.toml"), dir.join("dotfiles/auto.toml"));
        std::os::unix::fs::symlink("dotfiles/auto.toml", &link).unwrap();
        let autosave = Autosave {
            shown: "auto.toml".into(),
            path: link.clone(),
            imported: None,
            places: Vec::new(),
            config: PathBuf::from("/nonexistent/c.toml"),
        };
        let theme = [("theme", Change::Write("\"dark\"".into()))];
        // A link that leads nowhere: the file is made where it leads.
        assert_eq!(save(&autosave, &theme, &catalog(), "c.toml"), Ok(()));
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link is kept");
        assert_eq!(read(&std::fs::read_to_string(&real).unwrap()), [("--theme", Some("dark".into()), true)]);
        // Written again through it, and through a link to the link.
        let twice = dir.join("again.toml");
        std::os::unix::fs::symlink(&link, &twice).unwrap();
        let again = Autosave { path: twice.clone(), ..autosave.clone() };
        assert_eq!(save(&again, &[("width", Change::Write("72".into()))], &catalog(), "c.toml"), Ok(()));
        assert!(std::fs::symlink_metadata(&twice).unwrap().file_type().is_symlink());
        assert_eq!(read(&std::fs::read_to_string(&real).unwrap()).len(), 2);
        // The reader's own file at the end of the link: left as it is.
        std::fs::write(&real, "theme = \"light\"\n").unwrap();
        assert!(save(&autosave, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("not written")));
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "theme = \"light\"\n");
        // A link to the config, come since clv started, made or not: never written through.
        let config = dir.join("config.toml");
        let to_config = dir.join("to-config.toml");
        std::os::unix::fs::symlink("config.toml", &to_config).unwrap();
        let into = Autosave { path: to_config, config: config.clone(), ..autosave.clone() };
        assert!(save(&into, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("it leads to the config")));
        assert!(!config.exists(), "the config is never written");
        std::fs::write(&config, "width = 72\n").unwrap();
        assert!(save(&into, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("it leads to the config")));
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "width = 72\n");
        // A loop of links is no file to write.
        let (a, b) = (dir.join("a.toml"), dir.join("b.toml"));
        std::os::unix::fs::symlink(&b, &a).unwrap();
        std::os::unix::fs::symlink(&a, &b).unwrap();
        let looped = Autosave { path: a, ..autosave };
        assert!(save(&looped, &theme, &catalog(), "c.toml").is_err_and(|why| why.contains("can't follow its link")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    proptest::proptest! {
        /// Whatever the old file was: the new one is TOML that starts with clv's comment; read back,
        /// it sets what the old one set of the options this run left alone, each option this run
        /// writes at its value and none it removes; and it keeps every line whose name this build
        /// does not know.
        #[test]
        fn the_file_keeps_what_this_run_left_alone_and_the_names_it_does_not_know(
            lines in proptest::collection::vec(
                (
                    "(width|theme|per-row|auto-reload|password|fences|frobnicate|import|autosave-to|keys|x\\.y|\\[keys\\]|\"q x\")",
                    "(72|300|true|false|\"dark\"|\"auto\"|\\[\\]|\\[\"a\"\\]|\\{ a = 1 \\}|\"\"\"\nx\"\"\"|\\[\n1\\])",
                    proptest::option::of("# [a-z ]{0,8}"),
                ),
                0..10,
            ),
            changes in proptest::collection::vec((0usize..4, proptest::option::of("(72|\"dark\"|true|\"auto\")")), 0..4),
        ) {
            let old: String = lines.iter().map(|(name, value, comment)| format!("{name} = {value}{}\n", comment.as_deref().map(|c| format!(" {c}")).unwrap_or_default())).collect();
            let keys = ["width", "theme", "per-row", "auto-reload"];
            let mut made: Vec<(&'static str, Change)> = Vec::new();
            for (at, value) in &changes {
                let key = keys[*at];
                if !made.iter().any(|(other, _)| *other == key) {
                    made.push((key, value.clone().map_or(Change::Remove, Change::Write)));
                }
            }
            let text = merged(Some(&old), &made, &catalog(), "config.toml");
            proptest::prop_assert!(text.starts_with(FIRST) && DeTable::parse(&text).is_ok(), "{}\n---\n{}", old, text);
            let (before, after) = (read(&old), read(&text));
            let toml = DeTable::parse(&old).is_ok();
            for key in keys {
                let name: &str = &format!("--{key}");
                let now: Vec<_> = after.iter().filter(|(other, ..)| *other == name).collect();
                match made.iter().find(|(other, _)| *other == key).map(|(_, change)| change) {
                    Some(Change::Remove) => proptest::prop_assert!(!names(&text).iter().any(|other| other == key), "{}", text),
                    Some(Change::Write(value)) => proptest::prop_assert!(text.lines().any(|line| line == format!("{key} = {value}")), "{}", text),
                    None if toml => {
                        let was: Vec<_> = before.iter().filter(|(other, ..)| *other == name).collect();
                        proptest::prop_assert_eq!(now, was, "{}\n---\n{}", old, text);
                    }
                    None => proptest::prop_assert!(now.is_empty(), "{}", text),
                }
            }
            if toml {
                // Each line whose name this build does not know, as it was generated: its value and its
                // comment too, a line of its own in the new text.
                let unknown = |line: &str| {
                    DeTable::parse(line).is_ok_and(|table| table.get_ref().iter().all(|(key, value)| {
                        let name = key.get_ref().as_ref();
                        !keys.contains(&name) && !config::holds_no_option(name, value.get_ref()) && !tables(value.get_ref())
                    }))
                };
                let mut at = String::new();
                for line in lines.iter().map(|(name, value, comment)| format!("{name} = {value}{}\n", comment.as_deref().map(|c| format!(" {c}")).unwrap_or_default())) {
                    if unknown(&line) {
                        at.clear();
                        at.push('\n');
                        at.push_str(&line);
                        proptest::prop_assert!(format!("\n{text}").contains(&at), "{:?} not kept as written\n{}\n---\n{}", line, old, text);
                    }
                }
            }
        }
    }
}
