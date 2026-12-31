//! `cgsz`, media zounds: sound effects and jingles computed by code.
//!
//! No model and no recording takes part, so nobody else holds rights in a sound. The same order
//! and description produce the same bytes on every machine.

#![forbid(unsafe_code)]

pub mod brief;
pub mod checks;
pub mod facts;
pub mod generator;
pub mod jingle;
pub mod math;
pub mod plan;
pub mod plot;
pub mod sheet;
pub mod sounds;
pub mod style;
pub mod synth;
pub mod usual;

pub use cgs::{Refusal, Result};
