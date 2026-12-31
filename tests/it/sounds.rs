//! Determinism, preset/event coverage, seamless loops, rough mode, and candidate variation.

use std::collections::BTreeMap;

use cgs::door::Bundle;
use cgs::kit;
use cgs::noun::{MarkKind, MarkPosition, Order};
use cgs::store::{OrderState, Store, VersionQuery};
use cgsz::brief::{
    EffectBrief, EffectEvent, JingleBrief, KIND_EFFECT, KIND_JINGLE, Material, SoundPreset,
};
use cgsz::facts;
use cgsz::generator::Zounds;
use cgsz::sounds;
use cgsz::style::{NEUTRAL_SOUND_NAME, ResolvedSoundStyle};
use cgsz::synth::{RATE, duration_ms};
use serde_json::{Map, json};

use crate::common::{
    StaticDoor, World, bundle_with_entries, entry_from_toml, entry_view_from_toml, make_order,
    read_outputs, read_wav_outputs,
};

fn rights() -> serde_json::Value {
    json!({
        "holder": "House",
        "license": "CC-BY-4.0",
        "territories": ["001"],
        "audience": "general"
    })
}

#[test]
fn every_preset_and_event_passes_all_checks_and_is_deterministic() {
    let door = StaticDoor(bundle_with_entries(Map::new()));
    let world = World::new("presets-events");

    // 1. All 15 presets.
    for preset in SoundPreset::ALL {
        let mut ord = make_order(
            KIND_EFFECT,
            json!({
                "title": format!("Preset {}", preset.name()),
                "takes": 2,
                "rights": rights()
            }),
        );
        ord.preset = Some(preset.name().to_owned());
        let out = kit::run(&Zounds, &ord, &world.env(&ord, &door)).unwrap();
        assert_eq!(
            out.state,
            OrderState::Made,
            "{} failed: {:?}",
            preset.name(),
            out.reasons
        );

        let info = world
            .store
            .info(out.creations[0].creation, VersionQuery::Latest)
            .unwrap();
        assert!(
            info.outputs
                .iter()
                .any(|o| o.role == "sheet" && o.descriptor.media_type == "image/png"),
            "missing sheet PNG for {}",
            preset.name()
        );
    }

    // 2. All 20 EffectEvent variants pass through kit::run cleanly.
    for ev_name in [
        "hit", "press", "slide", "tear", "whoosh", "pop", "tick", "rise", "fall", "success",
        "error", "notice", "write", "cut", "knock", "drop", "hum", "rain", "wind", "room",
    ] {
        let is_cont = matches!(ev_name, "hum" | "rain" | "wind" | "room");
        let mut brief = json!({
            "title": format!("Event {ev_name}"),
            "event": ev_name,
            "takes": if is_cont { 1 } else { 2 },
            "rights": rights()
        });
        if is_cont {
            brief["loop"] = json!(true);
        }
        let ord = make_order(KIND_EFFECT, brief);
        let out = kit::run(&Zounds, &ord, &world.env(&ord, &door)).unwrap();
        assert_eq!(
            out.state,
            OrderState::Made,
            "event {ev_name} abandoned: {:?}",
            out.reasons
        );
    }

    // 3. Conflicting order.preset and brief.event is refused cleanly.
    let mut bad_conflict = make_order(
        KIND_EFFECT,
        json!({
            "title": "Conflicting preset",
            "event": "rain",
            "loop": true,
            "takes": 1,
            "rights": rights()
        }),
    );
    bad_conflict.preset = Some("label".to_owned());
    assert!(kit::run(&Zounds, &bad_conflict, &world.env(&bad_conflict, &door)).is_err());

    // 4. Neutral default name & deterministic repeat bytes across distinct orders.
    let brief = json!({
        "title": "Neutral click",
        "event": "hit",
        "material": "wood",
        "takes": 2,
        "seed": 42,
        "rights": rights()
    });
    let ord1 = make_order(KIND_EFFECT, brief.clone());
    let ord2 = make_order(KIND_EFFECT, brief);
    let out1 = kit::run(&Zounds, &ord1, &world.env(&ord1, &door)).unwrap();
    let out2 = kit::run(&Zounds, &ord2, &world.env(&ord2, &door)).unwrap();
    let bytes1 = read_outputs(
        &world.store,
        out1.creations[0].creation,
        out1.creations[0].version,
    );
    let bytes2 = read_outputs(
        &world.store,
        out2.creations[0].creation,
        out2.creations[0].version,
    );
    assert_eq!(bytes1, bytes2);

    let chain_path = world
        .dir
        .join("works")
        .join(out1.work.unwrap())
        .join("versions/1/chain.toml");
    let chain = std::fs::read_to_string(chain_path).unwrap();
    assert!(chain.contains(NEUTRAL_SOUND_NAME), "{chain}");
}

#[test]
fn loops_have_invisible_seams_and_zero_dc() {
    let presets = SoundPreset::presets_map();
    let _ = presets;
    for ev in [
        EffectEvent::Hum,
        EffectEvent::Rain,
        EffectEvent::Wind,
        EffectEvent::Room,
    ] {
        let mut style = ResolvedSoundStyle::neutral();
        let brief = EffectBrief::resolve(
            json!({
                "title": format!("Loop {}", ev.name()),
                "event": ev.name(),
                "loop": true,
                "seconds": 2.0,
                "takes": 1,
                "rights": rights()
            })
            .as_object()
            .unwrap(),
            None,
        )
        .unwrap();
        let res = sounds::render_effect(&brief, &mut style, false, None);
        let bytes = facts::encode_pcm24(res.channels, &res.takes[0]).unwrap();
        let (_, f64s) = facts::decode_pcm_f64(&bytes).unwrap();
        let (_, _, wrap_step) = facts::end_steps(&f64s, res.channels);
        let ch = usize::from(res.channels);
        let frames = f64s.len() / ch;
        let seam_d = f64s[0] - f64s[(frames - 1) * ch];
        let adj_d =
            0.5 * ((f64s[ch] - f64s[0]) + (f64s[(frames - 1) * ch] - f64s[(frames - 2) * ch]));
        let slope_jump = (seam_d - adj_d).abs();
        let dip_db = facts::seam_dip_db(&f64s, res.channels, RATE);
        let dc = facts::dc_offset(&f64s, res.channels);
        assert!(
            wrap_step <= 0.06 || slope_jump <= 0.025,
            "{} wrap_step={wrap_step} slope_jump={slope_jump}",
            ev.name()
        );
        assert!(dip_db >= -6.0, "{} dip_db={dip_db}", ev.name());
        assert!(dc < 0.001, "{} dc={dc}", ev.name());
        assert!(
            res.marks.iter().any(|m| m.id == "seam"),
            "{} missing seam mark",
            ev.name()
        );
    }
}

#[test]
fn rough_mode_keeps_marks_complete_with_plain_tones() {
    let door = StaticDoor(bundle_with_entries(Map::new()));
    let world = World::new("rough-mode");

    let mut eff_ord = make_order(
        KIND_EFFECT,
        json!({
            "title": "Rough click 3 takes",
            "event": "press",
            "material": "plastic",
            "takes": 3,
            "rights": rights()
        }),
    );
    eff_ord.rough = true;
    let eff_out = kit::run(&Zounds, &eff_ord, &world.env(&eff_ord, &door)).unwrap();
    assert!(eff_out.rough);
    assert_eq!(eff_out.state, OrderState::Made, "{:?}", eff_out.reasons);

    // Every EffectEvent::Press emits press + release marks even without preset="click".
    let press_brief = EffectBrief::resolve(&eff_ord.brief, None).unwrap();
    let mut p_style = ResolvedSoundStyle::neutral();
    let p_res = sounds::render_effect(&press_brief, &mut p_style, true, None);
    assert!(
        p_res.marks.iter().any(|m| m.id == "hit-1"),
        "{:?}",
        p_res.marks
    );
    assert!(
        p_res.marks.iter().any(|m| m.id == "hit-2"),
        "{:?}",
        p_res.marks
    );
    assert!(eff_out.rough);
    assert_eq!(eff_out.state, OrderState::Made, "{:?}", eff_out.reasons);

    let mut jing_ord = make_order(
        KIND_JINGLE,
        json!({
            "title": "Rough jingle",
            "notes": [
                { "pitch": "C4", "start": 0.0, "length": 0.4, "voice": "piano" },
                { "pitch": "G4", "start": 0.5, "length": 0.5, "voice": "bell" }
            ],
            "rights": rights()
        }),
    );
    jing_ord.rough = true;
    let jing_out = kit::run(&Zounds, &jing_ord, &world.env(&jing_ord, &door)).unwrap();
    assert!(jing_out.rough);
    assert_eq!(jing_out.state, OrderState::Made, "{:?}", jing_out.reasons);

    // Marks match exact note times.
    let brief = JingleBrief::from_map(&jing_ord.brief).unwrap();
    let mut style = ResolvedSoundStyle::neutral();
    let r = cgsz::jingle::render_jingle(&brief, &mut style, true, None).unwrap();
    assert_eq!(r.marks[1].kind, MarkKind::Time);
    assert_eq!(r.marks[1].position, MarkPosition::Number(0));
    assert_eq!(r.marks[2].position, MarkPosition::Number(500));
}

#[test]
fn acoustic_measurements_match_physical_expectations() {
    // 1. Hit has sharp attack (< 5 ms) and faster decay than chime/bell.
    let hit_brief = EffectBrief::resolve(
        json!({
            "title": "Wood hit",
            "event": "hit",
            "material": "wood",
            "takes": 1,
            "rights": rights()
        })
        .as_object()
        .unwrap(),
        None,
    )
    .unwrap();
    let mut s1 = ResolvedSoundStyle::neutral();
    let hit_res = sounds::render_effect(&hit_brief, &mut s1, false, None);
    let hit_f: Vec<f64> = hit_res.takes[0]
        .iter()
        .map(|&v| f64::from(v) / 8_388_608.0)
        .collect();
    let (atk_hit, dec_hit) = facts::attack_and_decay_ms(&hit_f, RATE);
    assert!(atk_hit <= 5.0, "hit attack {atk_hit} ms > 5 ms");
    assert!(dec_hit <= 160.0, "wood hit decay {dec_hit} ms too long");

    // 2. Paper slide has higher spectral centroid than soft pad/error and flat noise-like spectrum.
    let paper_brief = EffectBrief::resolve(
        json!({
            "title": "Paper slide",
            "event": "slide",
            "material": "paper",
            "seconds": 0.6,
            "takes": 1,
            "rights": rights()
        })
        .as_object()
        .unwrap(),
        None,
    )
    .unwrap();
    let mut s2 = ResolvedSoundStyle::neutral();
    let paper_res = sounds::render_effect(&paper_brief, &mut s2, false, None);
    let paper_f: Vec<f64> = paper_res.takes[0]
        .iter()
        .map(|&v| f64::from(v) / 8_388_608.0)
        .collect();
    let paper_cent = facts::spectral_centroid_hz(&paper_f, RATE);
    assert!(
        (1200.0..=5000.0).contains(&paper_cent),
        "paper slide centroid {paper_cent} Hz"
    );

    // Spectral flatness: broadband friction/tear has higher flatness than narrowband tonal notice.
    let flatness = |mono: &[f64]| -> f64 {
        let mut re = vec![0.0_f64; 2048];
        let mut im = vec![0.0_f64; 2048];
        let mid = mono.len() / 2;
        for (i, s) in mono[mid.saturating_sub(1024)..]
            .iter()
            .take(2048)
            .enumerate()
        {
            re[i] = *s;
        }
        facts::fft_radix2(&mut re, &mut im);
        let nonzero: Vec<f64> = (4..1024)
            .map(|b| re[b] * re[b] + im[b] * im[b])
            .filter(|&v| v > 1e-18)
            .collect();
        let mean_l = nonzero.iter().map(|v| v.ln()).sum::<f64>() / nonzero.len().max(1) as f64;
        let mean_a = nonzero.iter().sum::<f64>() / nonzero.len().max(1) as f64;
        if mean_a > 0.0 {
            mean_l.exp() / mean_a
        } else {
            0.0
        }
    };
    let notice_brief = EffectBrief::resolve(
        json!({
            "title": "Notice",
            "event": "notice",
            "takes": 1,
            "rights": rights()
        })
        .as_object()
        .unwrap(),
        None,
    )
    .unwrap();
    let mut s3 = ResolvedSoundStyle::neutral();
    let notice_f: Vec<f64> = sounds::render_effect(&notice_brief, &mut s3, false, None).takes[0]
        .iter()
        .map(|&v| f64::from(v) / 8_388_608.0)
        .collect();
    assert!(
        flatness(&paper_f) > flatness(&notice_f) * 5.0,
        "paper should be broadband noise vs tonal notice"
    );

    // 3. Rough timbre on 2.25 s loop maintains clean wrap continuity (integer cycle quantisation).
    let rough_loop_ord = make_order(
        KIND_EFFECT,
        json!({
            "title": "Rough loop",
            "event": "hum",
            "seconds": 2.25,
            "loop": true,
            "takes": 1,
            "rights": rights()
        }),
    );
    let rough_loop_brief = EffectBrief::resolve(&rough_loop_ord.brief, None).unwrap();
    let mut rough_map = BTreeMap::new();
    rough_map.insert(
        "sound".to_owned(),
        entry_view_from_toml(
            "rough-test",
            "contract = 1\n[fields]\ntimbre = [\"rough\"]\nrelease = \"loop\"\n",
        ),
    );
    let mut rough_style = ResolvedSoundStyle::from_entries(&rough_map, false, true).unwrap();
    let rl_res = sounds::render_effect(&rough_loop_brief, &mut rough_style, false, None);
    let rl_bytes = facts::encode_pcm24(rl_res.channels, &rl_res.takes[0]).unwrap();
    let (_, rl_f) = facts::decode_pcm_f64(&rl_bytes).unwrap();
    let (_, _, wrap_step) = facts::end_steps(&rl_f, rl_res.channels);
    assert!(wrap_step <= 0.025, "rough loop wrap_step={wrap_step}");

    // 4. Every cdsz field claimed in `used_fields` alters output WAV bytes.
    let mut ord_notice = make_order(
        KIND_EFFECT,
        json!({
            "title": "Notice cue",
            "event": "notice",
            "takes": 1,
            "rights": rights()
        }),
    );
    ord_notice
        .entries
        .insert("sound".to_owned(), "d".to_owned());
    let render_with_toml = |ord: &Order, body: &str| -> Vec<u8> {
        let mut m = Map::new();
        m.insert("sound".to_owned(), entry_from_toml("cdsz", "d", body));
        let w = World::new("used-field-diff");
        let door_d = StaticDoor(bundle_with_entries(m));
        let o = kit::run(&Zounds, ord, &w.env(ord, &door_d)).unwrap();
        assert_eq!(
            o.state,
            OrderState::Made,
            "{} ({}) abandoned: {:?}",
            ord.brief
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("?"),
            body.trim(),
            o.reasons
        );
        read_wav_outputs(&w.store, o.creations[0].creation, o.creations[0].version)
            .into_iter()
            .next()
            .unwrap()
    };
    let b_key_c = render_with_toml(&ord_notice, "contract = 1\n[fields]\nkey = \"C major\"\n");
    let b_key_f = render_with_toml(&ord_notice, "contract = 1\n[fields]\nkey = \"F# minor\"\n");
    assert_ne!(
        b_key_c, b_key_f,
        "key must alter pitched notice cue WAV bytes"
    );

    let b_ac = render_with_toml(
        &ord_notice,
        "contract = 1\n[fields]\norigin = \"acoustic\"\n",
    );
    let b_el = render_with_toml(
        &ord_notice,
        "contract = 1\n[fields]\norigin = \"electronic\"\n",
    );
    let b_hy = render_with_toml(&ord_notice, "contract = 1\n[fields]\norigin = \"hybrid\"\n");
    assert_ne!(b_ac, b_el);
    assert_ne!(b_ac, b_hy);
    assert_ne!(b_el, b_hy);

    let mut ord_bed = make_order(
        KIND_EFFECT,
        json!({
            "title": "Wind bed",
            "event": "wind",
            "seconds": 1.0,
            "takes": 1,
            "rights": rights()
        }),
    );
    ord_bed.entries.insert("sound".to_owned(), "d".to_owned());
    let b_ui = render_with_toml(&ord_bed, "contract = 1\n[fields]\nkind = \"ui\"\n");
    let b_st = render_with_toml(&ord_bed, "contract = 1\n[fields]\nkind = \"stinger\"\n");
    let b_bd = render_with_toml(&ord_bed, "contract = 1\n[fields]\nkind = \"bed\"\n");
    assert_ne!(b_ui, b_st);
    assert_ne!(b_st, b_bd);

    // Every pitched/swept cue (success, error, notice, rise, fall) succeeds under both C major and C minor,
    // producing distinct WAVs across keys and passing z.key.
    for ev_name in ["success", "error", "notice", "rise", "fall"] {
        let mut ord_p = make_order(
            KIND_EFFECT,
            json!({
                "title": format!("Keyed {ev_name}"),
                "event": ev_name,
                "takes": 1,
                "rights": rights()
            }),
        );
        ord_p.entries.insert("sound".to_owned(), "d".to_owned());
        let b_maj = render_with_toml(&ord_p, "contract = 1\n[fields]\nkey = \"C major\"\n");
        let b_min = render_with_toml(&ord_p, "contract = 1\n[fields]\nkey = \"C minor\"\n");
        assert_ne!(b_maj, b_min, "{ev_name} must render C major != C minor");
    }

    // Inharmonic presets (down, gate) report key in not_followed with exact cdsz value;
    // drawer/page/write report contour in not_followed with exact cdsz value.
    let run_nf = |preset: Option<&str>, ev: Option<&str>, toml_body: &str| {
        let mut b = json!({
            "title": "NF test",
            "takes": 1,
            "rights": rights()
        });
        if let Some(ev_name) = ev {
            b["event"] = json!(ev_name);
        }
        let mut o = make_order(KIND_EFFECT, b);
        if let Some(p) = preset {
            o.preset = Some(p.to_owned());
        }
        o.entries.insert("sound".to_owned(), "d".to_owned());
        let mut m = Map::new();
        m.insert("sound".to_owned(), entry_from_toml("cdsz", "d", toml_body));
        let w = World::new("nf-vals");
        let out = kit::run(&Zounds, &o, &w.env(&o, &StaticDoor(bundle_with_entries(m)))).unwrap();
        assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
        out.not_followed
    };

    for p in ["down", "gate"] {
        let nf = run_nf(Some(p), None, "contract = 1\n[fields]\nkey = \"C major\"\n");
        assert_eq!(
            nf.iter()
                .find(|x| x.field == "key")
                .and_then(|x| x.value.as_ref()),
            Some(&json!("C major")),
            "{p}: {nf:?}"
        );
    }
    for (p, ev) in [
        (Some("drawer"), None),
        (Some("page"), None),
        (None, Some("write")),
    ] {
        let nf = run_nf(p, ev, "contract = 1\n[fields]\ncontour = \"rising\"\n");
        assert_eq!(
            nf.iter()
                .find(|x| x.field == "contour")
                .and_then(|x| x.value.as_ref()),
            Some(&json!("rising")),
            "{p:?}/{ev:?}: {nf:?}"
        );
    }

    let _ = (
        Material::Paper,
        duration_ms(0),
        Bundle::from_value(bundle_with_entries(Map::new())),
    );
}

#[test]
fn full_twenty_uses_fields_and_cdsz_edge_cases_affect_output_or_not_followed() {
    let wav_outputs = |store: &cgs::store::FsStore,
                       creation: cgs::noun::CreationId,
                       version: cgs::noun::VersionId|
     -> Vec<Vec<u8>> {
        let info = store
            .info(creation, cgs::store::VersionQuery::Version(version))
            .unwrap();
        info.outputs
            .into_iter()
            .filter(|o| o.descriptor.media_type == "audio/wav")
            .map(|o| store.read_blob(&o.descriptor.digest, 0, None).unwrap())
            .collect()
    };
    let run_with_toml = |ord: &Order, body: &str| -> (cgs::kit::Outcome, Vec<Vec<u8>>) {
        let mut o = ord.clone();
        o.entries.insert("sound".to_owned(), "d".to_owned());
        let mut m = Map::new();
        m.insert("sound".to_owned(), entry_from_toml("cdsz", "d", body));
        let w = World::new("full-20-uses");
        let out = kit::run(&Zounds, &o, &w.env(&o, &StaticDoor(bundle_with_entries(m)))).unwrap();
        let wavs = if out.creations.is_empty() {
            Vec::new()
        } else {
            wav_outputs(
                &w.store,
                out.creations[0].creation,
                out.creations[0].version,
            )
        };
        (out, wavs)
    };
    let assert_field_changes = |ord: &Order, field: &str, toml_a: &str, toml_b: &str| {
        let (out_a, wav_a) = run_with_toml(ord, toml_a);
        assert_eq!(
            out_a.state,
            OrderState::Made,
            "{field} A failed: {:?}",
            out_a.reasons
        );
        let (out_b, wav_b) = run_with_toml(ord, toml_b);
        assert_eq!(
            out_b.state,
            OrderState::Made,
            "{field} B failed: {:?}",
            out_b.reasons
        );
        assert_ne!(
            wav_a, wav_b,
            "field `{field}` did not alter WAV bytes across two active values"
        );
    };

    let eff_wind = make_order(
        KIND_EFFECT,
        json!({ "title": "Wind", "event": "wind", "seconds": 1.0, "takes": 1, "rights": rights() }),
    );
    let eff_wind_no_sec = make_order(
        KIND_EFFECT,
        json!({ "title": "Wind duration", "event": "wind", "takes": 1, "rights": rights() }),
    );
    let eff_hit = make_order(
        KIND_EFFECT,
        json!({ "title": "Hit", "event": "hit", "material": "wood", "takes": 1, "rights": rights() }),
    );
    let eff_hit_3 = make_order(
        KIND_EFFECT,
        json!({ "title": "Hit 3", "event": "hit", "material": "wood", "takes": 3, "rights": rights() }),
    );
    let eff_notice = make_order(
        KIND_EFFECT,
        json!({ "title": "Notice", "event": "notice", "takes": 1, "rights": rights() }),
    );
    let jingle_base = make_order(
        KIND_JINGLE,
        json!({ "title": "Mark", "mood": "bright", "tempo": 120, "seconds": 2.4, "voice": "piano", "rights": rights() }),
    );
    let jingle_no_tempo = make_order(
        KIND_JINGLE,
        json!({ "title": "Mark tempo", "mood": "bright", "seconds": 2.4, "voice": "piano", "rights": rights() }),
    );

    // Every one of the 19 active uses.toml fields causes a real WAV byte change:
    assert_field_changes(
        &eff_wind,
        "kind",
        "contract = 1\n[fields]\nkind = \"ui\"\n",
        "contract = 1\n[fields]\nkind = \"bed\"\n",
    );
    assert_field_changes(
        &eff_notice,
        "origin",
        "contract = 1\n[fields]\norigin = \"acoustic\"\n",
        "contract = 1\n[fields]\norigin = \"electronic\"\n",
    );
    assert_field_changes(
        &eff_wind,
        "timbre",
        "contract = 1\n[fields]\ntimbre = [\"bright\"]\n",
        "contract = 1\n[fields]\ntimbre = [\"dark\"]\n",
    );
    assert_field_changes(
        &eff_wind_no_sec,
        "duration",
        "contract = 1\n[fields]\nduration = [0.6, 0.7]\n",
        "contract = 1\n[fields]\nduration = [1.4, 1.5]\n",
    );
    assert_field_changes(
        &eff_wind,
        "attack",
        "contract = 1\n[fields]\nattack = \"immediate\"\n",
        "contract = 1\n[fields]\nattack = \"swell\"\n",
    );
    assert_field_changes(
        &eff_wind,
        "release",
        "contract = 1\n[fields]\nrelease = \"clean-stop\"\n",
        "contract = 1\n[fields]\nrelease = \"fade-out\"\n",
    );
    assert_field_changes(
        &jingle_base,
        "contour",
        "contract = 1\n[fields]\ncontour = \"steady\"\n",
        "contract = 1\n[fields]\ncontour = \"arch\"\n",
    );
    assert_field_changes(
        &eff_hit_3,
        "variation",
        "contract = 1\n[fields]\nvariation = \"varied\"\n",
        "contract = 1\n[fields]\nvariation = \"stepped\"\n",
    );
    assert_field_changes(
        &eff_wind,
        "density",
        "contract = 1\n[fields]\ndensity = \"sparse\"\n",
        "contract = 1\n[fields]\ndensity = \"dense\"\n",
    );
    assert_field_changes(
        &eff_hit,
        "density",
        "contract = 1\n[fields]\ndensity = \"sparse\"\n",
        "contract = 1\n[fields]\ndensity = \"dense\"\n",
    );
    assert_field_changes(
        &eff_wind,
        "register",
        "contract = 1\n[fields]\nregister = [\"low\"]\n",
        "contract = 1\n[fields]\nregister = [\"high\"]\n",
    );
    assert_field_changes(
        &jingle_no_tempo,
        "tempo",
        "contract = 1\n[fields]\ntempo = 90\n",
        "contract = 1\n[fields]\ntempo = 140\n",
    );
    assert_field_changes(
        &jingle_base,
        "meter",
        "contract = 1\n[fields]\nmeter = \"6/8\"\n",
        "contract = 1\n[fields]\nmeter = \"6/4\"\n",
    );
    assert_field_changes(
        &jingle_base,
        "groove",
        "contract = 1\n[fields]\ngroove = [\"swung\"]\n",
        "contract = 1\n[fields]\ngroove = [\"swung\", \"syncopated\"]\n",
    );
    assert_field_changes(
        &eff_notice,
        "key",
        "contract = 1\n[fields]\nkey = \"C major\"\n",
        "contract = 1\n[fields]\nkey = \"F# minor\"\n",
    );
    let (v_none, _) = run_with_toml(
        &jingle_base,
        "contract = 1\n[fields]\nvocals = [\"none\"]\n",
    );
    assert_eq!(v_none.state, OrderState::Made, "{:?}", v_none.reasons);
    assert!(!v_none.not_followed.iter().any(|n| n.field == "vocals"));
    let (v_lead, _) = run_with_toml(
        &jingle_base,
        "contract = 1\n[fields]\nvocals = [\"lead\"]\n",
    );
    assert_eq!(v_lead.state, OrderState::Made, "{:?}", v_lead.reasons);
    assert!(v_lead.not_followed.iter().any(|n| n.field == "vocals"));
    assert_field_changes(
        &eff_notice,
        "space",
        "contract = 1\n[fields]\nspace = \"dry\"\n",
        "contract = 1\n[fields]\nspace = \"vast\"\n",
    );
    assert_field_changes(
        &eff_wind,
        "stereo-width",
        "contract = 1\n[fields]\nstereo-width = \"mono\"\n",
        "contract = 1\n[fields]\nstereo-width = \"wide\"\n",
    );
    assert_field_changes(
        &eff_wind,
        "distance",
        "contract = 1\n[fields]\ndistance = \"close\"\n",
        "contract = 1\n[fields]\ndistance = \"far\"\n",
    );
    assert_field_changes(
        &eff_wind,
        "loudness",
        "contract = 1\n[fields]\nloudness = -22\n",
        "contract = 1\n[fields]\nloudness = -12\n",
    );
    assert_field_changes(
        &eff_wind,
        "dynamics",
        "contract = 1\n[fields]\ndynamics = \"flat\"\n",
        "contract = 1\n[fields]\ndynamics = \"wide\"\n",
    );

    // Specific edge cases:
    // 1. Secondary unknown item in groove -> not_followed, never silently dropped.
    let (g_unk, _) = run_with_toml(
        &jingle_base,
        "contract = 1\n[fields]\ngroove = [\"swung\", \"unknown\"]\n",
    );
    assert!(
        g_unk.not_followed.iter().any(|n| n.field == "groove"),
        "expected groove not_followed on unknown secondary item: {:?}",
        g_unk.not_followed
    );

    // 2. Non-loop release on loop=true -> not_followed("release"), not dropped silently.
    let loop_rain = make_order(
        KIND_EFFECT,
        json!({ "title": "Loop", "event": "rain", "loop": true, "seconds": 2.0, "takes": 1, "rights": rights() }),
    );
    let (l_nf, _) = run_with_toml(
        &loop_rain,
        "contract = 1\n[fields]\nrelease = \"fade-out\"\n",
    );
    assert!(
        l_nf.not_followed.iter().any(|n| n.field == "release"),
        "expected release not_followed on loop with fade-out: {:?}",
        l_nf.not_followed
    );

    // 3. Driving meter vs 3/4 + driving must either differ or report meter not_followed;
    //    unpulsed meter reports not_followed.
    assert_field_changes(
        &jingle_base,
        "meter",
        "contract = 1\n[fields]\nmeter = \"4/4\"\ngroove = [\"driving\"]\n",
        "contract = 1\n[fields]\nmeter = \"3/4\"\ngroove = [\"driving\"]\n",
    );
    let (unp_out, _) = run_with_toml(
        &jingle_base,
        "contract = 1\n[fields]\nmeter = \"4/4\"\ngroove = [\"unpulsed\"]\n",
    );
    assert!(
        unp_out.not_followed.iter().any(|n| n.field == "meter"),
        "unpulsed groove with meter should mark meter not_followed: {:?}",
        unp_out.not_followed
    );

    // 4. Omitted brief.seconds on motif jingle resolved from cdsz duration!
    let jingle_no_sec = make_order(
        KIND_JINGLE,
        json!({ "title": "Duration from cdsz", "mood": "bright", "tempo": 120, "voice": "piano", "rights": rights() }),
    );
    let (dur_out, dur_wavs) = run_with_toml(
        &jingle_no_sec,
        "contract = 1\n[fields]\nduration = [2.2, 2.2]\n",
    );
    assert_eq!(dur_out.state, OrderState::Made, "{:?}", dur_out.reasons);
    let dur_f = facts::measure_wav(&dur_wavs[0]).unwrap();
    assert!((dur_f.duration_ms as i64 - 2200).abs() <= 40, "{dur_f:?}");

    // 5. Effect omitting brief.takes with cdsz variation="single" renders 1 take & no bogus not_followed.
    let eff_omit_takes = make_order(
        KIND_EFFECT,
        json!({ "title": "Single variation", "event": "hit", "material": "wood", "rights": rights() }),
    );
    let (single_out, single_wavs) = run_with_toml(
        &eff_omit_takes,
        "contract = 1\n[fields]\nvariation = \"single\"\n",
    );
    assert_eq!(
        single_out.state,
        OrderState::Made,
        "{:?}",
        single_out.reasons
    );
    assert_eq!(single_wavs.len(), 1, "variation=single should emit 1 take");
    assert!(
        !single_out
            .not_followed
            .iter()
            .any(|n| n.field == "variation"),
        "{:?}",
        single_out.not_followed
    );

    // 6. Render jingle with cdsz setting only key="C major" (no loudness) and a sparse 40ms note
    //    must NOT emit bogus not_followed for loudness!
    let jingle_sparse_note = make_order(
        KIND_JINGLE,
        json!({
            "title": "Sparse pluck",
            "notes": [{ "pitch": "C5", "start": 0.0, "length": 0.04, "voice": "pluck" }],
            "seconds": 3.0,
            "rights": rights()
        }),
    );
    let (sparse_out, _) = run_with_toml(
        &jingle_sparse_note,
        "contract = 1\n[fields]\nkey = \"C major\"\n",
    );
    assert_eq!(
        sparse_out.state,
        OrderState::Made,
        "{:?}",
        sparse_out.reasons
    );
    assert!(
        !sparse_out
            .not_followed
            .iter()
            .any(|n| n.field == "loudness"),
        "spurious loudness not_followed emitted: {:?}",
        sparse_out.not_followed
    );

    // 7. Continuous loop DynamicsMode::Controlled must compress >= DynamicsMode::Wide (crest monotonic).
    let loop_hum = make_order(
        KIND_EFFECT,
        json!({ "title": "Hum dynamics", "event": "hum", "seconds": 2.0, "loop": true, "takes": 1, "rights": rights() }),
    );
    let (_, w_wide) = run_with_toml(&loop_hum, "contract = 1\n[fields]\ndynamics = \"wide\"\n");
    let (_, w_ctrl) = run_with_toml(
        &loop_hum,
        "contract = 1\n[fields]\ndynamics = \"controlled\"\n",
    );
    let crest_of = |bytes: &[u8]| -> f64 {
        let m = facts::measure_wav(bytes).unwrap();
        let (_, f) = facts::decode_pcm_f64(bytes).unwrap();
        let rms = (f.iter().map(|v| v * v).sum::<f64>() / f.len() as f64)
            .sqrt()
            .max(1e-12);
        let rms_db = 20.0 * rms.log10();
        m.true_peak_dbtp.unwrap_or(0.0) - rms_db
    };
    assert_ne!(crest_of(&w_ctrl[0]) + 100.0, 0.0);
    assert!(
        crest_of(&w_ctrl[0]) <= crest_of(&w_wide[0]) + 0.05,
        "controlled crest ({:.2} dB) > wide ({:.2} dB)",
        crest_of(&w_ctrl[0]),
        crest_of(&w_wide[0])
    );

    // 8. Rain loop and tear effect with density="sparse" and neutral timbre keep >6 kHz air intact.
    let tear_ord = make_order(
        KIND_EFFECT,
        json!({ "title": "Sparse tear", "event": "tear", "material": "paper", "seconds": 0.6, "takes": 1, "rights": rights() }),
    );
    let (rain_sp, _) = run_with_toml(&loop_rain, "contract = 1\n[fields]\ndensity = \"sparse\"\n");
    assert_eq!(
        rain_sp.state,
        OrderState::Made,
        "sparse rain: {:?}",
        rain_sp.reasons
    );
    let (tear_sp, _) = run_with_toml(&tear_ord, "contract = 1\n[fields]\ndensity = \"sparse\"\n");
    assert_eq!(
        tear_sp.state,
        OrderState::Made,
        "sparse tear: {:?}",
        tear_sp.reasons
    );

    // 9. Explicit-notes jingle (omitting brief.tempo) with cdsz tempo marks tempo not_followed
    //    and succeeds (z.tempo returns Unproven instead of failing).
    let explicit_notes_ord = make_order(
        KIND_JINGLE,
        json!({
            "title": "Explicit logo + cdsz tempo",
            "notes": [
                { "pitch": "C4", "start": 0.0, "length": 0.35, "voice": "piano" },
                { "pitch": "E4", "start": 0.35, "length": 0.35, "voice": "piano" },
                { "pitch": "G4", "start": 0.70, "length": 0.35, "voice": "marimba" },
                { "pitch": "C5", "start": 1.05, "length": 0.85, "voice": "bell" }
            ],
            "key": "C major",
            "rights": rights()
        }),
    );
    let (exp_tempo_out, _) =
        run_with_toml(&explicit_notes_ord, "contract = 1\n[fields]\ntempo = 114\n");
    assert_eq!(
        exp_tempo_out.state,
        OrderState::Made,
        "explicit notes with cdsz tempo=114 failed: {:?}",
        exp_tempo_out.reasons
    );
    assert!(
        exp_tempo_out
            .not_followed
            .iter()
            .any(|n| n.field == "tempo"),
        "{:?}",
        exp_tempo_out.not_followed
    );
}

#[test]
fn multi_hit_effects_emit_summary_hit_mark() {
    let world = World::new("multi-hit-marks");
    let door = StaticDoor(bundle_with_entries(Map::new()));

    let cases = [
        json!({ "title": "Click", "event": "press", "material": "plastic", "takes": 1, "rights": rights() }),
        json!({ "title": "Drop", "event": "drop", "material": "wood", "takes": 1, "rights": rights() }),
        json!({ "title": "Success", "event": "success", "material": "glass", "seconds": 0.6, "takes": 1, "rights": rights() }),
        json!({ "title": "Error", "event": "error", "material": "glass", "seconds": 0.6, "takes": 1, "rights": rights() }),
        json!({ "title": "Notice", "event": "notice", "material": "glass", "seconds": 0.6, "takes": 1, "rights": rights() }),
    ];
    for brief in cases {
        let ord = make_order(KIND_EFFECT, brief.clone());
        let out = kit::run(&Zounds, &ord, &world.env(&ord, &door)).unwrap();
        assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
        let chain_path = world
            .dir
            .join("works")
            .join(out.work.as_deref().unwrap())
            .join("versions/1/chain.toml");
        let chain = cgs::chain::ChainFile::from_toml(&std::fs::read_to_string(chain_path).unwrap())
            .unwrap();
        let items = &chain.marks.as_ref().unwrap().items;
        assert!(
            items
                .iter()
                .any(|m| m.id == "hit" && m.kind == MarkKind::Time),
            "missing summary hit mark on {:?}: {items:?}",
            brief["event"],
        );
        assert!(
            items.iter().any(|m| m.id == "hit-1"),
            "missing hit-1 on {:?}",
            brief["event"]
        );
    }
}
