//! Every check with planted failing works, plus `cdsq` & `cdse` trial description integration.

use std::collections::BTreeMap;
use std::path::Path;

use cgs::door::Bundle;
use cgs::kit::{self, Finding, Generator, Made, MadeNotFollowed, MadeOutput};
use cgs::noun::{By, Order, Pixels, Rights as MadeRights};
use cgs::reason::ReasonCode;
use cgs::store::OrderState;
use cgs::store::Store as _;
use cgsz::brief::{EffectBrief, KIND_EFFECT, KIND_JINGLE};
use cgsz::facts::{self, FULL_SCALE};
use cgsz::generator::Zounds;
use cgsz::plot::{self, TakePlot};
use cgsz::sounds;
use cgsz::style::ResolvedSoundStyle;
use serde_json::{Map, Value, json};

use crate::common::{StaticDoor, World, bundle_with_entries, entry_from_toml, make_order};

mod wav {
    pub fn encode(samples: &[i32]) -> Vec<u8> {
        cgsz::facts::encode_pcm24(1, samples).unwrap()
    }
    pub fn encode_channels(channels: u16, samples: &[i32]) -> Vec<u8> {
        cgsz::facts::encode_pcm24(channels, samples).unwrap()
    }
}

fn decode_i32(bytes: &[u8]) -> Vec<i32> {
    facts::decode_pcm_f64(bytes)
        .unwrap()
        .1
        .into_iter()
        .map(|s| (s * 8_388_608.0).round() as i32)
        .collect()
}

fn dummy_rights() -> Value {
    json!({
        "holder": "The test",
        "license": "LicenseRef-Test",
        "territories": ["001"],
        "audience": "general"
    })
}

fn effect_order(brief: Value, entries: BTreeMap<String, String>) -> Order {
    let mut ord = make_order(KIND_EFFECT, brief);
    ord.entries = entries;
    ord
}

fn jingle_order(brief: Value, entries: BTreeMap<String, String>) -> Order {
    let mut ord = make_order(KIND_JINGLE, brief);
    ord.entries = entries;
    ord
}

fn build_good_effect(brief: Value) -> (Order, Bundle, Made) {
    let ord = effect_order(brief, BTreeMap::new());
    let design = Bundle::from_value(bundle_with_entries(Map::new())).unwrap();
    let resolved = EffectBrief::resolve(&ord.brief, None).unwrap();
    let mut style = ResolvedSoundStyle::neutral();
    let res = sounds::render_effect(&resolved, &mut style, false, None);
    let mut outputs = Vec::new();
    for s in &res.takes {
        outputs.push(MadeOutput {
            role: "wav".to_owned(),
            bytes: wav::encode_channels(res.channels, s),
            media_type: "audio/wav".to_owned(),
            pixels: None,
            duration_ms: Some(res.duration_ms),
        });
    }
    let plots: Vec<TakePlot<'_>> = res
        .takes
        .iter()
        .map(|s| TakePlot {
            label: "take",
            channels: res.channels,
            samples: s,
            is_loop: res.is_loop,
            lufs: None,
            true_peak_dbtp: Some(-6.0),
            dc_offset: 0.0,
            seam_dip_db: None,
        })
        .collect();
    let (png, w, h) = plot::render_picture("Test", "sub", &plots, &res.marks).unwrap();
    outputs.push(MadeOutput {
        role: "sheet".to_owned(),
        bytes: png,
        media_type: "image/png".to_owned(),
        pixels: Some(Pixels {
            width: w,
            height: h,
        }),
        duration_ms: None,
    });
    let made = Made {
        outputs,
        alt: BTreeMap::from([("en".to_owned(), "Test sound".to_owned())]),
        captions: Vec::new(),
        language: None,
        rights: MadeRights {
            holder: "The test".to_owned(),
            license: "LicenseRef-Test".to_owned(),
            territories: vec!["001".to_owned()],
            audience: "general".to_owned(),
            third_party: Vec::new(),
        },
        people: Vec::new(),
        settings: Map::new(),
        prompt: None,
        seed: Some(0),
        by: By::CODE,
        used_fields: BTreeMap::new(),
        not_followed: Vec::new(),
        adjustments: Vec::new(),
        check_results: Vec::new(),
        marks: res.marks,
    };
    (ord, design, made)
}

fn run_one_check_entries(
    id: &str,
    code: ReasonCode,
    made: &Made,
    ord: &Order,
    design: &Bundle,
    entries: &BTreeMap<String, cgs::descriptions::EntryView>,
) -> Finding {
    struct ProbeCheck {
        inner: Box<dyn cgs::kit::Check>,
        target_id: String,
        captured: std::sync::Arc<std::sync::Mutex<Option<Finding>>>,
    }
    impl cgs::kit::Check for ProbeCheck {
        fn id(&self) -> &str {
            self.inner.id()
        }
        fn code(&self) -> ReasonCode {
            self.inner.code()
        }
        fn run(&self, m: &Made, mk: &cgs::kit::Make<'_>) -> Finding {
            let f = self.inner.run(m, mk);
            if self.inner.id() == self.target_id {
                *self.captured.lock().unwrap() = Some(f.clone());
            }
            f
        }
    }
    struct PlantedGen<'a> {
        made: &'a Made,
        target_id: String,
        captured: std::sync::Arc<std::sync::Mutex<Option<Finding>>>,
    }
    impl Generator for PlantedGen<'_> {
        fn declaration(&self) -> cgs::noun::Declaration {
            Zounds.declaration()
        }
        fn uses(&self) -> cgs::Result<Option<cgs::descriptions::Uses>> {
            Zounds.uses()
        }
        fn mistakes(&self) -> cgs::Result<Option<String>> {
            Zounds.mistakes()
        }
        fn assemble(&self, _make: &cgs::kit::Make<'_>) -> cgs::Result<Made> {
            Ok(self.made.clone())
        }
        fn checks(&self) -> Vec<Box<dyn cgs::kit::Check>> {
            Zounds
                .checks()
                .into_iter()
                .map(|c| {
                    Box::new(ProbeCheck {
                        inner: c,
                        target_id: self.target_id.clone(),
                        captured: self.captured.clone(),
                    }) as Box<dyn cgs::kit::Check>
                })
                .collect()
        }
        fn corrects_itself(&self) -> bool {
            false
        }
    }

    let check = Zounds
        .checks()
        .into_iter()
        .find(|c| c.id() == id)
        .expect("check id");
    assert_eq!(check.code(), code);

    let captured = std::sync::Arc::new(std::sync::Mutex::new(None));
    let probe = PlantedGen {
        made,
        target_id: id.to_owned(),
        captured: captured.clone(),
    };
    let _ = design;
    let mut map = Map::new();
    for (cat, ev) in entries {
        let fields: Vec<Value> = ev
            .fields
            .iter()
            .map(|f| {
                json!({
                    "id": f.id,
                    "value": f.value,
                    "level": f.level,
                    "about": f.about,
                })
            })
            .collect();
        map.insert(
            cat.clone(),
            json!({
                "piece": ev.piece,
                "commit": ev.commit,
                "digest": ev.digest,
                "asked": ev.asked,
                "resolved": ev.resolved,
                "about": ev.about,
                "state": "draft",
                "fields": fields,
                "words": [],
                "examples": []
            }),
        );
    }
    let world = World::new("probe-check");
    let door = StaticDoor(bundle_with_entries(map));
    let _ = kit::run(&probe, ord, &world.env(ord, &door)).unwrap();
    captured
        .lock()
        .unwrap()
        .take()
        .expect("captured check finding")
}

fn run_one_check(id: &str, code: ReasonCode, made: &Made, ord: &Order, design: &Bundle) -> Finding {
    run_one_check_entries(id, code, made, ord, design, &BTreeMap::new())
}

fn assert_fails_entries(
    id: &str,
    code: ReasonCode,
    made: &Made,
    ord: &Order,
    design: &Bundle,
    entries: &BTreeMap<String, cgs::descriptions::EntryView>,
) -> String {
    match run_one_check_entries(id, code, made, ord, design, entries) {
        Finding::Faults(fs) => fs
            .into_iter()
            .map(|f| f.note)
            .collect::<Vec<_>>()
            .join("; "),
        Finding::Fail { note, .. } => note,
        other => panic!("{id} did not fail (got {other:?})"),
    }
}

fn assert_fails(id: &str, code: ReasonCode, made: &Made, ord: &Order, design: &Bundle) -> String {
    assert_fails_entries(id, code, made, ord, design, &BTreeMap::new())
}

#[test]
fn planted_faults_fail_every_check() {
    let brief = json!({
        "title": "Wood hit",
        "event": "hit",
        "material": "wood",
        "takes": 2,
        "rights": dummy_rights()
    });
    let (ord, design, base_made) = build_good_effect(brief);

    // 1. Good work passes all checks (except z.loudness which is Unproven for 160 ms hit).
    for c in Zounds.checks() {
        let f = run_one_check(c.id(), c.code(), &base_made, &ord, &design);
        if c.id() == "z.loudness" {
            assert!(
                matches!(f, Finding::Unproven { .. }),
                "expected unproven for <400ms: {f:?}"
            );
        } else {
            assert_eq!(f, Finding::Pass, "{} failed: {f:?}", c.id());
        }
    }

    // 2. z.format: wrong rate, missing sheet.
    let mut bad_fmt = base_made.clone();
    bad_fmt.outputs[0].bytes[24..28].copy_from_slice(&44_100u32.to_le_bytes());
    assert_fails("z.format", ReasonCode::Format, &bad_fmt, &ord, &design);

    let mut no_pic = base_made.clone();
    no_pic.outputs.retain(|o| o.role != "sheet");
    let note = assert_fails("z.format", ReasonCode::Format, &no_pic, &ord, &design);
    assert!(note.contains("sheet"), "{note}");

    // 3. z.level_safety: full-scale clipping run & > -1 dBTP.
    let mut clipped = base_made.clone();
    let mut samples = decode_i32(&clipped.outputs[0].bytes);
    samples[10] = FULL_SCALE;
    samples[11] = FULL_SCALE;
    clipped.outputs[0].bytes = wav::encode(&samples);
    let note = assert_fails(
        "z.level_safety",
        ReasonCode::Clipping,
        &clipped,
        &ord,
        &design,
    );
    assert!(note.contains("clipped"), "{note}");

    // 4. z.silence: 20 ms leading silence on immediate hit.
    let mut late = base_made.clone();
    let orig = decode_i32(&late.outputs[0].bytes);
    let mut padded = vec![0; 960];
    padded.extend(orig);
    late.outputs[0].bytes = wav::encode(&padded);
    assert_fails("z.silence", ReasonCode::Silence, &late, &ord, &design);

    // 5. z.ends: non-zero last sample on non-loop.
    let mut click_end = base_made.clone();
    let mut orig = decode_i32(&click_end.outputs[0].bytes);
    *orig.last_mut().unwrap() = FULL_SCALE / 4;
    click_end.outputs[0].bytes = wav::encode(&orig);
    assert_fails("z.ends", ReasonCode::Clipping, &click_end, &ord, &design);

    // 6. z.dc: DC bias > 0.002.
    let mut dc = base_made.clone();
    let mut orig = decode_i32(&dc.outputs[0].bytes);
    for s in &mut orig {
        *s = (*s / 2) + (FULL_SCALE / 10);
    }
    dc.outputs[0].bytes = wav::encode(&orig);
    assert_fails("z.dc", ReasonCode::Defect, &dc, &ord, &design);

    // 7. z.length: wrong length.
    let mut wrong_len = base_made.clone();
    let mut orig = decode_i32(&wrong_len.outputs[0].bytes);
    orig.extend(vec![0; 4800]);
    wrong_len.outputs[0].bytes = wav::encode(&orig);
    assert_fails("z.length", ReasonCode::Duration, &wrong_len, &ord, &design);

    // 8. z.takes: identical takes.
    let mut dup = base_made.clone();
    dup.outputs[1].bytes = dup.outputs[0].bytes.clone();
    let note = assert_fails("z.takes", ReasonCode::Defect, &dup, &ord, &design);
    assert!(note.contains("identical"), "{note}");

    // 9. z.seam: loop with faded ends (dip < -12 dB) fails!
    let loop_brief = json!({
        "title": "Rain loop",
        "event": "rain",
        "seconds": 2.0,
        "loop": true,
        "takes": 1,
        "rights": dummy_rights()
    });
    let (loop_ord, loop_design, mut bad_seam) = build_good_effect(loop_brief);
    let mut l_samples = decode_i32(&bad_seam.outputs[0].bytes);
    for s in l_samples.iter_mut().take(480) {
        *s = 0;
    }
    bad_seam.outputs[0].bytes = wav::encode(&l_samples);
    let note = assert_fails(
        "z.seam",
        ReasonCode::Silence,
        &bad_seam,
        &loop_ord,
        &loop_design,
    );
    assert!(note.contains("dip") || note.contains("wrap"), "{note}");

    // 9b. z.seam: abrupt 0.0 -> 0.055 wrap step fails (< 0.060 threshold previously hid clicks!).
    let mut small_jump = bad_seam.clone();
    let mut j_samples = decode_i32(&small_jump.outputs[0].bytes);
    let jump_len = j_samples.len();
    j_samples[jump_len - 2] = 0;
    j_samples[jump_len - 1] = 0;
    let step_55 = (0.055 * f64::from(FULL_SCALE)).round() as i32;
    j_samples[0] = step_55;
    j_samples[1] = step_55;
    small_jump.outputs[0].bytes = wav::encode(&j_samples);
    assert_fails(
        "z.seam",
        ReasonCode::Silence,
        &small_jump,
        &loop_ord,
        &loop_design,
    );

    // 9c. z.ends: interior near-edge click at sample 1 / len-2 fails.
    let mut near_end = base_made.clone();
    let mut ne_s = decode_i32(&near_end.outputs[0].bytes);
    let nel = ne_s.len();
    ne_s[nel - 1] = 0;
    ne_s[nel - 2] = FULL_SCALE / 4;
    near_end.outputs[0].bytes = wav::encode(&ne_s);
    assert_fails("z.ends", ReasonCode::Clipping, &near_end, &ord, &design);

    // 10. z.level_safety: sub-only 80 Hz sine fails phone-band, excessive crest fails ambient,
    // and unintended 4 kHz lowpass dulling fails >6 kHz check on bright unconstrained request.
    let mut phone_fail = base_made.clone();
    let low_sine: Vec<i32> = (0..24_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            (0.4 * (std::f64::consts::TAU * 80.0 * t).sin() * f64::from(FULL_SCALE)).round() as i32
        })
        .collect();
    phone_fail.outputs[0].bytes = wav::encode(&low_sine);
    let note = assert_fails(
        "z.level_safety",
        ReasonCode::Clipping,
        &phone_fail,
        &ord,
        &design,
    );
    assert!(note.contains("phone band"), "{note}");

    let mut head_edge = base_made.clone();
    let mut he_s = decode_i32(&head_edge.outputs[0].bytes);
    he_s[0] = 0;
    he_s[1] = FULL_SCALE / 4;
    head_edge.outputs[0].bytes = wav::encode(&he_s);
    assert_fails("z.ends", ReasonCode::Clipping, &head_edge, &ord, &design);

    let mut spiky_amb = bad_seam.clone();
    let spiky: Vec<i32> = (0..96_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let amp = if (48_000..48_200).contains(&i) {
                0.45
            } else {
                0.03
            };
            (amp * ((std::f64::consts::TAU * 800.0 * t).sin()
                + 0.4 * (std::f64::consts::TAU * 7500.0 * t).sin())
                * 0.5
                * f64::from(FULL_SCALE))
            .round() as i32
        })
        .collect();
    spiky_amb.outputs[0].bytes = wav::encode(&spiky);
    let note = assert_fails(
        "z.level_safety",
        ReasonCode::Clipping,
        &spiky_amb,
        &loop_ord,
        &loop_design,
    );
    assert!(note.contains("crest"), "{note}");

    // Steep >6 kHz cutoff on bright event (e.g. tear/cut with 4th-order 5.8 kHz LPF on pink noise) fails HF check.
    let (cut_ord, cut_des, mut dulled_cut) = build_good_effect(json!({
        "title": "Bright tear",
        "event": "tear",
        "material": "paper",
        "seconds": 0.6,
        "takes": 1,
        "rights": dummy_rights()
    }));
    let dull_s: Vec<i32> = (0..28_800)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            ((0.25 * (std::f64::consts::TAU * 1000.0 * t).sin()
                + 0.25 * (std::f64::consts::TAU * 3500.0 * t).sin())
                * f64::from(FULL_SCALE))
            .round() as i32
        })
        .collect();
    dulled_cut.outputs[0].bytes = wav::encode(&dull_s);
    let note = assert_fails(
        "z.level_safety",
        ReasonCode::Clipping,
        &dulled_cut,
        &cut_ord,
        &cut_des,
    );
    assert!(
        note.contains("6 kHz") || note.contains("high-frequency"),
        "{note}"
    );

    // Also reject severe 1.8 kHz lowpass dulling on slide (`high_share < 0.04`).
    let (slide_ord, slide_des, mut dulled) = build_good_effect(json!({
        "title": "Bright slide",
        "event": "slide",
        "material": "paper",
        "seconds": 0.6,
        "takes": 1,
        "rights": dummy_rights()
    }));
    let dull_1800: Vec<i32> = (0..28_800)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            (0.35
                * ((std::f64::consts::TAU * 900.0 * t).sin()
                    + 0.4 * (std::f64::consts::TAU * 1500.0 * t).sin())
                * f64::from(FULL_SCALE))
            .round() as i32
        })
        .collect();
    dulled.outputs[0].bytes = wav::encode(&dull_1800);
    assert_fails(
        "z.level_safety",
        ReasonCode::Clipping,
        &dulled,
        &slide_ord,
        &slide_des,
    );

    let mut rng = cgsz::synth::Rng::new(0x1234_5678_9abc_def0);
    let raw_pink = cgsz::synth::pink_noise(28_800, &mut rng);
    let lpf6k = cgsz::synth::lowpass(
        &cgsz::synth::lowpass(&cgsz::synth::highpass(&raw_pink, 400.0), 5800.0),
        5800.0,
    );
    let pk = lpf6k.iter().fold(0.0_f64, |m, v| m.max(v.abs())).max(1e-9);
    let lpf_i32: Vec<i32> = lpf6k
        .iter()
        .map(|&s| ((s / pk) * 0.4 * f64::from(FULL_SCALE)).round() as i32)
        .collect();
    dulled_cut.outputs[0].bytes = wav::encode(&lpf_i32);
    let mono_lpf = cgsz::facts::to_mono(
        &cgsz::facts::decode_pcm_f64(&dulled_cut.outputs[0].bytes)
            .unwrap()
            .1,
        1,
    );
    let reg_lpf = cgsz::facts::register_energies(&mono_lpf, 48_000);
    let lpf_finding = run_one_check(
        "z.level_safety",
        ReasonCode::Clipping,
        &dulled_cut,
        &cut_ord,
        &cut_des,
    );
    assert!(
        matches!(lpf_finding, Finding::Faults(_) | Finding::Fail { .. }),
        "expected z.level_safety failure on 5.8 kHz LPF; got {lpf_finding:?}, reg={reg_lpf:?}"
    );
    // Also confirm 2nd-order 5.5 kHz LPF on pink noise (`>6kHz/high ~ 0.112 < 0.14`) fails `z.level_safety`.
    let lpf55 = cgsz::synth::lowpass(&cgsz::synth::highpass(&raw_pink, 400.0), 5500.0);
    let pk55 = lpf55.iter().fold(0.0_f64, |m, v| m.max(v.abs())).max(1e-9);
    let lpf55_i32: Vec<i32> = lpf55
        .iter()
        .map(|&s| ((s / pk55) * 0.4 * f64::from(FULL_SCALE)).round() as i32)
        .collect();
    let mut dulled_cut55 = dulled_cut.clone();
    dulled_cut55.outputs[0].bytes = wav::encode(&lpf55_i32);
    let lpf55_finding = run_one_check(
        "z.level_safety",
        ReasonCode::Clipping,
        &dulled_cut55,
        &cut_ord,
        &cut_des,
    );
    assert!(
        matches!(lpf55_finding, Finding::Faults(_) | Finding::Fail { .. }),
        "expected z.level_safety failure on 5.5 kHz 2nd-order LPF; got {lpf55_finding:?}"
    );

    // 11. z.silence trailing silence > limit & z.takes > 3 dB spread.
    let mut tail_pad = base_made.clone();
    let mut tp_s = decode_i32(&tail_pad.outputs[0].bytes);
    tp_s.extend(vec![0; 48_000]);
    tail_pad.outputs[0].bytes = wav::encode(&tp_s);
    assert_fails("z.silence", ReasonCode::Silence, &tail_pad, &ord, &design);

    let mut quiet_take = base_made.clone();
    let qt_s = decode_i32(&quiet_take.outputs[1].bytes);
    let scaled: Vec<i32> = qt_s.into_iter().map(|s| s / 4).collect();
    quiet_take.outputs[1].bytes = wav::encode(&scaled);
    let note = assert_fails("z.takes", ReasonCode::Defect, &quiet_take, &ord, &design);
    assert!(note.contains("dB"), "{note}");

    // 12. z.loudness: fails out-of-range neutral loudness and missed LUFS target.
    let (l_ord, l_des, mut loud_made) = build_good_effect(json!({
        "title": "Loudness target clip",
        "event": "whoosh",
        "seconds": 1.0,
        "takes": 1,
        "rights": dummy_rights()
    }));
    let tone_m2 = wav::encode(
        &(0..48_000)
            .map(|i| {
                let t = i as f64 / 48_000.0;
                (0.9 * (std::f64::consts::TAU * 997.0 * t).sin() * f64::from(FULL_SCALE)).round()
                    as i32
            })
            .collect::<Vec<_>>(),
    );
    loud_made.outputs[0].bytes = tone_m2;
    assert_fails(
        "z.loudness",
        ReasonCode::Loudness,
        &loud_made,
        &l_ord,
        &l_des,
    );

    // 13. z.register: listed ["low", "high"] with 100% low-band energy fails missing "high".
    let reg_entries = BTreeMap::from([(
        "sound".to_owned(),
        crate::common::entry_view_from_toml(
            "reg-low-high",
            "contract = 1\n[fields]\nregister = [\"low\", \"high\"]\nstereo-width = \"wide\"\n",
        ),
    )]);
    let mut only_low = base_made.clone();
    let low_300: Vec<i32> = (0..24_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            (0.4 * (std::f64::consts::TAU * 300.0 * t).sin() * f64::from(FULL_SCALE)).round() as i32
        })
        .collect();
    only_low.outputs[0].bytes = wav::encode(&low_300);
    assert_fails_entries(
        "z.register",
        ReasonCode::OffStyle,
        &only_low,
        &ord,
        &design,
        &reg_entries,
    );
    // Mono WAV when stereo-width = "wide" fails z.stereo_width.
    assert_fails_entries(
        "z.stereo_width",
        ReasonCode::OffStyle,
        &only_low,
        &ord,
        &design,
        &reg_entries,
    );

    // 14. z.tempo & z.key: C major jingle ordered as C minor fails z.key, wrong BPM fails z.tempo.
    let j_ord_wrong = jingle_order(
        json!({
            "title": "Minor check",
            "mood": "serious",
            "tempo": 150,
            "seconds": 2.4,
            "key": "C minor",
            "voice": "bell",
            "rights": dummy_rights()
        }),
        BTreeMap::new(),
    );
    let j_brief_good = cgsz::brief::JingleBrief::from_map(
        json!({
            "title": "Actual C major 90 BPM",
            "mood": "bright",
            "tempo": 90,
            "seconds": 2.4,
            "key": "C major",
            "voice": "bell",
            "rights": dummy_rights()
        })
        .as_object()
        .unwrap(),
    )
    .unwrap();
    let mut js = ResolvedSoundStyle::neutral();
    let j_res = cgsz::jingle::render_jingle(&j_brief_good, &mut js, false, None).unwrap();
    let mut bad_j_made = base_made.clone();
    bad_j_made.outputs = vec![
        MadeOutput {
            role: "wav".to_owned(),
            bytes: wav::encode_channels(j_res.channels, &j_res.master),
            media_type: "audio/wav".to_owned(),
            pixels: None,
            duration_ms: Some(j_res.duration_ms),
        },
        base_made.outputs.last().unwrap().clone(),
    ];
    bad_j_made.marks = j_res.marks;
    assert_fails(
        "z.key",
        ReasonCode::OffStyle,
        &bad_j_made,
        &j_ord_wrong,
        &design,
    );
    assert_fails(
        "z.tempo",
        ReasonCode::Pace,
        &bad_j_made,
        &j_ord_wrong,
        &design,
    );
}

#[test]
fn licensed_cdse_trials_and_cdsq_sound_checks_run_end_to_end() {
    let trials_dir = Path::new("tests/it/fixtures/trials/sound");
    let kyoto_toml = std::fs::read_to_string(
        trials_dir.join("kyoto-water-garden-foley/candidates/a/entry.toml"),
    )
    .unwrap();
    let mill_toml = std::fs::read_to_string(
        trials_dir.join("timber-and-stone-mill-ambience/candidates/a/entry.toml"),
    )
    .unwrap();
    let cabaret_toml =
        std::fs::read_to_string(trials_dir.join("sly-cabaret-showtune/candidates/a/entry.toml"))
            .unwrap();

    let world = World::new("cdse-cdsq");
    let mut entries_map = Map::new();
    entries_map.insert(
        "sound".to_owned(),
        entry_from_toml("cdsz", "kyoto-water-garden-foley", &kyoto_toml),
    );
    let door_kyoto = StaticDoor(bundle_with_entries(entries_map));

    let cdsq_dir = world.dir.join("cdsq");
    std::fs::create_dir_all(cdsq_dir.join("checks")).unwrap();
    std::fs::write(
        cdsq_dir.join("checks/sound.toml"),
        include_str!("fixtures/cdsq_sound.toml"),
    )
    .unwrap();

    // 1. Kyoto water garden foley (duration [10,30], release="loop", stereo-width="focused", loudness=-16)
    let kyoto_ord = effect_order(
        json!({
            "title": "Kyoto garden rain loop",
            "event": "rain",
            "material": "water",
            "loop": true,
            "takes": 1,
            "rights": dummy_rights()
        }),
        BTreeMap::from([("sound".to_owned(), "kyoto-water-garden-foley".to_owned())]),
    );
    let mut env = world.env(&kyoto_ord, &door_kyoto);
    env.cdsq = Some(cdsq_dir.clone());
    let out = kit::run(&Zounds, &kyoto_ord, &env).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
    // `variation = "coupled"` and real entry field values (`contour = "arch"`, `attack = "immediate"`) are reported!
    assert!(
        out.not_followed.iter().any(|nf| nf.field == "variation"),
        "{:?}",
        out.not_followed
    );
    assert!(
        out.not_followed.iter().any(|nf| nf.field == "character"),
        "{:?}",
        out.not_followed
    );
    assert_eq!(
        out.not_followed
            .iter()
            .find(|nf| nf.field == "contour")
            .and_then(|nf| nf.value.as_ref()),
        Some(&json!("arch")),
        "expected actual cdsz contour value in not_followed: {:?}",
        out.not_followed
    );
    assert_eq!(
        out.not_followed
            .iter()
            .find(|nf| nf.field == "attack")
            .and_then(|nf| nf.value.as_ref()),
        Some(&json!("immediate")),
        "expected actual cdsz attack value in not_followed: {:?}",
        out.not_followed
    );
    let info = world
        .store
        .info(out.creations[0].creation, cgs::store::VersionQuery::Latest)
        .unwrap();
    assert!(info.outputs[0].duration_ms.unwrap() >= 10_000);

    // 2. Timber and stone mill ambience (register=["sub","low","mid"], stereo-width="wide", loudness=-23, release="loop")
    let mut mill_map = Map::new();
    mill_map.insert(
        "sound".to_owned(),
        entry_from_toml("cdsz", "timber-and-stone-mill-ambience", &mill_toml),
    );
    let door_mill = StaticDoor(bundle_with_entries(mill_map));
    let mill_ord = effect_order(
        json!({
            "title": "Mill stone hum loop",
            "event": "hum",
            "material": "stone",
            "size": "huge",
            "seconds": 2.0,
            "loop": true,
            "takes": 1,
            "rights": dummy_rights()
        }),
        BTreeMap::from([(
            "sound".to_owned(),
            "timber-and-stone-mill-ambience".to_owned(),
        )]),
    );
    let mut env_mill = world.env(&mill_ord, &door_mill);
    env_mill.cdsq = Some(cdsq_dir.clone());
    let mill_out = kit::run(&Zounds, &mill_ord, &env_mill).unwrap();
    assert_eq!(mill_out.state, OrderState::Made, "{:?}", mill_out.reasons);
    let mill_info = world
        .store
        .info(
            mill_out.creations[0].creation,
            cgs::store::VersionQuery::Latest,
        )
        .unwrap();
    let mill_wav = world
        .store
        .read_blob(&mill_info.outputs[0].descriptor.digest, 0, None)
        .unwrap();
    let mill_facts = cgsz::facts::measure_wav(&mill_wav).unwrap();
    let (mill_info, mill_f64) = cgsz::facts::decode_pcm_f64(&mill_wav).unwrap();
    let mill_stereo = cgsz::facts::stereo_metrics(&mill_f64, mill_info.channels);
    assert_eq!(mill_info.channels, 2, "mill stereo-width=wide must be 2ch");
    assert!(
        mill_stereo.side_to_mid_ratio > 0.05,
        "mill stereo ratio={mill_stereo:?}"
    );
    assert!(
        mill_facts
            .integrated_lufs
            .is_some_and(|l| (-25.0..=-21.0).contains(&l)),
        "mill lufs={:?}",
        mill_facts.integrated_lufs
    );
    let mill_chain = std::fs::read_to_string(
        world
            .dir
            .join("works")
            .join(mill_out.work.as_deref().unwrap())
            .join("versions/1/chain.toml"),
    )
    .unwrap();
    assert!(
        mill_chain.contains("cdsq") || mill_chain.contains("sound."),
        "{mill_chain}"
    );

    // 3. Sly cabaret showtune (tempo=114, meter="4/4", groove=["swung"], loudness=-14, vocals=["lead"])
    let mut cab_map = Map::new();
    cab_map.insert(
        "sound".to_owned(),
        entry_from_toml("cdsz", "sly-cabaret-showtune", &cabaret_toml),
    );
    let door_cab = StaticDoor(bundle_with_entries(cab_map));
    let cab_ord = jingle_order(
        json!({
            "title": "Cabaret stinger",
            "mood": "playful",
            "tempo": 114,
            "seconds": 3.5,
            "key": "C major",
            "voice": "piano",
            "rights": dummy_rights()
        }),
        BTreeMap::from([("sound".to_owned(), "sly-cabaret-showtune".to_owned())]),
    );
    let mut env_cab = world.env(&cab_ord, &door_cab);
    env_cab.cdsq = Some(cdsq_dir.clone());
    let cab_out = kit::run(&Zounds, &cab_ord, &env_cab).unwrap();
    assert_eq!(cab_out.state, OrderState::Made, "{:?}", cab_out.reasons);
    assert!(
        cab_out.not_followed.iter().any(|nf| nf.field == "vocals"),
        "{:?}",
        cab_out.not_followed
    );
    let cab_info = world
        .store
        .info(
            cab_out.creations[0].creation,
            cgs::store::VersionQuery::Latest,
        )
        .unwrap();
    let cab_wav = world
        .store
        .read_blob(&cab_info.outputs[0].descriptor.digest, 0, None)
        .unwrap();
    let cab_facts = cgsz::facts::measure_wav(&cab_wav).unwrap();
    let (cab_info, cab_f64) = cgsz::facts::decode_pcm_f64(&cab_wav).unwrap();
    let cab_mono = cgsz::facts::to_mono(&cab_f64, cab_info.channels);
    let cab_tempo = cgsz::facts::estimate_tempo_bpm(&cab_mono, cab_info.sample_rate);
    assert!(
        cab_tempo.is_some_and(|t| (t - 114.0).abs() <= 4.0),
        "cab tempo={cab_tempo:?}"
    );
    assert!(
        cab_facts
            .integrated_lufs
            .is_some_and(|l| (-16.5..=-11.5).contains(&l)),
        "cab lufs={:?}",
        cab_facts.integrated_lufs
    );
    let cab_chain = std::fs::read_to_string(
        world
            .dir
            .join("works")
            .join(cab_out.work.as_deref().unwrap())
            .join("versions/1/chain.toml"),
    )
    .unwrap();
    assert!(cab_chain.contains("sound."), "{cab_chain}");

    // 4. Verify fixed 0.16 s hit with kyoto (duration=[10,30]) declares duration not_followed
    // and stays Made (evaluate_offered_entry_checks aligns with not_followed rather than failing).
    let fixed_ord = effect_order(
        json!({
            "title": "Fixed wood hit under long description",
            "event": "hit",
            "material": "wood",
            "takes": 1,
            "rights": dummy_rights()
        }),
        BTreeMap::from([("sound".to_owned(), "kyoto-water-garden-foley".to_owned())]),
    );
    let mut env_fixed = world.env(&fixed_ord, &door_kyoto);
    env_fixed.cdsq = Some(cdsq_dir);
    let fixed_out = kit::run(&Zounds, &fixed_ord, &env_fixed).unwrap();
    assert_eq!(fixed_out.state, OrderState::Made, "{:?}", fixed_out.reasons);
    assert!(
        fixed_out
            .not_followed
            .iter()
            .any(|nf| nf.field == "duration"),
        "{:?}",
        fixed_out.not_followed
    );
    let chain = std::fs::read_to_string(
        world
            .dir
            .join("works")
            .join(fixed_out.work.unwrap())
            .join("versions/1/chain.toml"),
    )
    .unwrap();
    assert!(chain.contains("duration"), "{chain}");

    // 5. Verify evaluate_offered_entry_checks checks every audio take (not only take-1).
    let (_, _, two_takes) = build_good_effect(json!({
        "title": "Two takes",
        "event": "whoosh",
        "seconds": 0.8,
        "takes": 2,
        "rights": dummy_rights()
    }));
    let mut bad_take2 = two_takes;
    let short_wav = wav::encode(&vec![0; 4800]); // 0.1 s violates [0.5, 1.5] on take-2!
    bad_take2.outputs[1].bytes = short_wav;
    let mut st = ResolvedSoundStyle::neutral();
    st.has_entry = true;
    st.duration_range = Some((0.5, 1.5));
    let ecs = vec![cgs::descriptions::EntryCheck {
        category: "sound".to_owned(),
        field: "duration".to_owned(),
        who: cgs::reason::Judged::Code,
        how: "measure duration".to_owned(),
        measure: Some("audio.duration".to_owned()),
        tool: Some("cgsq measure".to_owned()),
        ask: None,
        kept: "duration ok".to_owned(),
        reason: Some(ReasonCode::Duration),
        open: false,
    }];
    let res = cgsz::checks::evaluate_offered_entry_checks(&ecs, &bad_take2.outputs, &st, false);
    assert_eq!(res.len(), 1);
    assert!(!matches!(res[0].finding, Finding::Pass), "{:?}", res[0]);
}

#[test]
fn check_guards_and_unproven_modes() {
    let (l_ord, l_des, mut loud_off_made) = build_good_effect(json!({
        "title": "Loudness target clip",
        "event": "whoosh",
        "seconds": 1.0,
        "takes": 1,
        "rights": dummy_rights()
    }));
    let loud_cdsz = BTreeMap::from([(
        "sound".to_owned(),
        crate::common::entry_view_from_toml("loud-23", "contract = 1\n[fields]\nloudness = -23\n"),
    )]);
    let tone_m14 = wav::encode(
        &(0..48_000)
            .map(|i| {
                let t = i as f64 / 48_000.0;
                (0.28 * (std::f64::consts::TAU * 997.0 * t).sin() * f64::from(FULL_SCALE)).round()
                    as i32
            })
            .collect::<Vec<_>>(),
    );
    loud_off_made.outputs[0].bytes = tone_m14;
    assert_fails_entries(
        "z.loudness",
        ReasonCode::Loudness,
        &loud_off_made,
        &l_ord,
        &l_des,
        &loud_cdsz,
    );

    // Skipped checks in rough mode / not_followed must return Unproven, never Pass.
    let mut rough_ord = effect_order(
        json!({
            "title": "Rough skipped checks",
            "event": "success",
            "takes": 1,
            "rights": dummy_rights()
        }),
        BTreeMap::from([("sound".to_owned(), "d".to_owned())]),
    );
    rough_ord.rough = true;
    let rough_cdsz = BTreeMap::from([(
        "sound".to_owned(),
        crate::common::entry_view_from_toml(
            "d",
            "contract = 1\n[fields]\nregister = [\"sub\", \"low\"]\nkey = \"D major\"\n",
        ),
    )]);
    let (_, design, rough_made) = build_good_effect(Value::Object(rough_ord.brief.clone()));
    for cid in ["z.register", "z.key"] {
        let chk = Zounds.checks().into_iter().find(|c| c.id() == cid).unwrap();
        let f = run_one_check_entries(
            cid,
            chk.code(),
            &rough_made,
            &rough_ord,
            &design,
            &rough_cdsz,
        );
        assert!(
            matches!(f, Finding::Unproven { .. }),
            "skipped rough check {cid} must be Unproven, got {f:?}"
        );
    }

    let mut nf_made = rough_made.clone();
    nf_made.not_followed.push(MadeNotFollowed {
        category: "sound".to_owned(),
        field: "loudness".to_owned(),
        value: json!(-23),
        reason: "peak limited".to_owned(),
    });
    let mut l_ord_nf = l_ord.clone();
    l_ord_nf
        .entries
        .insert("sound".to_owned(), "loud-23".to_owned());
    let f_loud_nf = run_one_check_entries(
        "z.loudness",
        ReasonCode::Loudness,
        &nf_made,
        &l_ord_nf,
        &l_des,
        &loud_cdsz,
    );
    assert!(
        matches!(f_loud_nf, Finding::Unproven { .. }),
        "not_followed loudness must be Unproven, got {f_loud_nf:?}"
    );

    // z.silence allows explicit-note pickup start > 12 ms.
    let pickup_ord = jingle_order(
        json!({
            "title": "Pickup jingle",
            "notes": [{ "pitch": "C4", "start": 0.1, "length": 0.9, "voice": "piano" }],
            "rights": dummy_rights()
        }),
        BTreeMap::new(),
    );
    let jb = cgsz::brief::JingleBrief::from_map(&pickup_ord.brief).unwrap();
    let mut pst = ResolvedSoundStyle::neutral();
    let pres = cgsz::jingle::render_jingle(&jb, &mut pst, false, None).unwrap();
    let mut pickup_made = rough_made.clone();
    pickup_made.outputs[0].bytes = wav::encode_channels(pres.channels, &pres.master);
    pickup_made.outputs[0].duration_ms = Some(pres.duration_ms);
    pickup_made.outputs.truncate(2);
    pickup_made.marks = pres.marks;
    let f_sil = run_one_check(
        "z.silence",
        ReasonCode::Silence,
        &pickup_made,
        &pickup_ord,
        &design,
    );
    assert_eq!(f_sil, Finding::Pass, "pickup jingle z.silence: {f_sil:?}");

    // z.key rejects relative major/minor (C major WAV when A minor ordered);
    // StereoWidth::Mono rejects 2-channel dual-mono WAV.
    let rel_ord = jingle_order(
        json!({
            "title": "Rel minor check",
            "mood": "serious",
            "tempo": 120,
            "seconds": 2.4,
            "key": "A minor",
            "voice": "bell",
            "rights": dummy_rights()
        }),
        BTreeMap::new(),
    );
    let jb_c = cgsz::brief::JingleBrief::from_map(
        json!({
            "title": "Actual C major",
            "mood": "bright",
            "tempo": 120,
            "seconds": 2.4,
            "key": "C major",
            "voice": "bell",
            "rights": dummy_rights()
        })
        .as_object()
        .unwrap(),
    )
    .unwrap();
    let mut st_c = ResolvedSoundStyle::neutral();
    let j_res = cgsz::jingle::render_jingle(&jb_c, &mut st_c, false, None).unwrap();
    let mut c_maj_made = pickup_made.clone();
    c_maj_made.outputs[0].bytes = wav::encode_channels(j_res.channels, &j_res.master);
    c_maj_made.outputs[0].duration_ms = Some(j_res.duration_ms);
    c_maj_made.marks = j_res.marks;
    assert_fails(
        "z.key",
        ReasonCode::OffStyle,
        &c_maj_made,
        &rel_ord,
        &design,
    );

    let mono_entries = BTreeMap::from([(
        "sound".to_owned(),
        crate::common::entry_view_from_toml(
            "mono-req",
            "contract = 1\n[fields]\nstereo-width = \"mono\"\n",
        ),
    )]);
    let mono_ord = effect_order(
        json!({
            "title": "Mono dual check",
            "event": "hit",
            "material": "wood",
            "takes": 1,
            "rights": dummy_rights()
        }),
        BTreeMap::from([("sound".to_owned(), "mono-req".to_owned())]),
    );
    let (_, _, dual_base) = build_good_effect(json!({
        "title": "Mono dual check",
        "event": "hit",
        "material": "wood",
        "takes": 1,
        "rights": dummy_rights()
    }));
    let mono_s = decode_i32(&dual_base.outputs[0].bytes);
    let dual_mono: Vec<i32> = mono_s.iter().flat_map(|&v| [v, v]).collect();
    let mut dual_made = dual_base;
    dual_made.outputs[0].bytes = wav::encode_channels(2, &dual_mono);
    assert_fails_entries(
        "z.stereo_width",
        ReasonCode::OffStyle,
        &dual_made,
        &mono_ord,
        &design,
        &mono_entries,
    );

    // Explicit-note jingle MUST measure WAV output in z.key: wrong-key WAV fails, corrupt WAV fails,
    // and [C4, E4, G4] ordered as "A minor" fails z.key.
    let c_maj_notes_ord = jingle_order(
        json!({
            "title": "Explicit notes key byte check",
            "notes": [
                { "pitch": "C4", "start": 0.0, "length": 0.35, "voice": "piano" },
                { "pitch": "E4", "start": 0.35, "length": 0.35, "voice": "piano" },
                { "pitch": "G4", "start": 0.70, "length": 0.35, "voice": "piano" },
                { "pitch": "C5", "start": 1.05, "length": 0.85, "voice": "bell" }
            ],
            "key": "C major",
            "rights": dummy_rights()
        }),
        BTreeMap::new(),
    );
    let fsharp_sine: Vec<i32> = (0..96_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            (0.35 * (std::f64::consts::TAU * 369.99 * t).sin() * f64::from(FULL_SCALE)).round()
                as i32
        })
        .collect();
    let mut wrong_wav_exp = c_maj_made.clone();
    wrong_wav_exp.outputs[0].bytes = wav::encode(&fsharp_sine);
    assert_fails(
        "z.key",
        ReasonCode::OffStyle,
        &wrong_wav_exp,
        &c_maj_notes_ord,
        &design,
    );

    let mut corrupt_wav_exp = c_maj_made;
    corrupt_wav_exp.outputs[0].bytes = b"not a wav".to_vec();
    assert_fails(
        "z.key",
        ReasonCode::OffStyle,
        &corrupt_wav_exp,
        &c_maj_notes_ord,
        &design,
    );

    let ce_g_as_a_min = jingle_order(
        json!({
            "title": "C triad as A minor",
            "notes": [
                { "pitch": "C4", "start": 0.0, "length": 0.6, "voice": "piano" },
                { "pitch": "E4", "start": 0.6, "length": 0.6, "voice": "piano" },
                { "pitch": "G4", "start": 1.2, "length": 0.8, "voice": "piano" }
            ],
            "key": "A minor",
            "rights": dummy_rights()
        }),
        BTreeMap::new(),
    );
    let jb_ceg = cgsz::brief::JingleBrief::from_map(&ce_g_as_a_min.brief).unwrap();
    let mut st_ceg = ResolvedSoundStyle::neutral();
    let r_ceg = cgsz::jingle::render_jingle(&jb_ceg, &mut st_ceg, false, None).unwrap();
    let mut ceg_made = pickup_made;
    ceg_made.outputs[0].bytes = wav::encode_channels(r_ceg.channels, &r_ceg.master);
    ceg_made.outputs[0].duration_ms = Some(r_ceg.duration_ms);
    ceg_made.marks = r_ceg.marks;
    assert_fails(
        "z.key",
        ReasonCode::OffStyle,
        &ceg_made,
        &ce_g_as_a_min,
        &design,
    );

    // In rough=true mode with cdsz loudness and offered cdsq sound.loudness,
    // both z.loudness and chain.toml cdsq check report Unproven cleanly.
    let mut rough_loud_ord = effect_order(
        json!({
            "title": "Rough loudness agreement",
            "event": "whoosh",
            "seconds": 1.0,
            "takes": 1,
            "rights": dummy_rights()
        }),
        BTreeMap::from([("sound".to_owned(), "loud-23".to_owned())]),
    );
    rough_loud_ord.rough = true;
    let w_rl = World::new("rough-cdsq-loud");
    let cdsq_dir_rl = w_rl.dir.join("cdsq");
    std::fs::create_dir_all(cdsq_dir_rl.join("checks")).unwrap();
    std::fs::write(
        cdsq_dir_rl.join("checks/sound.toml"),
        include_str!("fixtures/cdsq_sound.toml"),
    )
    .unwrap();
    let mut m_rl = Map::new();
    m_rl.insert(
        "sound".to_owned(),
        entry_from_toml(
            "cdsz",
            "loud-23",
            "contract = 1\n[fields]\nloudness = -23\n",
        ),
    );
    let door_rl = StaticDoor(bundle_with_entries(m_rl));
    let mut env_rl = w_rl.env(&rough_loud_ord, &door_rl);
    env_rl.cdsq = Some(cdsq_dir_rl);
    let out_rl = kit::run(&Zounds, &rough_loud_ord, &env_rl).unwrap();
    assert_eq!(out_rl.state, OrderState::Made, "{:?}", out_rl.reasons);
    let rl_chain = std::fs::read_to_string(
        w_rl.dir
            .join("works")
            .join(out_rl.work.as_deref().unwrap())
            .join("versions/1/chain.toml"),
    )
    .unwrap();
    assert!(
        out_rl
            .unproven_checks
            .iter()
            .any(|c| c.check == "z.loudness"),
        "expected unproven z.loudness check in Outcome: {:?}",
        out_rl.unproven_checks
    );
    assert!(
        out_rl
            .unproven_checks
            .iter()
            .any(|c| c.check == "cdsq.sound.loudness"),
        "expected unproven cdsq.sound.loudness check in Outcome: {:?}",
        out_rl.unproven_checks
    );
    assert!(
        !rl_chain.contains("finding = \"pass\""),
        "cdsq sound.loudness must not record pass in rough mode:\n{rl_chain}"
    );
}
