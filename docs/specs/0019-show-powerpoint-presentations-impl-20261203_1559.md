# Spec-0019: implementation notes (2026-12-03)

Notes made while implementing [Spec-0019](0019-show-powerpoint-presentations.md): decisions,
changes from its plan, surprises, and what a later reader would want.

## Tasks and Done, written here

The spec left `## Tasks` and `## Done` as the template has them. They were written when the spec
was claimed: five tasks, the ADR's measurements first, then the pages, a slide's warnings, the
search and the links, each a commit.

## deckcraft at the pin, read against the spec

deckcraft at `7c5bbeda349105b332b4174e7177c07a95f97796` has every function the spec names:
`deckcraft_pptx::is_encrypted`, `import_report` and `export`; `deckcraft_ppt::import_checked`;
`deckcraft_render::render_slide`, `panics_caught` and `place_slide_with`; `RenderOpts { edit }`;
and `deckcraft_text::TextLayout::selection_rects`.

- `render_slide` catches a panic itself, and gives an opaque white image the size of the output.
  `place_slide_with` catches none: the backend catches its panics.
- `place_slide_with` leaves out hidden shapes, charts and ink, and places nothing more than 32
  groups deep.
- `Action` has a variant the spec doesn't name, `PlayMedia`: a shape that plays its media when it
  is clicked.
- deckcraft-render builds vello_cpu 0.2 with its `multithreading` feature; `RenderOpts::threads`
  at 0 draws on the caller's thread.
