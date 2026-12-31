//! The sounds' copy of what counts when nobody says anything.
//!
//! The values belong to `cds` (`cdsz/usual.toml` first); its door hands them over. This copy is
//! for a door that gives none: an older `cds`, a test. `usual.json` is never edited by hand:
//!
//! ```text
//! cds door --kind sound.effect | jq '{usual}' > usual.json
//! ```

use std::sync::OnceLock;

use cgs::door::Usual;

/// The parsed copy.
///
/// # Panics
///
/// Never in a program that was tested once: the text is part of it.
#[must_use]
pub fn copy() -> &'static Usual {
    static COPY: OnceLock<Usual> = OnceLock::new();
    COPY.get_or_init(|| {
        Usual::from_json(include_str!("../usual.json")).expect("usual.json is part of the program")
    })
}
