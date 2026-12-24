//! odt-base: the local, AI-free half of Open Document Translate.
//!
//! Copied from `odtranslate-core` 1.8.0 (no network, no keys, no pipeline):
//! read the text layer with exact boxes ([`pdftext`]), remove the original
//! text ([`strip`]), typeset the translation into the same boxes ([`compose`],
//! [`layout`]), enforce and unify terms ([`terms`], [`glossary`]).

pub mod compose;
pub mod glossary;
pub mod jsonfix;
pub mod layout;
pub mod outline;
pub mod page;
pub mod profile;
pub mod pdftext;
pub mod render;
pub mod scanpage;
pub mod strip;
pub mod terms;
pub mod textlayer;
