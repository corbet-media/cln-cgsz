# cgsz: zounds

**Sound effects and jingles made by code.** Physical sound effects, seamless ambient loops, and short musical marks rendered deterministically to 48 kHz 24-bit WAV (mono or stereo from description) plus a waveform and spectrogram PNG drawn directly by code without ffmpeg, with cut-ready time marks and byte-measured quality checks.

## What `cgsz` makes

| Kind | Role |
|---|---|
| `sound.effect` | Physical & interface events (`hit`, `press`, `slide`, `tear`, `whoosh`, `pop`, `tick`, `rise`, `fall`, `success`, `error`, `notice`, `write`, `cut`, `knock`, `drop`, `hum`, `rain`, `wind`, `room`), 15 named presets, seamless loops (`loop: true`), and 1–6 slightly differing takes |
| `sound.jingle` | Short 1–10 s musical marks from explicit `notes` (`pitch`, `start`, `length`, `voice`) or `mood` + `tempo` + `seconds` via code harmony rules, supporting `candidates` for choice by ear |

Every run writes WAV audio (`role: "wav"`, one per take or jingle master, `audio/wav`) and a waveform + spectrogram PNG (`role: "sheet"`, `image/png`) via `cgsz-own` (configured under `tools/own/`). Loudness (BS.1770-4 / EBU R 128), 4x oversampled true peak, WAV encoding/decoding, and deterministic math come from `cstt-cut`. Without a `cdsz` entry, `cgsz` uses `cgsz-neutral-dry` (mono, dry close space, 48 kHz 24-bit). Same order and description yield byte-for-byte identical outputs.

## What `cgsz` does not make (and where its border is)

- **Songs, singing voices, and multi-section arrangements**: `cgsa` (audio) and `cdsv`/`cgsa` (spoken voices).
- **Sound improvement, trimming, and mastering of external recordings**: `cgsq` (quality).
- **Film clips, motion, and sync**: `cgsf` and `cgsm`, which order effects/jingles here and attach to `marks`.

## Layout

| Path | Holds |
|---|---|
| [skill/README.md](skill/README.md) | How to check `works/` first, pick a kind, write a brief, and compose motifs |
| [skill/mistakes.md](skill/mistakes.md) | Typical sound defects (critic only, never maker) |
| [uses.toml](uses.toml) | Every `cdsz` field followed by `cgsz` and how |
| [tools/](tools/) | Tool catalog (`default.toml`) and built-in tool `own` (`cgsz-own`) |
| [orders/](orders/) | 22 ordinary orders verified by `cgs conform --generator` |
| [line/](line/) | Styled `cgs-line` smoke orders (`orders/`) and local `cdsz` `entries/` |
| [schema/](schema/) | JSON Schemas (2020-12) for `sound.effect` and `sound.jingle` |
| [src/](src/) | Generator library, CLI, DSP synthesis, waveform/spectrogram plotter, and quality checks |
| [works/README.md](works/README.md) | Stored works (empty in source; populated when orders run) |

## Build and test

```sh
cargo build --locked
cargo test --locked
```

## Licence

The tools are licensed under LGPL-3.0-only WITH LGPL-3.0-linking-exception; see [LICENSE.md](LICENSE.md).
