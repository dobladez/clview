# ADR-0059: A path is copied as the reader named it, and a file in an archive as `archive:/path`

- **Status:** Accepted
- **Date:** 2026-12-21

## Context

`P` copies the path of the file on screen, or of a list's tile, to the clipboard as text
([Copying a path](../usage.md#copying-a-path)). The reader pastes it into a shell, a chat or a file
dialog. clv already keeps two paths for each file of its own on disk (`OnDisk`, in
`src/view/mod.rs`):

- `path`, the real path: absolute, every link followed. `o` opens the file by it
  ([ADR-0034](0034-open-a-file-through-the-platforms-opener-by-its-real-path.md)).
- `opened`, the path that the file was opened by: as given on the command line, or as its folder
  listed it. It may be relative, and it may go through links.

A file in an archive has no file of its own. Before this decision, clv kept only why it had none.

## Decision

- **The path as the reader named it.** `P` copies `opened`, made absolute. Each link stays:
  `latest.pdf` is copied as `latest.pdf`, not as the file that it leads to.
- **From `$PWD`.** A relative path starts from `$PWD`, as `pwd` takes it: where `$PWD` is absolute,
  has no `..`, and is the working directory. Else it starts from `std::env::current_dir`.
- **`..` only where it is safe.** clv takes out each `..` with the name before it only where the
  path then leads to the same file. After a link to a folder, `..` leads up from the link's
  target, and the `..` stays.
- **A file in an archive as `archive:/path`.** The reader asked for this form. The archive's path
  is copied as above, then `:/`, then the file's path from the archive's top. An archive in that
  archive is a name in the path. clv finds the archive from the path alone: the nearest parent that
  is on disk is the archive if it is a regular file. The zip and tar backends don't change.
- **None through `/dev` or `/proc`** (`source::real`). A tar read through `/dev/stdin` from a file
  is a regular file there, but its path names no archive that the reader can find again.
- **A file that a document's link leads to** keeps its real path. clv resolves a link's path when
  it checks it (`link::local`), before it opens the file, and this decision doesn't change that.

## Evidence

The system gives the working directory with every link followed; the shell names it by `$PWD`.
macOS 26.7.3, Rust 1.100.1, in zsh:

```sh
mkdir -p t/real/sub t/other && ln -s "$PWD/t/real/sub" t/other/link
cat > t/a.rs <<'EOF'
fn main() {
    println!("{:?}", std::env::current_dir().unwrap());
    println!("{:?}", std::env::var("PWD").unwrap());
    println!("{:?}", std::path::absolute("../a.pdf").unwrap());
}
EOF
rustc -o t/a t/a.rs && cd t/other/link && ../../a
```

| What | Gives |
|---|---|
| `std::env::current_dir()` | `…/t/real/sub` |
| `$PWD` | `…/t/other/link` |
| `std::path::absolute("../a.pdf")` | `…/t/real/sub/../a.pdf` |

On macOS, the temporary directory is itself through a link: `std::env::temp_dir()` gives
`/var/folders/…`, and its real path is `/private/var/folders/…`. So the real path of a file there
differs from the one the reader typed, with no link of the reader's own. The tests use this:
`copy_path_copies_the_file_as_the_shell_names_it_its_links_kept` in `tests/it/view_pager.rs`, and
the unit tests in `src/view/path.rs`.

## Alternatives considered

- **The real path (`OnDisk::path`).** clv has it already, and `o` uses it. It names a file that the
  reader didn't name: the target of `latest.pdf`, `/private/var` for `/var`. The reader asked for
  the path not to be resolved.
- **`std::path::absolute` alone.** It starts from the working directory with every link followed,
  and keeps each `..`: `/real/sub/../a.pdf` for `../a.pdf` typed in `/other/link`.
- **Each `..` always taken out with the name before it.** After a link to a folder, the result can
  name another file, or none.
- **No path for a file in an archive.** `o` refuses one. For a path, the reader preferred the
  archive's path and the path in it, a form that the reader can read, though no program opens it.
- **`archive/path`, as the status line names such a file.** It looks like a path on disk, and no
  such path is there.

## Consequences

- **Positive:** the path is the one that the reader typed or saw, made absolute.
- **Accepted:** a file that a link of a document leads to has its real path. The copied path may
  have a `..`. `archive:/path` is for a person to read: no program opens it, clv included.
- **Accepted:** `OnDisk::of` keeps the path that a file was opened by when the file has none of its
  own (`Elsewhere`), so `P` finds the archive of a file in it.
- **Revisit when:** a link that a document leads to keeps the path that it was written with, or a
  program comes to open `archive:/path`.
