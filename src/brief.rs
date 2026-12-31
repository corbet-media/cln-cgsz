//! Typed briefs, presets, pitch/key parsers, collect-all validation, and JSON Schemas for
//! `sound.effect` and `sound.jingle`.

use std::collections::BTreeMap;

use cgs::{Refusal, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const KIND_EFFECT: &str = "sound.effect";
pub const KIND_JINGLE: &str = "sound.jingle";

/// Rights stated by whoever orders, never assumed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rights {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub holder: String,
    /// An SPDX licence expression.
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub license: String,
    /// ISO 3166-1 alpha-2 codes, or `001` for the world.
    #[schemars(length(min = 1))]
    pub territories: Vec<String>,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub audience: String,
}

fn check_rights(r: &Rights, faults: &mut Vec<String>) {
    let blank = |s: &str| s.trim().is_empty();
    if blank(&r.holder) {
        faults.push("brief.rights.holder: must not be blank".to_owned());
    }
    if blank(&r.license) {
        faults.push("brief.rights.license: must state an SPDX licence expression".to_owned());
    }
    if blank(&r.audience) {
        faults.push("brief.rights.audience: must not be blank".to_owned());
    }
    if r.territories.is_empty() || r.territories.iter().any(|t| blank(t)) {
        faults.push(
            "brief.rights.territories: list at least one ISO 3166-1 code or \"001\"".to_owned(),
        );
    }
}

/// The 15 named sounds preserved as presets of `sound.effect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SoundPreset {
    Label,
    Slide,
    Strip,
    Cut,
    Pencil,
    Down,
    Pad,
    Gate,
    Drawer,
    Tap,
    Click,
    Page,
    Whoosh,
    Pop,
    Tick,
}

impl SoundPreset {
    pub const ALL: [SoundPreset; 15] = [
        SoundPreset::Label,
        SoundPreset::Slide,
        SoundPreset::Strip,
        SoundPreset::Cut,
        SoundPreset::Pencil,
        SoundPreset::Down,
        SoundPreset::Pad,
        SoundPreset::Gate,
        SoundPreset::Drawer,
        SoundPreset::Tap,
        SoundPreset::Click,
        SoundPreset::Page,
        SoundPreset::Whoosh,
        SoundPreset::Pop,
        SoundPreset::Tick,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            SoundPreset::Label => "label",
            SoundPreset::Slide => "slide",
            SoundPreset::Strip => "strip",
            SoundPreset::Cut => "cut",
            SoundPreset::Pencil => "pencil",
            SoundPreset::Down => "down",
            SoundPreset::Pad => "pad",
            SoundPreset::Gate => "gate",
            SoundPreset::Drawer => "drawer",
            SoundPreset::Tap => "tap",
            SoundPreset::Click => "click",
            SoundPreset::Page => "page",
            SoundPreset::Whoosh => "whoosh",
            SoundPreset::Pop => "pop",
            SoundPreset::Tick => "tick",
        }
    }

    pub fn event(self) -> EffectEvent {
        match self {
            SoundPreset::Label => EffectEvent::Hit,
            SoundPreset::Slide => EffectEvent::Slide,
            SoundPreset::Strip => EffectEvent::Slide,
            SoundPreset::Cut => EffectEvent::Cut,
            SoundPreset::Pencil => EffectEvent::Write,
            SoundPreset::Down => EffectEvent::Drop,
            SoundPreset::Pad => EffectEvent::Press,
            SoundPreset::Gate => EffectEvent::Knock,
            SoundPreset::Drawer => EffectEvent::Slide,
            SoundPreset::Tap => EffectEvent::Hit,
            SoundPreset::Click => EffectEvent::Press,
            SoundPreset::Page => EffectEvent::Slide,
            SoundPreset::Whoosh => EffectEvent::Whoosh,
            SoundPreset::Pop => EffectEvent::Pop,
            SoundPreset::Tick => EffectEvent::Tick,
        }
    }

    pub fn default_material(self) -> Material {
        match self {
            SoundPreset::Label | SoundPreset::Slide | SoundPreset::Strip | SoundPreset::Page => {
                Material::Paper
            }
            SoundPreset::Cut | SoundPreset::Tick => Material::Metal,
            SoundPreset::Pencil
            | SoundPreset::Down
            | SoundPreset::Gate
            | SoundPreset::Drawer
            | SoundPreset::Tap => Material::Wood,
            SoundPreset::Pad => Material::Soft,
            SoundPreset::Click => Material::Plastic,
            SoundPreset::Whoosh | SoundPreset::Pop => Material::Air,
        }
    }

    pub fn default_size(self) -> Size {
        match self {
            SoundPreset::Strip
            | SoundPreset::Click
            | SoundPreset::Pop
            | SoundPreset::Tick
            | SoundPreset::Tap => Size::Small,
            SoundPreset::Gate | SoundPreset::Drawer => Size::Large,
            _ => Size::Medium,
        }
    }

    pub fn stretched(self) -> bool {
        matches!(
            self,
            SoundPreset::Slide
                | SoundPreset::Pencil
                | SoundPreset::Drawer
                | SoundPreset::Page
                | SoundPreset::Whoosh
        )
    }

    pub fn default_seconds(self) -> f64 {
        match self {
            SoundPreset::Label => 0.22,
            SoundPreset::Slide => 0.45,
            SoundPreset::Strip => 0.18,
            SoundPreset::Cut => 0.30,
            SoundPreset::Pencil => 1.50,
            SoundPreset::Down => 0.14,
            SoundPreset::Pad => 0.15,
            SoundPreset::Gate => 0.45,
            SoundPreset::Drawer => 0.75,
            SoundPreset::Tap => 0.12,
            SoundPreset::Click => 0.10,
            SoundPreset::Page => 0.70,
            SoundPreset::Whoosh => 0.60,
            SoundPreset::Pop => 0.10,
            SoundPreset::Tick => 0.06,
        }
    }

    pub fn heard(self) -> &'static str {
        match self {
            SoundPreset::Label => "a sticker slapped on paper",
            SoundPreset::Slide => "a sheet of paper pushed over a mat",
            SoundPreset::Strip => "a small strip of paper moved",
            SoundPreset::Cut => "a knife drawn along a ruler",
            SoundPreset::Pencil => "a pencil writing",
            SoundPreset::Down => "a pencil laid down",
            SoundPreset::Pad => "a finger pressing a soft pad",
            SoundPreset::Gate => "a wooden bar lifting",
            SoundPreset::Drawer => "a wooden drawer sliding open",
            SoundPreset::Tap => "a fingertip tapping wood",
            SoundPreset::Click => "a key pressed",
            SoundPreset::Page => "a page turning",
            SoundPreset::Whoosh => "soft air passing",
            SoundPreset::Pop => "a small cork popping",
            SoundPreset::Tick => "a clock ticking once",
        }
    }

    pub fn presets_map() -> BTreeMap<String, Map<String, Value>> {
        let mut out = BTreeMap::new();
        for p in Self::ALL {
            let mut m = Map::new();
            m.insert("preset".to_owned(), json!(p.name()));
            m.insert("event".to_owned(), json!(p.event()));
            m.insert("material".to_owned(), json!(p.default_material()));
            m.insert("size".to_owned(), json!(p.default_size()));
            m.insert("defaultSeconds".to_owned(), json!(p.default_seconds()));
            m.insert("stretched".to_owned(), json!(p.stretched()));
            out.insert(p.name().to_owned(), m);
        }
        out
    }
}

/// Physical or interface sound event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum EffectEvent {
    Hit,
    Press,
    Slide,
    Tear,
    Whoosh,
    Pop,
    Tick,
    Rise,
    Fall,
    Success,
    Error,
    Notice,
    Write,
    Cut,
    Knock,
    Drop,
    Hum,
    Rain,
    Wind,
    Room,
}

impl EffectEvent {
    pub fn name(self) -> &'static str {
        match self {
            EffectEvent::Hit => "hit",
            EffectEvent::Press => "press",
            EffectEvent::Slide => "slide",
            EffectEvent::Tear => "tear",
            EffectEvent::Whoosh => "whoosh",
            EffectEvent::Pop => "pop",
            EffectEvent::Tick => "tick",
            EffectEvent::Rise => "rise",
            EffectEvent::Fall => "fall",
            EffectEvent::Success => "success",
            EffectEvent::Error => "error",
            EffectEvent::Notice => "notice",
            EffectEvent::Write => "write",
            EffectEvent::Cut => "cut",
            EffectEvent::Knock => "knock",
            EffectEvent::Drop => "drop",
            EffectEvent::Hum => "hum",
            EffectEvent::Rain => "rain",
            EffectEvent::Wind => "wind",
            EffectEvent::Room => "room",
        }
    }

    pub fn is_continuous(self) -> bool {
        matches!(
            self,
            EffectEvent::Hum | EffectEvent::Rain | EffectEvent::Wind | EffectEvent::Room
        )
    }

    pub fn accepts_seconds(self) -> bool {
        matches!(
            self,
            EffectEvent::Slide
                | EffectEvent::Tear
                | EffectEvent::Whoosh
                | EffectEvent::Rise
                | EffectEvent::Fall
                | EffectEvent::Success
                | EffectEvent::Error
                | EffectEvent::Notice
                | EffectEvent::Write
                | EffectEvent::Hum
                | EffectEvent::Rain
                | EffectEvent::Wind
                | EffectEvent::Room
        )
    }

    pub fn default_material(self) -> Material {
        match self {
            EffectEvent::Hit | EffectEvent::Knock | EffectEvent::Drop => Material::Wood,
            EffectEvent::Press => Material::Plastic,
            EffectEvent::Slide | EffectEvent::Tear | EffectEvent::Write => Material::Paper,
            EffectEvent::Whoosh | EffectEvent::Wind | EffectEvent::Room | EffectEvent::Pop => {
                Material::Air
            }
            EffectEvent::Tick | EffectEvent::Cut | EffectEvent::Hum => Material::Metal,
            EffectEvent::Success | EffectEvent::Notice | EffectEvent::Rise | EffectEvent::Fall => {
                Material::Glass
            }
            EffectEvent::Error => Material::Soft,
            EffectEvent::Rain => Material::Water,
        }
    }

    pub fn default_seconds(self) -> f64 {
        match self {
            EffectEvent::Hit | EffectEvent::Knock => 0.16,
            EffectEvent::Press | EffectEvent::Pop => 0.10,
            EffectEvent::Slide => 0.50,
            EffectEvent::Tear => 0.55,
            EffectEvent::Whoosh => 0.60,
            EffectEvent::Tick => 0.06,
            EffectEvent::Rise | EffectEvent::Fall => 0.80,
            EffectEvent::Success => 0.55,
            EffectEvent::Error => 0.35,
            EffectEvent::Notice => 0.42,
            EffectEvent::Write => 1.50,
            EffectEvent::Cut => 0.30,
            EffectEvent::Drop => 0.18,
            EffectEvent::Hum | EffectEvent::Rain | EffectEvent::Wind | EffectEvent::Room => 2.50,
        }
    }

    pub fn is_percussive_head(self) -> bool {
        matches!(
            self,
            EffectEvent::Hit
                | EffectEvent::Press
                | EffectEvent::Pop
                | EffectEvent::Tick
                | EffectEvent::Knock
                | EffectEvent::Drop
                | EffectEvent::Success
                | EffectEvent::Error
                | EffectEvent::Notice
        )
    }
}

/// Physical material shaping resonant partials, damping, and spectral tilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Material {
    Paper,
    Card,
    Wood,
    Metal,
    Glass,
    Stone,
    Plastic,
    Soft,
    Water,
    Air,
}

impl Material {
    pub fn name(self) -> &'static str {
        match self {
            Material::Paper => "paper",
            Material::Card => "card",
            Material::Wood => "wood",
            Material::Metal => "metal",
            Material::Glass => "glass",
            Material::Stone => "stone",
            Material::Plastic => "plastic",
            Material::Soft => "soft",
            Material::Water => "water",
            Material::Air => "air",
        }
    }

    /// `(pitch_factor, decay_factor, brightness_factor)` for physical synthesis.
    pub fn factors(self) -> (f64, f64, f64) {
        match self {
            Material::Paper => (1.15, 0.78, 1.25),
            Material::Card => (0.90, 0.95, 0.95),
            Material::Wood => (0.78, 1.15, 0.80),
            Material::Metal => (1.35, 1.65, 1.40),
            Material::Glass => (1.55, 1.85, 1.50),
            Material::Stone => (0.68, 0.90, 0.75),
            Material::Plastic => (1.10, 0.82, 1.10),
            Material::Soft => (0.65, 0.65, 0.55),
            Material::Water => (1.05, 1.10, 1.15),
            Material::Air => (1.00, 1.00, 1.00),
        }
    }
}

/// Physical size of the sounding object or scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Tiny,
    Small,
    Medium,
    Large,
    Huge,
}

impl Size {
    /// `(pitch_multiplier, decay_multiplier)`.
    pub fn factors(self) -> (f64, f64) {
        match self {
            Size::Tiny => (1.60, 0.60),
            Size::Small => (1.28, 0.78),
            Size::Medium => (1.00, 1.00),
            Size::Large => (0.72, 1.30),
            Size::Huge => (0.48, 1.65),
        }
    }
}

/// Physical force / energy of the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Force {
    Light,
    Medium,
    Hard,
}

impl Force {
    /// `(brightness_multiplier, transient_punch, roughness_boost)`.
    pub fn factors(self) -> (f64, f64, f64) {
        match self {
            Force::Light => (0.78, 0.65, 0.0),
            Force::Medium => (1.00, 1.00, 0.05),
            Force::Hard => (1.30, 1.45, 0.18),
        }
    }
}

/// The JSON brief of `sound.effect`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EffectBrief {
    /// Short title of what happens.
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub title: String,
    /// What happens (`hit`, `press`, `slide`, `tear`, `whoosh`, `pop`, `tick`, `rise`, `fall`,
    /// `success`, `error`, `notice`, `hum`, `rain`, `wind`, `room`, ...); optional when `order.preset` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<EffectEvent>,
    /// What it is made of (`paper`, `card`, `wood`, `metal`, `glass`, `stone`, `plastic`, `soft`, `water`, `air`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Material>,
    /// Physical scale (`tiny`, `small`, `medium`, `large`, `huge`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
    /// Action energy (`light`, `medium`, `hard`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<Force>,
    /// Length in seconds, only for events/presets where length makes sense.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Seamless loop without an audible seam (for `hum`, `rain`, `wind`, `room`).
    #[serde(rename = "loop", default, skip_serializing_if = "std::ops::Not::not")]
    pub loop_seam: bool,
    /// Slightly different takes (`1..=6`; defaults to `1` for loops, `3` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 6))]
    pub takes: Option<u8>,
    /// Seed governing take variation (`0` when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Optional custom text alternative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    pub rights: Rights,
}

/// Validated, preset-resolved parameters for `sound.effect`.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedEffect {
    pub title: String,
    pub preset: Option<SoundPreset>,
    pub event: EffectEvent,
    pub material: Material,
    pub size: Size,
    pub force: Force,
    pub explicit_seconds: Option<f64>,
    pub default_seconds: f64,
    pub stretched: bool,
    pub loop_seam: bool,
    pub explicit_takes: Option<u8>,
    pub takes: u8,
    pub seed: u64,
    pub alt: Option<String>,
    pub rights: Rights,
}

impl EffectBrief {
    pub fn from_map(map: &Map<String, Value>) -> Result<EffectBrief> {
        serde_json::from_value(Value::Object(map.clone()))
            .map_err(|e| Refusal::invalid(format!("brief: {e}")))
    }

    pub fn resolve(
        map: &Map<String, Value>,
        preset_map: Option<&Map<String, Value>>,
    ) -> Result<ResolvedEffect> {
        let brief = Self::from_map(map)?;
        let mut faults = Vec::new();
        if brief.title.trim().is_empty() {
            faults.push("brief.title: must not be blank".to_owned());
        }
        check_rights(&brief.rights, &mut faults);
        if brief.alt.as_ref().is_some_and(|a| a.trim().is_empty()) {
            faults.push("brief.alt: must not be blank when provided".to_owned());
        }

        let preset = preset_map
            .and_then(|m| m.get("preset"))
            .and_then(Value::as_str)
            .and_then(SoundPreset::parse);

        let event = match (preset, brief.event) {
            (Some(p), Some(ev)) if ev != p.event() => {
                faults.push(format!(
                    "brief.event: {:?} conflicts with order.preset {:?} (which expects {:?})",
                    ev.name(),
                    p.name(),
                    p.event().name()
                ));
                Some(p.event())
            }
            (Some(p), _) => Some(p.event()),
            (None, Some(ev)) => Some(ev),
            (None, None) => {
                faults.push(
                    "brief.event: required when order.preset is not set (hit, press, slide, tear, whoosh, pop, tick, rise, fall, success, error, notice, hum, rain, wind, room)".to_owned(),
                );
                None
            }
        };

        let stretched = match (preset, event) {
            (Some(p), None) => p.stretched(),
            (Some(p), Some(ev)) if ev == p.event() => p.stretched(),
            (_, Some(ev)) => ev.accepts_seconds(),
            (None, None) => false,
        };

        if let Some(ev) = event
            && brief.loop_seam
            && !ev.is_continuous()
        {
            faults.push(format!(
                "brief.loop: loop: true applies to continuous sounds (hum, rain, wind, room), not {:?}",
                ev.name()
            ));
        }

        let takes = brief.takes.unwrap_or(if brief.loop_seam { 1 } else { 3 });
        if !(1..=6).contains(&takes) {
            faults.push("brief.takes: must be between 1 and 6".to_owned());
        }

        if let Some(sec) = brief.seconds {
            if event.is_some() && !stretched {
                let name = preset.map_or_else(
                    || event.map_or("sound", EffectEvent::name),
                    SoundPreset::name,
                );
                faults.push(format!(
                    "brief.seconds: {name} has a fixed physical length; omit seconds or use a stretched/continuous event"
                ));
            } else if !sec.is_finite() || sec < 0.05 || sec > 30.0 {
                faults.push(
                    "brief.seconds: must be finite and between 0.05 and 30.0 seconds".to_owned(),
                );
            } else {
                let samples = crate::synth::samples(sec) * 2;
                if samples < 6 || !crate::facts::fits_pcm24_samples(samples) {
                    faults.push(
                        "brief.seconds: outside what a 48 kHz 24-bit WAV file holds".to_owned(),
                    );
                }
            }
        }

        if !faults.is_empty() {
            return Err(Refusal::invalid(faults.join("; ")));
        }

        let ev = event.expect("checked");
        let default_seconds = match preset {
            Some(p) if ev == p.event() => p.default_seconds(),
            _ => ev.default_seconds(),
        };
        let material = brief.material.unwrap_or_else(|| match preset {
            Some(p) => p.default_material(),
            None => ev.default_material(),
        });
        let size = brief
            .size
            .unwrap_or_else(|| preset.map_or(Size::Medium, SoundPreset::default_size));
        let force = brief.force.unwrap_or(Force::Medium);

        Ok(ResolvedEffect {
            title: brief.title,
            preset,
            event: ev,
            material,
            size,
            force,
            explicit_seconds: brief.seconds,
            default_seconds,
            stretched,
            loop_seam: brief.loop_seam,
            explicit_takes: brief.takes,
            takes,
            seed: brief.seed.unwrap_or(0),
            alt: brief.alt,
            rights: brief.rights,
        })
    }
}

/// Musical voice for `sound.jingle` notes or motifs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Voice {
    Bell,
    Marimba,
    Pluck,
    Piano,
    Brass,
    Pad,
    Bass,
    Chime,
    Synth,
}

impl Voice {
    pub fn name(self) -> &'static str {
        match self {
            Voice::Bell => "bell",
            Voice::Marimba => "marimba",
            Voice::Pluck => "pluck",
            Voice::Piano => "piano",
            Voice::Brass => "brass",
            Voice::Pad => "pad",
            Voice::Bass => "bass",
            Voice::Chime => "chime",
            Voice::Synth => "synth",
        }
    }
}

/// Mood for algorithmic motif generation in `sound.jingle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum JingleMood {
    Bright,
    Calm,
    Warm,
    Playful,
    Serious,
    Urgent,
    Resolved,
    Curious,
}

impl JingleMood {
    pub fn name(self) -> &'static str {
        match self {
            JingleMood::Bright => "bright",
            JingleMood::Calm => "calm",
            JingleMood::Warm => "warm",
            JingleMood::Playful => "playful",
            JingleMood::Serious => "serious",
            JingleMood::Urgent => "urgent",
            JingleMood::Resolved => "resolved",
            JingleMood::Curious => "curious",
        }
    }
}

/// One note in explicit-note `sound.jingle` mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JingleNote {
    /// Scientific pitch notation (`C1` to `B7`, e.g. `"C4"`, `"F#4"`, `"Bb3"`).
    #[schemars(length(min = 2), regex(pattern = r"^[A-G][#b]?[1-7]$"))]
    pub pitch: String,
    /// Onset time in seconds (`[0.0, 10.0)`).
    #[schemars(range(min = 0.0, max = 9.96))]
    pub start: f64,
    /// Note duration in seconds (`[0.04, 10.0]`).
    #[schemars(range(min = 0.04, max = 10.0))]
    pub length: f64,
    pub voice: Voice,
    /// Optional note velocity (`0.1..=1.0`, default `0.8`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.1, max = 1.0))]
    pub velocity: Option<f64>,
}

/// Brief for `sound.jingle` (1 to 10 s musical mark).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JingleBrief {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub title: String,
    /// Explicit note list (`pitch`, `start`, `length`, `voice`); omit when using `mood`/`tempo`/`seconds`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<JingleNote>>,
    /// Mood for motif generation when `notes` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mood: Option<JingleMood>,
    /// Pulse tempo in BPM (`40..=220`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 40.0, max = 220.0))]
    pub tempo: Option<f64>,
    /// Total duration in seconds (`1.0..=10.0`). Required in motif mode; optional in `notes` mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1.0, max = 10.0))]
    pub seconds: Option<f64>,
    /// Optional tonal centre and mode (e.g. `"D major"`, `"C minor"`, `"D dorian"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Optional lead voice in motif mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Voice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    pub rights: Rights,
}

impl JingleBrief {
    pub fn from_map(map: &Map<String, Value>) -> Result<JingleBrief> {
        let brief: JingleBrief = serde_json::from_value(Value::Object(map.clone()))
            .map_err(|e| Refusal::invalid(format!("brief: {e}")))?;
        brief.check()?;
        Ok(brief)
    }

    pub fn check(&self) -> Result<()> {
        let mut faults = Vec::new();
        if self.title.trim().is_empty() {
            faults.push("brief.title: must not be blank".to_owned());
        }
        check_rights(&self.rights, &mut faults);
        if self.alt.as_ref().is_some_and(|a| a.trim().is_empty()) {
            faults.push("brief.alt: must not be blank when provided".to_owned());
        }
        if let Some(k) = &self.key
            && let Err(msg) = parse_musical_key(k)
        {
            faults.push(format!("brief.key: {msg}"));
        }
        if let Some(t) = self.tempo
            && (!t.is_finite() || !(40.0..=220.0).contains(&t))
        {
            faults.push("brief.tempo: must be between 40 and 220 BPM".to_owned());
        }
        if let Some(sec) = self.seconds
            && (!sec.is_finite() || !(1.0..=10.0).contains(&sec))
        {
            faults.push("brief.seconds: jingles must be between 1.0 and 10.0 seconds".to_owned());
        }

        match &self.notes {
            Some(notes) => {
                if self.mood.is_some() {
                    faults.push(
                        "brief.mood: omit mood when brief.notes gives explicit notes".to_owned(),
                    );
                }
                if self.voice.is_some() {
                    faults.push(
                        "brief.voice: set voice per item inside brief.notes when using explicit notes"
                            .to_owned(),
                    );
                }
                if notes.is_empty() {
                    faults.push("brief.notes: must contain at least one note".to_owned());
                }
                let mut max_end = 0.0_f64;
                for (i, n) in notes.iter().enumerate() {
                    if let Err(msg) = parse_pitch_midi(&n.pitch) {
                        faults.push(format!("brief.notes[{i}].pitch: {msg}"));
                    }
                    if !n.start.is_finite() || n.start < 0.0 || n.start >= 10.0 {
                        faults.push(format!(
                            "brief.notes[{i}].start: must be in [0.0, 10.0) seconds"
                        ));
                    }
                    if !n.length.is_finite() || n.length < 0.04 || n.length > 10.0 {
                        faults.push(format!(
                            "brief.notes[{i}].length: must be in [0.04, 10.0] seconds"
                        ));
                    }
                    if let Some(vel) = n.velocity
                        && (!vel.is_finite() || !(0.1..=1.0).contains(&vel))
                    {
                        faults.push(format!("brief.notes[{i}].velocity: must be in [0.1, 1.0]"));
                    }
                    if n.start.is_finite() && n.length.is_finite() {
                        max_end = max_end.max(n.start + n.length);
                    }
                }
                if max_end > 10.0 {
                    faults.push(format!(
                        "brief.notes: notes end at {max_end:.2}s, exceeding 10.0s jingle limit"
                    ));
                }
                if let Some(sec) = self.seconds
                    && max_end > sec + 0.05
                {
                    faults.push(format!(
                        "brief.seconds: {sec:.2}s is shorter than the last note ending at {max_end:.2}s"
                    ));
                }
                if let Some(key_str) = &self.key
                    && let Ok(parsed_key) = parse_musical_key(key_str)
                    && parsed_key.mode != Mode::Atonal
                    && !notes.is_empty()
                {
                    let scale = parsed_key.mode.scale();
                    let in_key = notes
                        .iter()
                        .filter_map(|n| parse_pitch_midi(&n.pitch).ok())
                        .filter(|&midi| {
                            let rel = (midi % 12 + 12 - parsed_key.tonic_pc) % 12;
                            scale.contains(&rel)
                        })
                        .count();
                    if in_key == 0 {
                        faults.push(format!(
                            "brief.notes / brief.key: no explicit notes belong to {key_str:?}"
                        ));
                    }
                }
            }
            None => {
                if self.mood.is_none() {
                    faults.push(
                        "brief.mood: required when brief.notes is omitted (bright, calm, warm, playful, serious, urgent, resolved, curious)".to_owned(),
                    );
                }
                // `brief.tempo` and `brief.seconds` may be supplied by `cdsz` when omitted in motif mode;
                // `assemble_jingle` refuses if neither provides them.
            }
        }

        if faults.is_empty() {
            Ok(())
        } else {
            Err(Refusal::invalid(faults.join("; ")))
        }
    }

    pub fn duration_seconds(&self) -> f64 {
        if let Some(sec) = self.seconds {
            return sec.clamp(1.0, 10.0);
        }
        let max_end = self
            .notes
            .as_ref()
            .map(|notes| {
                notes
                    .iter()
                    .map(|n| n.start + n.length)
                    .fold(0.0_f64, f64::max)
            })
            .unwrap_or(2.0);
        (max_end + 0.35).clamp(1.0, 10.0)
    }
}

/// Parses scientific pitch notation (`C1`..`B7`, e.g. `"C4"`, `"F#4"`, `"Bb3"`) to MIDI note number.
pub fn parse_pitch_midi(pitch: &str) -> std::result::Result<u8, String> {
    let s = pitch.trim();
    let bytes = s.as_bytes();
    if bytes.len() < 2 {
        return Err(format!(
            "invalid pitch {pitch:?}; write e.g. \"C4\", \"F#4\", or \"Bb3\""
        ));
    }
    let base = match bytes[0] {
        b'C' => 0_i32,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => {
            return Err(format!(
                "invalid note letter in {pitch:?}; expected A..G followed by octave (e.g. \"C4\")"
            ));
        }
    };
    let (acc, oct_str) = match bytes.get(1) {
        Some(b'#') => (1_i32, &s[2..]),
        Some(b'b') => (-1_i32, &s[2..]),
        _ => (0_i32, &s[1..]),
    };
    let octave: i32 = oct_str
        .parse()
        .map_err(|_| format!("invalid octave in {pitch:?}; expected 1..=7"))?;
    if !(1..=7).contains(&octave) {
        return Err(format!("pitch {pitch:?} octave must be between 1 and 7"));
    }
    let midi = (octave + 1) * 12 + base + acc;
    Ok(midi as u8)
}

pub fn midi_to_hz(midi: u8) -> f64 {
    440.0 * crate::math::pow2((f64::from(midi) - 69.0) / 12.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
    Dorian,
    Mixolydian,
    Lydian,
    Phrygian,
    Atonal,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Major => "major",
            Mode::Minor => "minor",
            Mode::Dorian => "dorian",
            Mode::Mixolydian => "mixolydian",
            Mode::Lydian => "lydian",
            Mode::Phrygian => "phrygian",
            Mode::Atonal => "atonal",
        }
    }

    /// Semitone offsets of the scale from the tonic.
    pub fn scale(self) -> &'static [u8] {
        match self {
            Mode::Major => &[0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Mode::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Mode::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Mode::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Mode::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Mode::Atonal => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MusicalKey {
    pub tonic_pc: u8,
    pub tonic_name: &'static str,
    pub mode: Mode,
}

impl Serialize for MusicalKey {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let text = if self.mode == Mode::Atonal {
            "atonal".to_owned()
        } else {
            format!("{} {}", self.tonic_name, self.mode.name())
        };
        serializer.serialize_str(&text)
    }
}

impl<'de> Deserialize<'de> for MusicalKey {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_musical_key(&raw).map_err(serde::de::Error::custom)
    }
}

pub fn parse_musical_key(raw: &str) -> std::result::Result<MusicalKey, String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("atonal") {
        return Ok(MusicalKey {
            tonic_pc: 0,
            tonic_name: "C",
            mode: Mode::Atonal,
        });
    }
    let mut parts = trimmed.split_whitespace();
    let tonic_str = parts
        .next()
        .ok_or_else(|| "key must name tonic and mode (e.g. \"D major\")".to_owned())?;
    let mode_str = parts.next().unwrap_or("major");
    if parts.next().is_some() {
        return Err(format!("unexpected extra word in key {raw:?}"));
    }
    let (tonic_pc, tonic_name) = match tonic_str.to_ascii_lowercase().as_str() {
        "c" => (0, "C"),
        "c#" | "db" => (1, "C#"),
        "d" => (2, "D"),
        "d#" | "eb" => (3, "Eb"),
        "e" => (4, "E"),
        "f" => (5, "F"),
        "f#" | "gb" => (6, "F#"),
        "g" => (7, "G"),
        "g#" | "ab" => (8, "Ab"),
        "a" => (9, "A"),
        "a#" | "bb" => (10, "Bb"),
        "b" => (11, "B"),
        _ => {
            return Err(format!(
                "unknown tonic {tonic_str:?} in key {raw:?}; expected C..B with optional #/b"
            ));
        }
    };
    let mode = match mode_str.to_ascii_lowercase().as_str() {
        "major" | "maj" => Mode::Major,
        "minor" | "min" => Mode::Minor,
        "dorian" => Mode::Dorian,
        "mixolydian" => Mode::Mixolydian,
        "lydian" => Mode::Lydian,
        "phrygian" => Mode::Phrygian,
        _ => {
            return Err(format!(
                "unknown mode {mode_str:?} in key {raw:?}; expected major, minor, dorian, mixolydian, lydian, or phrygian"
            ));
        }
    };
    Ok(MusicalKey {
        tonic_pc,
        tonic_name,
        mode,
    })
}

pub fn schema_for(kind: &str) -> Result<Value> {
    match kind {
        KIND_EFFECT => {
            let mut s = schemars::schema_for!(EffectBrief).to_value();
            s["properties"]["seconds"]["minimum"] = json!(0.05);
            s["properties"]["seconds"]["maximum"] = json!(30.0);
            s["$defs"]["Rights"]["properties"]["territories"]["items"] =
                json!({ "type": "string", "minLength": 1, "pattern": r"\S" });
            Ok(s)
        }
        KIND_JINGLE => {
            let mut s = schemars::schema_for!(JingleBrief).to_value();
            s["$defs"]["Rights"]["properties"]["territories"]["items"] =
                json!({ "type": "string", "minLength": 1, "pattern": r"\S" });
            s["$defs"]["JingleNote"]["properties"]["start"]["minimum"] = json!(0.0);
            s["$defs"]["JingleNote"]["properties"]["length"]["minimum"] = json!(0.04);
            Ok(s)
        }
        _ => Err(Refusal::invalid(format!(
            "unknown kind {kind:?}; expected {KIND_EFFECT:?} or {KIND_JINGLE:?}"
        ))),
    }
}

pub fn schema_files() -> Vec<(&'static str, String)> {
    [KIND_EFFECT, KIND_JINGLE]
        .into_iter()
        .map(|k| {
            let name = match k {
                KIND_EFFECT => "sound.effect.brief.json",
                KIND_JINGLE => "sound.jingle.brief.json",
                _ => unreachable!(),
            };
            let text = format!("{:#}\n", schema_for(k).expect("valid schema"));
            (name, text)
        })
        .collect()
}
