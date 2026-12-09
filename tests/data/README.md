# Test data

Made for these tests from a synthetic picture: 3 × 2 pixels, red, green and blue over white,
black and (128, 64, 32), written as a PPM by hand. Only `old-talk.pps` comes from elsewhere.

| File | Made with |
|---|---|
| `three-by-two.jxl` | `cjxl -d 0` (libjxl 0.11.1): lossless |
| `turned.jxl` | `cjxl` (libjxl 0.11.1) from a 16 × 8 JPEG, red on the left and blue on the right, made by ImageMagick, with an EXIF orientation of 6 spliced in by hand: JPEG XL's own orientation, and its EXIF, say to turn it a quarter clockwise |
| `three-by-two.avif` | `avifenc -y 444 -q 100` (libavif 1.3.0) from the same picture as a PNG: YUV with libavif's default matrix coefficients, 6 (BT.601) |

| `blitz-table.html` | Written by hand: a red inline-block square and text directly in a `display: table` box, which Blitz 0.3.0-beta.4 draws nothing of, and three controls it draws (the same in a `table-cell` child, in a `table-cell` box alone, in a `block` box). The canary `blitz_still_drops_inline_content_in_a_table` in `src/source/svg/html.rs` renders it; the Blitz issue clv's owner reported used it |
| `flow.mmd` | Written by hand: a Mermaid flowchart of two nodes, left to right, styled red and blue, for the Mermaid backend's tests (`tests/it/mermaid.rs`) to find its ink |
| `sequence.mermaid` | Written by hand: a Mermaid sequence diagram of two participants and two messages, named `.mermaid` |
| `notes.mmd` | Written by hand: MultiMarkdown, metadata then a heading and a list, which names its files `.mmd` as Mermaid does, and which the Mermaid backend leaves unopened |
| `broken.mmd` | Written by hand: a flowchart's header, then brackets that never close, which merman refuses with its parse error |
| `old-talk.pps` | Copied from deckcraft's `crates/ppt/tests/fixtures/old-talk.pps` at commit `7c5bbeda349105b332b4174e7177c07a95f97796`, under CC0-1.0, as deckcraft's `ATTRIBUTION.md` says. deckcraft's test `the_pps_fixture_is_a_built_presentation` (`crates/ppt/src/tests.rs`) built it from records, with `DECKCRAFT_WRITE_PPT_FIXTURE=1`, without PowerPoint: a PowerPoint 97-2003 show of one slide, its title `Old talk`, and its notes `Say hello` and `Then wave` (the builders' `notes()` record). The presentations' tests (`tests/it/deckcraft.rs`) copy it under each name of the 97-2003 group that they need, `noted-talk.ppt` among them for its notes |
