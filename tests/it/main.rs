//! The one integration-test binary: its modules share the fixtures. Every test here shows PDFs,
//! so needs the PDF backend (the `pdf` feature).
#![cfg(feature = "pdf")]

mod bin;
mod convert;
mod deckcraft;
mod epub;
mod fixtures;
mod gridcraft;
mod mermaid;
mod org;
mod pdfcraft;
mod pdfcraft_pin;
mod resvg;
mod tar;
mod view;
mod view_pager;
mod view_tmux;
mod wordcraft;
mod zip;
