//! Schema and collect-all validation tests for `sound.effect` and `sound.jingle` briefs.

use cgsz::brief::{
    self, EffectBrief, JingleBrief, KIND_EFFECT, KIND_JINGLE, SoundPreset, parse_musical_key,
    parse_pitch_midi,
};
use serde_json::{Value, json};

fn rights() -> Value {
    json!({
        "holder": "House",
        "license": "CC-BY-4.0",
        "territories": ["001"],
        "audience": "general"
    })
}

#[test]
fn committed_schemas_match_generated_types() {
    for (file, expected) in brief::schema_files() {
        let path = std::path::Path::new("schema").join(file);
        let actual = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("missing {}: {e}", path.display()));
        assert_eq!(actual, expected, "stale schema {}", path.display());
    }
}

#[test]
fn effect_brief_validates_events_presets_loops_and_collects_all_faults() {
    let schema = brief::schema_for(KIND_EFFECT).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();

    // Direct physical event.
    let good_hit = json!({
        "title": "Desk tap",
        "event": "hit",
        "material": "wood",
        "size": "small",
        "force": "medium",
        "takes": 3,
        "rights": rights()
    });
    assert!(validator.is_valid(&good_hit));
    EffectBrief::resolve(good_hit.as_object().unwrap(), None).unwrap();

    // Loop on continuous event.
    let good_rain = json!({
        "title": "Scene rain",
        "event": "rain",
        "loop": true,
        "seconds": 3.0,
        "rights": rights()
    });
    assert!(validator.is_valid(&good_rain));
    let resolved_rain = EffectBrief::resolve(good_rain.as_object().unwrap(), None).unwrap();
    assert_eq!(resolved_rain.takes, 1);

    // Preset without `event` in brief.
    let presets = SoundPreset::presets_map();
    let preset_only = json!({
        "title": "Label slap",
        "rights": rights()
    });
    assert!(validator.is_valid(&preset_only));
    let resolved_preset =
        EffectBrief::resolve(preset_only.as_object().unwrap(), presets.get("label")).unwrap();
    assert_eq!(resolved_preset.takes, 3);

    // Refuses loop on discrete hit AND seconds on fixed-length hit AND blank title in one error.
    let multi_bad = json!({
        "title": "  ",
        "event": "hit",
        "loop": true,
        "seconds": 1.0,
        "takes": 9,
        "rights": rights()
    });
    let err = EffectBrief::resolve(multi_bad.as_object().unwrap(), None)
        .unwrap_err()
        .reason;
    assert!(err.contains("title"), "{err}");
    assert!(err.contains("loop"), "{err}");
    assert!(err.contains("seconds"), "{err}");
    assert!(err.contains("takes"), "{err}");

    // Refuses missing both event and preset.
    let no_event = json!({
        "title": "Missing event",
        "rights": rights()
    });
    assert!(EffectBrief::resolve(no_event.as_object().unwrap(), None).is_err());
}

#[test]
fn jingle_brief_validates_explicit_notes_and_motif_mode() {
    let schema = brief::schema_for(KIND_JINGLE).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();

    let notes_jingle = json!({
        "title": "Four-note mark",
        "notes": [
            { "pitch": "C4", "start": 0.0, "length": 0.35, "voice": "marimba" },
            { "pitch": "E4", "start": 0.35, "length": 0.35, "voice": "marimba" },
            { "pitch": "G4", "start": 0.70, "length": 0.35, "voice": "bell" },
            { "pitch": "C5", "start": 1.05, "length": 0.80, "voice": "bell" }
        ],
        "rights": rights()
    });
    assert!(validator.is_valid(&notes_jingle));
    let parsed = JingleBrief::from_map(notes_jingle.as_object().unwrap()).unwrap();
    assert!((1.0..=10.0).contains(&parsed.duration_seconds()));

    let motif_jingle = json!({
        "title": "Product opener",
        "mood": "bright",
        "tempo": 112.0,
        "seconds": 3.2,
        "key": "D major",
        "voice": "piano",
        "rights": rights()
    });
    assert!(validator.is_valid(&motif_jingle));
    JingleBrief::from_map(motif_jingle.as_object().unwrap()).unwrap();

    // Bad pitch & out-of-range duration collected together.
    let bad_jingle = json!({
        "title": "Bad mark",
        "mood": "bright",
        "tempo": 20.0,
        "seconds": 15.0,
        "key": "Z Martian",
        "rights": rights()
    });
    let err = JingleBrief::from_map(bad_jingle.as_object().unwrap())
        .unwrap_err()
        .reason;
    assert!(err.contains("tempo"), "{err}");
    assert!(err.contains("seconds"), "{err}");
    assert!(err.contains("key"), "{err}");

    assert_eq!(parse_pitch_midi("A4").unwrap(), 69);
    assert_eq!(parse_pitch_midi("Bb3").unwrap(), 58);
    assert!(parse_pitch_midi("H9").is_err());
    assert!(parse_musical_key("D dorian").is_ok());
    assert!(parse_musical_key("atonal").is_ok());

    // Octave 8 rejected by both schema and parser; start/length >= 10 rejected; mixing notes+mood refused.
    let bad_oct = json!({
        "title": "Octave 8",
        "notes": [{ "pitch": "C8", "start": 0.0, "length": 0.5, "voice": "bell" }],
        "rights": rights()
    });
    assert!(!validator.is_valid(&bad_oct), "C8 must fail schema");
    assert!(JingleBrief::from_map(bad_oct.as_object().unwrap()).is_err());

    let mixed_mode = json!({
        "title": "Mixed",
        "notes": [{ "pitch": "C4", "start": 0.0, "length": 0.5, "voice": "bell" }],
        "mood": "serious",
        "rights": rights()
    });
    assert!(JingleBrief::from_map(mixed_mode.as_object().unwrap()).is_err());
}
