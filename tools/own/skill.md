# `own` tool (`cgsz-own`)

Built-in deterministic Rust DSP synthesizer and waveform/spectrogram renderer (`cstt-cut` PCM24 WAV + `png` sheet). Requires no external audio programs on `PATH`.

## Strengths

- Produces identical 48 kHz 24-bit WAV takes and PNG inspection sheets across hosts from deterministic fixed math.
- Renders seamless overlap-wrapped loops (`loop: true`), multi-take effect variations, and multi-candidate jingles with exact cut marks (`start`, `hit`, `note`, `seam`, `end`).

## Traps and rules

- **BS.1770 gating (`>= 400 ms`)**: Sounds shorter than 400 ms cannot establish integrated LUFS; `loudness` reports `not_followed` instead of forcing impossible gain.
- **Explicit notes vs style**: `sound.jingle` with explicit `notes` keeps ordered pitches and onsets; conflicting `tempo`/`meter`/`groove`/`contour` report in `not_followed`.
- **Ambient loop ceiling**: Continuous loops cap at `-3.0 dBTP` without attack/release fades so wrap transitions remain inaudible.
