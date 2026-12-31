//! Resolved `cdsz` sound description and `"cgsz-neutral-dry"` neutral fallback.

use std::collections::BTreeMap;

use cgs::Result;
use cgs::descriptions::{EntryView, MadeNotFollowed};
use cgs::door::Usual;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::brief::{MusicalKey, parse_musical_key};
use crate::usual;

/// Stands in the record where no `cdsz` entry was given and the usual values counted.
pub const NEUTRAL_SOUND_NAME: &str = "cgsz-neutral-dry";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundKindRole {
    Effect,
    Ui,
    Ambience,
    Stinger,
    Logo,
    Bed,
    Music,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundOrigin {
    Acoustic,
    Electronic,
    Hybrid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimbreTrait {
    Warm,
    Bright,
    Dark,
    Soft,
    Hard,
    Smooth,
    Rough,
    Deep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackShape {
    Immediate,
    Gentle,
    Swell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReleaseShape {
    CleanStop,
    RingOut,
    FadeOut,
    Loop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContourShape {
    Steady,
    Rising,
    Falling,
    Arch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariationMode {
    Single,
    Varied,
    Stepped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DensityLevel {
    Sparse,
    Moderate,
    Dense,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RegisterBand {
    Sub,
    Low,
    Mid,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GrooveSpec {
    pub straight: bool,
    pub swung: bool,
    pub syncopated: bool,
    pub driving: bool,
    pub unpulsed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpaceKind {
    Dry,
    Intimate,
    Hall,
    Vast,
    Outdoor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StereoWidth {
    Mono,
    Focused,
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistanceKind {
    Close,
    Mid,
    Far,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DynamicsMode {
    Flat,
    Controlled,
    Wide,
}

pub(crate) mod serde_nf {
    use cgs::descriptions::MadeNotFollowed;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value;

    #[derive(Serialize, Deserialize)]
    struct Wire {
        category: String,
        field: String,
        value: Value,
        reason: String,
    }

    pub fn serialize<S: Serializer>(
        items: &[MadeNotFollowed],
        s: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let wires: Vec<Wire> = items
            .iter()
            .map(|n| Wire {
                category: n.category.clone(),
                field: n.field.clone(),
                value: n.value.clone(),
                reason: n.reason.clone(),
            })
            .collect();
        wires.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<Vec<MadeNotFollowed>, D::Error> {
        let wires = Vec::<Wire>::deserialize(d)?;
        Ok(wires
            .into_iter()
            .map(|w| MadeNotFollowed {
                category: w.category,
                field: w.field,
                value: w.value,
                reason: w.reason,
            })
            .collect())
    }
}

/// Complete resolved sound styling parameters from `cdsz` (or `cgsz-neutral-dry`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResolvedSoundStyle {
    pub has_entry: bool,
    pub description_name: String,
    pub raw_values: BTreeMap<String, Value>,
    pub used_fields: BTreeMap<String, Vec<String>>,
    #[serde(with = "serde_nf")]
    pub not_followed: Vec<MadeNotFollowed>,
    pub kind_role: Option<SoundKindRole>,
    pub origin: SoundOrigin,
    pub timbre: Vec<TimbreTrait>,
    pub duration_range: Option<(f64, f64)>,
    pub attack: Option<AttackShape>,
    pub release: Option<ReleaseShape>,
    pub contour: Option<ContourShape>,
    pub variation: Option<VariationMode>,
    pub density: DensityLevel,
    pub register: Vec<RegisterBand>,
    pub tempo_bpm: Option<f64>,
    pub meter: Option<(u8, u8)>,
    pub meter_free: bool,
    pub groove: GrooveSpec,
    pub key: Option<MusicalKey>,
    pub space: SpaceKind,
    pub stereo_width: StereoWidth,
    pub distance: DistanceKind,
    pub loudness_lufs: Option<f64>,
    pub dynamics: DynamicsMode,
}

impl ResolvedSoundStyle {
    /// Where an order starts that nobody described, from this generator's own copy.
    pub fn neutral() -> Self {
        Self::from_usual(usual::copy())
    }

    /// Where every order starts: what `cds` calls usual, read by the code that reads a described
    /// entry, first from this generator's copy and then from the door's answer.
    pub fn from_usual(door: &Usual) -> Self {
        let mut s = Self::empty();
        for usual in [usual::copy(), door] {
            // Read as for a jingle: an effect takes no pulse, and the usual one would be lost here.
            s.read(&usual.entry("sound"), true, false);
        }
        // Nobody asked for any of it, so nothing of it is followed.
        s.has_entry = false;
        s.description_name = NEUTRAL_SOUND_NAME.to_owned();
        s.raw_values.clear();
        s.used_fields.clear();
        s.not_followed.clear();
        s
    }

    /// Before anything is read. The values only fill the type.
    fn empty() -> Self {
        Self {
            has_entry: false,
            description_name: NEUTRAL_SOUND_NAME.to_owned(),
            raw_values: BTreeMap::new(),
            used_fields: BTreeMap::new(),
            not_followed: Vec::new(),
            kind_role: None,
            origin: SoundOrigin::Acoustic,
            timbre: Vec::new(),
            duration_range: None,
            attack: None,
            release: None,
            contour: None,
            variation: None,
            density: DensityLevel::Moderate,
            register: Vec::new(),
            tempo_bpm: None,
            meter: None,
            meter_free: false,
            groove: GrooveSpec::default(),
            key: None,
            space: SpaceKind::Dry,
            stereo_width: StereoWidth::Mono,
            distance: DistanceKind::Close,
            loudness_lufs: None,
            dynamics: DynamicsMode::Wide,
        }
    }

    pub fn channels(&self) -> u16 {
        match self.stereo_width {
            StereoWidth::Mono => 1,
            StereoWidth::Focused | StereoWidth::Wide => 2,
        }
    }

    /// Resolves `Make::entries` for `sound.effect` (`is_jingle = false`) or `sound.jingle` (`is_jingle = true`),
    /// stripping any `<category>.<field>` excluded by the active tool's `[uses.less_far]`.
    pub fn from_make(
        entries: &BTreeMap<String, EntryView>,
        tool: Option<&cgs::tools::ToolCall<'_>>,
        is_jingle: bool,
        is_continuous: bool,
        usual: &Usual,
    ) -> Result<Self> {
        let Some(tc) = tool else {
            return Self::from_entries_with_usual(entries, is_jingle, is_continuous, usual);
        };
        let less_far = &tc.spec().uses.less_far;
        if less_far.is_empty() {
            return Self::from_entries_with_usual(entries, is_jingle, is_continuous, usual);
        }
        let filtered: BTreeMap<String, EntryView> = entries
            .iter()
            .map(|(cat, view)| {
                let mut view = view.clone();
                view.fields
                    .retain(|f| !less_far.contains_key(&format!("{cat}.{}", f.id)));
                for part in &mut view.parts {
                    part.fields
                        .retain(|f| !less_far.contains_key(&format!("{cat}.{}", f.id)));
                }
                (cat.clone(), view)
            })
            .collect();
        Self::from_entries_with_usual(&filtered, is_jingle, is_continuous, usual)
    }

    /// Resolves `Make::entries` for `sound.effect` (`is_jingle = false`) or `sound.jingle` (`is_jingle = true`).
    pub fn from_entries(
        entries: &BTreeMap<String, EntryView>,
        is_jingle: bool,
        is_continuous: bool,
    ) -> Result<Self> {
        Self::from_entries_with_usual(entries, is_jingle, is_continuous, usual::copy())
    }

    /// The same, from what the door says counts when nobody says anything.
    pub fn from_entries_with_usual(
        entries: &BTreeMap<String, EntryView>,
        is_jingle: bool,
        is_continuous: bool,
        usual: &Usual,
    ) -> Result<Self> {
        let mut s = Self::from_usual(usual);
        if let Some(entry) = entries.get("sound") {
            s.read(entry, is_jingle, is_continuous);
        }
        Ok(s)
    }

    /// Takes over what this entry says; what it leaves open stays as it is.
    fn read(&mut self, entry: &EntryView, is_jingle: bool, is_continuous: bool) {
        let s = self;
        s.has_entry = true;
        s.description_name = format!("sound:{}", entry.resolved);
        for f in &entry.fields {
            if let Some(v) = &f.value {
                s.raw_values.insert(f.id.clone(), v.clone());
            }
        }
        let mut used = Vec::new();
        let mut nf = Vec::new();

        let mut mark = |field: &str| {
            if !used.iter().any(|u| u == field) {
                used.push(field.to_owned());
            }
        };
        let mut reject = |field: &str, val: &Value, reason: &str| {
            nf.push(MadeNotFollowed {
                category: "sound".to_owned(),
                field: field.to_owned(),
                value: val.clone(),
                reason: reason.to_owned(),
            });
        };

        if let Some(val) = entry.value("kind") {
            match val.as_str() {
                Some("effect") => {
                    s.kind_role = Some(SoundKindRole::Effect);
                    mark("kind");
                }
                Some("ui") => {
                    s.kind_role = Some(SoundKindRole::Ui);
                    mark("kind");
                }
                Some("ambience") => {
                    s.kind_role = Some(SoundKindRole::Ambience);
                    mark("kind");
                }
                Some("stinger") => {
                    s.kind_role = Some(SoundKindRole::Stinger);
                    mark("kind");
                }
                Some("logo") => {
                    s.kind_role = Some(SoundKindRole::Logo);
                    mark("kind");
                }
                Some("bed") => {
                    s.kind_role = Some(SoundKindRole::Bed);
                    mark("kind");
                }
                Some("music") => {
                    s.kind_role = Some(SoundKindRole::Music);
                    mark("kind");
                }
                _ => reject("kind", val, "unrecognized sound kind role"),
            }
        }

        if let Some(val) = entry.value("origin") {
            match val.as_str() {
                Some("acoustic") => {
                    s.origin = SoundOrigin::Acoustic;
                    mark("origin");
                }
                Some("electronic") => {
                    s.origin = SoundOrigin::Electronic;
                    mark("origin");
                }
                Some("hybrid") => {
                    s.origin = SoundOrigin::Hybrid;
                    mark("origin");
                }
                _ => reject("origin", val, "expected acoustic, electronic, or hybrid"),
            }
        }

        if let Some(val) = entry.value("timbre") {
            let mut parsed = Vec::new();
            let mut unknown = false;
            if let Some(arr) = val.as_array() {
                for item in arr {
                    match item.as_str() {
                        Some("warm") => parsed.push(TimbreTrait::Warm),
                        Some("bright") => parsed.push(TimbreTrait::Bright),
                        Some("dark") => parsed.push(TimbreTrait::Dark),
                        Some("soft") => parsed.push(TimbreTrait::Soft),
                        Some("hard") => parsed.push(TimbreTrait::Hard),
                        Some("smooth") => parsed.push(TimbreTrait::Smooth),
                        Some("rough") => parsed.push(TimbreTrait::Rough),
                        Some("deep") => parsed.push(TimbreTrait::Deep),
                        _ => unknown = true,
                    }
                }
            } else {
                unknown = true;
            }
            if !parsed.is_empty() && !unknown {
                s.timbre = parsed;
                mark("timbre");
            } else {
                reject(
                    "timbre",
                    val,
                    "expected list from warm, bright, dark, soft, hard, smooth, rough, deep",
                );
            }
        }

        if let Some(val) = entry.value("duration") {
            if let Some(arr) = val.as_array()
                && arr.len() == 2
                && let (Some(lo), Some(hi)) = (arr[0].as_f64(), arr[1].as_f64())
                && lo.is_finite()
                && hi.is_finite()
                && lo > 0.0
                && hi >= lo
            {
                s.duration_range = Some((lo, hi));
                // `used` vs `not_followed` for duration is finalized in `finalize_duration`.
            } else {
                reject(
                    "duration",
                    val,
                    "expected [min, max] positive seconds range",
                );
            }
        }

        if let Some(val) = entry.value("attack") {
            match val.as_str() {
                Some("immediate") => {
                    s.attack = Some(AttackShape::Immediate);
                    mark("attack");
                }
                Some("gentle") => {
                    s.attack = Some(AttackShape::Gentle);
                    mark("attack");
                }
                Some("swell") => {
                    s.attack = Some(AttackShape::Swell);
                    mark("attack");
                }
                _ => reject("attack", val, "expected immediate, gentle, or swell"),
            }
        }

        if let Some(val) = entry.value("release") {
            match val.as_str() {
                Some("clean-stop") => {
                    s.release = Some(ReleaseShape::CleanStop);
                    mark("release");
                }
                Some("ring-out") => {
                    s.release = Some(ReleaseShape::RingOut);
                    mark("release");
                }
                Some("fade-out") => {
                    s.release = Some(ReleaseShape::FadeOut);
                    mark("release");
                }
                Some("loop") => {
                    if is_continuous {
                        s.release = Some(ReleaseShape::Loop);
                        mark("release");
                    } else {
                        reject(
                            "release",
                            val,
                            "loop release only applies to continuous sounds (hum, rain, wind, room)",
                        );
                    }
                }
                _ => reject(
                    "release",
                    val,
                    "expected clean-stop, ring-out, fade-out, or loop",
                ),
            }
        }

        if let Some(val) = entry.value("contour") {
            match val.as_str() {
                Some("steady") => {
                    s.contour = Some(ContourShape::Steady);
                    mark("contour");
                }
                Some("rising") => {
                    s.contour = Some(ContourShape::Rising);
                    mark("contour");
                }
                Some("falling") => {
                    s.contour = Some(ContourShape::Falling);
                    mark("contour");
                }
                Some("arch") => {
                    s.contour = Some(ContourShape::Arch);
                    mark("contour");
                }
                _ => reject("contour", val, "expected steady, rising, falling, or arch"),
            }
        }

        if let Some(val) = entry.value("variation") {
            match val.as_str() {
                Some("single") => {
                    s.variation = Some(VariationMode::Single);
                    mark("variation");
                }
                Some("varied") => {
                    s.variation = Some(VariationMode::Varied);
                    mark("variation");
                }
                Some("stepped") => {
                    s.variation = Some(VariationMode::Stepped);
                    mark("variation");
                }
                Some("coupled") => {
                    reject(
                        "variation",
                        val,
                        "offline WAV synthesis has no live picture speed or contact stream",
                    );
                }
                _ => reject(
                    "variation",
                    val,
                    "expected single, varied, stepped, or coupled",
                ),
            }
        }

        if let Some(val) = entry.value("density") {
            match val.as_str() {
                Some("sparse") => {
                    s.density = DensityLevel::Sparse;
                    mark("density");
                }
                Some("moderate") => {
                    s.density = DensityLevel::Moderate;
                    mark("density");
                }
                Some("dense") => {
                    s.density = DensityLevel::Dense;
                    mark("density");
                }
                _ => reject("density", val, "expected sparse, moderate, or dense"),
            }
        }

        if let Some(val) = entry.value("register") {
            let mut bands = Vec::new();
            let mut ok = true;
            if let Some(arr) = val.as_array() {
                for item in arr {
                    match item.as_str() {
                        Some("sub") => bands.push(RegisterBand::Sub),
                        Some("low") => bands.push(RegisterBand::Low),
                        Some("mid") => bands.push(RegisterBand::Mid),
                        Some("high") => bands.push(RegisterBand::High),
                        _ => ok = false,
                    }
                }
            } else {
                ok = false;
            }
            if ok && !bands.is_empty() {
                s.register = bands;
                mark("register");
            } else {
                reject("register", val, "expected list of sub, low, mid, high");
            }
        }

        if let Some(val) = entry.value("tempo") {
            if !is_jingle {
                reject(
                    "tempo",
                    val,
                    "unpulsed sound effect has no musical beat grid (use sound.jingle for tempo)",
                );
            } else if let Some(bpm) = val
                .as_f64()
                .filter(|b| b.is_finite() && (40.0..=220.0).contains(b))
            {
                s.tempo_bpm = Some(bpm);
                mark("tempo");
            } else {
                reject("tempo", val, "expected BPM in [40, 220]");
            }
        }

        if let Some(val) = entry.value("meter") {
            if !is_jingle {
                reject(
                    "meter",
                    val,
                    "unpulsed sound effect has no musical meter (use sound.jingle for meter)",
                );
            } else if let Some(m) = val.as_str() {
                if m.eq_ignore_ascii_case("free") {
                    s.meter_free = true;
                    mark("meter");
                } else if let Some((num, den)) = parse_meter(m) {
                    s.meter = Some((num, den));
                    mark("meter");
                } else {
                    reject(
                        "meter",
                        val,
                        "expected e.g. \"4/4\", \"3/4\", \"6/8\", or \"free\"",
                    );
                }
            } else {
                reject("meter", val, "expected meter string");
            }
        }

        if let Some(val) = entry.value("groove") {
            if !is_jingle {
                reject(
                    "groove",
                    val,
                    "unpulsed sound effect has no musical groove (use sound.jingle)",
                );
            } else if let Some(arr) = val.as_array()
                && !arr.is_empty()
            {
                let mut spec = GrooveSpec::default();
                let mut ok = true;
                for item in arr {
                    match item.as_str() {
                        Some("straight") => spec.straight = true,
                        Some("swung") => spec.swung = true,
                        Some("syncopated") => spec.syncopated = true,
                        Some("driving") => spec.driving = true,
                        Some("unpulsed") => spec.unpulsed = true,
                        _ => ok = false,
                    }
                }
                if !ok {
                    reject("groove", val, "unrecognized groove value");
                } else if spec.unpulsed && arr.len() > 1 {
                    reject(
                        "groove",
                        val,
                        "unpulsed groove must stand alone without other pulse modifiers",
                    );
                } else {
                    s.groove = spec;
                    mark("groove");
                }
            } else {
                reject("groove", val, "expected non-empty groove list");
            }
        }

        if let Some(val) = entry.value("key") {
            if let Some(raw) = val.as_str() {
                match parse_musical_key(raw) {
                    Ok(k) => {
                        s.key = Some(k);
                        mark("key");
                    }
                    Err(reason) => reject("key", val, &reason),
                }
            } else {
                reject("key", val, "expected musical key string");
            }
        }

        if let Some(val) = entry.value("vocals") {
            let list: Vec<&str> = val
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if list == ["none"] {
                mark("vocals");
            } else {
                reject(
                    "vocals",
                    val,
                    "cgsz generates instrumental and foley sounds only; sung vocals belong to cgsa/cdsv",
                );
            }
        }

        if let Some(val) = entry.value("space") {
            match val.as_str() {
                Some("dry") => {
                    s.space = SpaceKind::Dry;
                    mark("space");
                }
                Some("intimate") => {
                    s.space = SpaceKind::Intimate;
                    mark("space");
                }
                Some("hall") => {
                    s.space = SpaceKind::Hall;
                    mark("space");
                }
                Some("vast") => {
                    s.space = SpaceKind::Vast;
                    mark("space");
                }
                Some("outdoor") => {
                    s.space = SpaceKind::Outdoor;
                    mark("space");
                }
                _ => reject(
                    "space",
                    val,
                    "expected dry, intimate, hall, vast, or outdoor",
                ),
            }
        }

        if let Some(val) = entry.value("stereo-width") {
            match val.as_str() {
                Some("mono") => {
                    s.stereo_width = StereoWidth::Mono;
                    mark("stereo-width");
                }
                Some("focused") => {
                    s.stereo_width = StereoWidth::Focused;
                    mark("stereo-width");
                }
                Some("wide") => {
                    s.stereo_width = StereoWidth::Wide;
                    mark("stereo-width");
                }
                _ => reject("stereo-width", val, "expected mono, focused, or wide"),
            }
        }

        if let Some(val) = entry.value("distance") {
            match val.as_str() {
                Some("close") => {
                    s.distance = DistanceKind::Close;
                    mark("distance");
                }
                Some("mid") => {
                    s.distance = DistanceKind::Mid;
                    mark("distance");
                }
                Some("far") => {
                    s.distance = DistanceKind::Far;
                    mark("distance");
                }
                _ => reject("distance", val, "expected close, mid, or far"),
            }
        }

        if let Some(val) = entry.value("loudness") {
            if let Some(lufs) = val
                .as_f64()
                .filter(|v| v.is_finite() && (-60.0..=-1.0).contains(v))
            {
                s.loudness_lufs = Some(lufs);
                // Finalized after duration is known (`>= 0.4 s` required for EBU R 128).
            } else {
                reject("loudness", val, "expected LUFS target in [-60, -1]");
            }
        }

        if let Some(val) = entry.value("dynamics") {
            match val.as_str() {
                Some("flat") => {
                    s.dynamics = DynamicsMode::Flat;
                    mark("dynamics");
                }
                Some("controlled") => {
                    s.dynamics = DynamicsMode::Controlled;
                    mark("dynamics");
                }
                Some("wide") => {
                    s.dynamics = DynamicsMode::Wide;
                    mark("dynamics");
                }
                _ => reject("dynamics", val, "expected flat, controlled, or wide"),
            }
        }

        s.not_followed = nf;
        if !used.is_empty() {
            s.used_fields.insert("sound".to_owned(), used);
        }
    }

    pub fn has_used(&self, field: &str) -> bool {
        self.used_fields
            .get("sound")
            .is_some_and(|list| list.iter().any(|f| f == field))
    }

    pub fn mark_used(&mut self, field: &str) {
        if !self.has_entry {
            return;
        }
        let entry = self.used_fields.entry("sound".to_owned()).or_default();
        if !entry.iter().any(|f| f == field) {
            entry.push(field.to_owned());
        }
    }

    pub fn mark_not_followed(&mut self, field: &str, value: Value, reason: impl Into<String>) {
        if !self.has_entry {
            return;
        }
        if let Some(fields) = self.used_fields.get_mut("sound") {
            fields.retain(|f| f != field);
        }
        let actual_value = self.raw_values.get(field).cloned().unwrap_or(value);
        if !self.not_followed.iter().any(|n| n.field == field) {
            self.not_followed.push(MadeNotFollowed {
                category: "sound".to_owned(),
                field: field.to_owned(),
                value: actual_value,
                reason: reason.into(),
            });
        }
    }
}

fn parse_meter(m: &str) -> Option<(u8, u8)> {
    let (a, b) = m.trim().split_once('/')?;
    let num: u8 = a.parse().ok()?;
    let den: u8 = b.parse().ok()?;
    if (1..=16).contains(&num) && matches!(den, 2 | 4 | 8 | 16) {
        Some((num, den))
    } else {
        None
    }
}
