# Spec-0020: implementation notes (2026-12-04)

Notes made while implementing [Spec-0020](0020-show-a-decks-animation-steps-and-speaker-notes.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## `Source::label` and the status line

- The pager asks a source for its labels once, when it makes a level (`labels_of`), and keeps them
  in `Nav::labels`, made printable and cut to 40 characters (`MAX_LABEL`). `Nav` holds no source,
  so `Nav::place` can't ask it. A source that names no page keeps no vector at all, so a PDF of
  many pages costs nothing more.
- The place's width counts the longest label of the document, so the right side of the status line
  stays put from page to page, whether a page has a label or not.
- The label is cut in its middle by the viewer's `cut`, as a long name is.
- Seen failing: with `Nav::place` writing `page 1/4` alone, the test fails on `page 1/4 · slide 1`.
