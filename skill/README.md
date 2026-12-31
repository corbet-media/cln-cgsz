---
name: cgsz
description: Make sound effects, seamless loops, and 1-10 s jingles deterministically by code from JSON briefs.
---

# cgsz: zounds

1. **Look at `works/` first.** Run `cgsz list --store .` and `cgsz find --store . <words>` to inspect similar sounds and `works/<name>/notes.md`. When derived `cdsz` fields disagree with the person's verbatim `words`, the person's words win.
2. **All works here are code-made (`repeatable`).** No model or recording takes part; nobody else holds rights. Same order and description yield identical WAV (`wav`, 48 kHz 24-bit, mono or stereo) and PNG (`sheet`) bytes.

## Which kind to order

| Kind | Use when | Does not belong here |
|---|---|---|
| `sound.effect` | Physical foley (`hit`, `press`, `slide`, `tear`, `whoosh`, `pop`, `tick`, `write`, `cut`, `knock`, `drop`), UI cues (`rise`, `fall`, `success`, `error`, `notice`), 15 presets (`label`..`tick`), or seamless loops (`hum`, `rain`, `wind`, `room` with `loop: true`) | Songs or spoken voice (`cgsa`/`cdsv`) |
| `sound.jingle` | 1–10 s musical mark from explicit `notes` (`pitch`, `start`, `length`, `voice`) or `mood` + `tempo` + `seconds` | Full multi-section songs (`cgsa`) |

**Outside `cgsz`**: singing/audiobooks (`cgsa`), spoken voice (`cgsa`/`cdsv`), mastering external files (`cgsq`), video (`cgsm`/`cgsf`).

## Brief rules

- Schemas live in `schema/sound.effect.brief.json` and `schema/sound.jingle.brief.json` (`cgsz schema <kind>`).
- Every brief states `rights` (`holder`, SPDX `license`, `territories`, `audience`) — never assume rights.
- Pass `cdsz` entries via `entries` (`{"sound": "..."}`). Without an entry, `cgsz` uses `cgsz-neutral-dry` (mono, dry close space).
- **`sound.effect`**: name what happens (`event` or `preset`) and with what (`material`: `paper`, `card`, `wood`, `metal`, `glass`, `stone`, `plastic`, `soft`, `water`, `air`; `size`: `tiny`..`huge`; `force`: `light`, `medium`, `hard`), never raw synthesis parameters. Set `seconds` only on stretched or continuous events (`slide`, `tear`, `whoosh`, `rise`, `fall`, `success`, `error`, `notice`, `write`, `hum`, `rain`, `wind`, `room`, or presets `slide`/`pencil`/`drawer`/`page`/`whoosh`). Set `loop: true` only on `hum`, `rain`, `wind`, `room`. Ask for `takes: 2..=6` when a sound repeats so hits never sound copied.
- **`sound.jingle`**: choose either `notes` (`pitch` like `"C4"`, `"F#4"`, `"Bb3"`; `start`; `length`; `voice`: `bell`, `marimba`, `pluck`, `piano`, `brass`, `pad`, `bass`, `chime`, `synth`) OR `mood` (`bright`, `calm`, `warm`, `playful`, `serious`, `urgent`, `resolved`, `curious`) + `tempo` (`40..=220`) + `seconds` (`1.0..=10.0`). Use `candidates: 2..=4` with `pick: "person"` when a person should choose by ear.
- **No imitation**: never copy or imitate a known commercial audio logo or trademarked chime; build original motifs from the rules below.
- **Simple rules of harmony (`sound.jingle`)**:
  - `bright` / `resolved`: Major scale (`0,2,4,5,7,9,11`), rising or tonic-5th-octave contour resolving to `I` (tonic).
  - `playful`: Major / Mixolydian bouncy eighth or dotted steps.
  - `calm` / `warm`: Major pentatonic with warm `piano`/`marimba` support, leaving `500–2000 Hz` open when `density = "sparse"`.
  - `curious`: Dorian or Mixolydian ending openly on scale degree `5` or `2`.
  - `serious` / `urgent`: Natural Minor (`0,2,3,5,7,8,10`) or Dorian ostinato resolving firmly to `i`.
  - Keep bass support audible on small speakers by keeping 2nd/3rd harmonics above `200 Hz`.
- Set `"rough": true` for fast plain-tone timing placeholders with complete `marks` (every hit, note, and loop seam).

## Examples (`brief` payloads)

### `sound.effect`

```json
{
  "title": "Rain for scene",
  "event": "rain",
  "material": "water",
  "seconds": 3.0,
  "loop": true,
  "takes": 1,
  "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
}
```

### `sound.jingle`

```json
{
  "title": "Product film four-note mark",
  "mood": "bright",
  "tempo": 112,
  "seconds": 3.2,
  "key": "D major",
  "voice": "marimba",
  "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
}
```
