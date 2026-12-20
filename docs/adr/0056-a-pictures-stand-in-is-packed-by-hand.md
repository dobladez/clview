# ADR-0056: A picture's stand-in is packed by hand, not by a compressor

- **Status:** Accepted
- **Date:** 2026-12-19

## Context

A Markdown, HTML, Org or epub document is laid out around a stand-in for each of its pictures: a
PNG that says only the size to show the picture at
([ADR-0013](0013-a-documents-pictures-are-drawn-by-the-backends.md)). A stand-in is one grey, a
bit a pixel, so its rows are all zeros. `stand_in` in `src/source/picture.rs` gave those rows to
the png crate, whose compressor reads every row to find that out. A document writes a stand-in
for each picture, up to 1,024 of them, each time it is laid out.

For a picture as wide as the page, a stand-in took 0.2 ms to write. A book of 300 such pictures
spent a third of its open on its stand-ins.

## Decision

`stand_in` writes the PNG's `IDAT` chunk itself. `zeros_packed` makes the zlib stream
([RFC 1950](https://www.rfc-editor.org/rfc/rfc1950)) for a count of zero bytes:

- one deflate block of the fixed Huffman codes ([RFC 1951](https://www.rfc-editor.org/rfc/rfc1951),
  3.2.6);
- a zero, then the 258 bytes before it copied from one byte back, as often as they fit, 13 bits
  each;
- the zeros left over, one by one, and the end of the block;
- the Adler-32 of the zeros, which is their count modulo 65,521 above a 1.

The png crate still writes the header, the palette, the text chunk and the end of the file.

## Evidence

Apple M3 Max, macOS 26.7.3, rustc 1.100.1, png 0.18.1. `measure stand-in` in
[`0055-measure`](0055-measure/) writes a stand-in three ways, with copies of clv's code, and
prints the median of 201 writes and the PNG's size:

```sh
cd docs/adr/0055-measure && cargo run --release -- stand-in
```

| Stand-in, pixels | png crate, as before | png crate, `Fastest` | Packed by hand |
|---|---|---|---|
| 96 by 64 | 30.4 µs, 112 bytes | 7.0 µs, 356 bytes | 2.4 µs, 159 bytes |
| 624 by 416 | 210.5 µs, 501 bytes | 22.5 µs, 2,072 bytes | 2.1 µs, 400 bytes |
| 624 by 864, as large as the page's text | 219.0 µs, 892 bytes | 30.5 µs, 4,144 bytes | 2.2 µs, 669 bytes |
| 2,133 by 2,133, the largest | 738.5 µs, 3,588 bytes | 88.3 µs, 8,680 bytes | 10.7 µs, 3,869 bytes |

Whole opens, with ADR-0055's samples and its `bench.sh`
(`WINDOW="180 50" ./bench.sh 15 <clv> $S/album.epub --pages 1`), release builds of the commit
before this one and of this one. Wall time in milliseconds, the median of 15 runs with the least
and the most:

| Document | Before | After |
|---|---|---|
| `album.epub`: 300 pictures of 1200 by 800, each as wide as the page | 150 (150–220) | 90 (90–100) |
| `pictures.epub`: 1,000 pictures of 96 by 64 | 120 (120–130) | 100 (100–100) |
| `gallery.epub`: 10,061 pictures of 96 by 64, 1,024 of them measured | 360 (360–380) | 330 (330–330) |
| `book.epub`: 40 pictures of 96 by 64 | 160 (160–160) | 160 (150–160) |
| `long.md`: 40 pictures of 640 by 400 | 270 (260–290) | 290 (260–320) |

The pages are the same bytes before and after: `clv album.epub --pages 1-6 --protocol kitty | md5`
gives one sum for both builds, and so do `pictures.epub --pages 1-12`, `long.md --pages 1,300` and
a document whose picture is missing, which shows its stand-in.

`a_stand_in_is_read_back_as_its_one_grey` reads stand-ins back through the png crate, with its
checksums checked, at 15 sizes: among them the counts of zeros on each side of a copy's 258 and of
the checksum's 65,521. It also sums the Adler-32 a byte at a time, as RFC 1950 defines it.

## Alternatives considered

- **The png crate at `Compression::Fastest`**: 4 to 9 times quicker than before, with no code of
  clv's own, but still 31 µs for a page's picture, and a stand-in two to five times larger. A
  document keeps every stand-in in memory until its picture is drawn.
- **A stand-in of one pixel, with the size to show it at said elsewhere**: wordcraft's importer
  reads a picture's size from its pixels, and holds a picture to its stand-in's whole pixels.
- **One stand-in for every picture of a size**: a document holds one of what is the same, so each
  stand-in has its own `id`, and each is written.
- **A stored deflate block, not compressed**: no codes to write, but as many bytes as the rows:
  572 KB for the largest stand-in.
- **flate2, which clv builds already**: a compressor all the same, and a backend's library for
  the tar and SVG backends alone.

## Consequences

- **Positive:** a stand-in costs 2 µs at any size up to the page's, and 11 µs at the largest. A
  book of 300 pictures as wide as the page opens in 60% of the time.
- **Accepted:** 50 lines of deflate written by hand, which only its tests hold right. A small
  stand-in is larger than before (159 bytes against 112): rows of fewer than 259 bytes in all are
  written as so many zeros, a byte each.
- **Revisit when:** wordcraft takes a picture's size without a PNG, or the png crate writes a
  run of equal rows without reading them.
