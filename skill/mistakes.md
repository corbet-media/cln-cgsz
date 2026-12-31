# Typical mistakes with sounds

Handed to a fresh blind critic only (`cgs` `docs/LAYOUT.md`). Every entry reports what goes wrong, how to spot it, and what to do.

## 1. Audible loop seam (click, step, or volume dip)
- **what goes wrong**: Continuous loops (`hum`, `rain`, `wind`, `room`, or `release = "loop"`) fade to zero at the ends, snap phase abruptly at wrap, or drop RMS energy across the boundary (`cdsz/guide.md`, `cdsq/checks/sound.toml`).
- **how to spot it**: Inspect the waveform seam zoom inset and spectrogram boundary: look for a notch/dip in RMS amplitude, a DC jump, or a vertical broadband click line at the wrap point.
- **what to do**: Wrap tonal partials at integer cycle counts (`round(f * T) / T`), wrap stochastic beds via equal-power overlap-add (`sin`/`cos` crossfade), and omit end fade-to-zero on loops.

## 2. Tone where broadband friction or air belongs
- **what goes wrong**: Paper slides, tears, pencil strokes, wind, or whooshes show sharp horizontal tonal stripes in the spectrogram instead of continuous broadband noise (`cdsz/guide.md`).
- **how to spot it**: Look at the spectrogram right panel: paper, cloth, wind, and air should appear as diffused noise bands across frequency, not bright horizontal sine lines.
- **what to do**: Synthesize friction and air from band-limited or gliding noise with natural hand-pressure waver and micro-ruptures, keeping resonant modal lines only for rigid solids (`wood`, `metal`, `glass`).

## 3. Single-sine impact missing transient bite and modal partials
- **what goes wrong**: Rigid hits, taps, clicks, or chimes sound flat or synthetic because they use one damped sine without initial contact noise or upper modal partials (`cdsz/guide.md`, Rossing/Chaigne).
- **how to spot it**: Check the spectrogram at `t = 0` (or at hit marks): a real hit shows a sharp vertical broadband onset line (`<= 5 ms`) followed by several distinct decaying harmonic/inharmonic modal bands, upper partials decaying faster than the fundamental.
- **what to do**: Layer a brief filtered contact transient (`0.3–3 ms`) with 3–5 material-scaled modal partials whose decay time constants shorten with frequency.

## 4. Lost bass on small speakers
- **what goes wrong**: Low or sub-bass cues (`sub` 20–70 Hz, bass notes, heavy hits) put all energy below `200 Hz`, which vanishes completely on phone and laptop speakers (`cdsz/guide.md`, `cdsq/checks/sound.toml`).
- **how to spot it**: Inspect the spectrogram between `200 Hz` and `1,000 Hz` and check phone-band energy retention (`220 Hz–12 kHz`).
- **what to do**: Always include audible 2nd/3rd/4th harmonics in `230–1,000 Hz` alongside `sub`/`low` fundamentals.

## 5. High-frequency dulling or mud masking speech
- **what goes wrong**: Over-damped low-pass filtering rolls off everything above `6–8 kHz`, or dense midrange beds crowd `500–2,000 Hz` where speaking voices sit (`cdsz/guide.md`, `cdsq/checks/sound.toml`).
- **how to spot it**: Look at the spectrogram above `6 kHz` (unless `dark`/`low` was ordered) and compare `500–2,000 Hz` energy against `low` and `high` bands on `bed`/`sparse` entries.
- **what to do**: Keep airy upper detail clear unless `dark` is specified, and carve `500–2,000 Hz` space on `sparse` beds.

## 6. Identical or uneven repeated takes
- **what goes wrong**: Repeated UI taps, footsteps, or ticks sound machine-gun identical, or one take jumps `> 3 dB` louder/quieter than its siblings (`cdsz/guide.md`).
- **how to spot it**: Compare rows in the multi-take picture: waveforms should differ in fine grain and slight modal ring while sharing comparable overall envelope, duration, and RMS energy.
- **what to do**: Vary RNG seed, pitch (`±3%`), and decay (`±8%`) per take, and draw/level takes within `3 dB` energy tolerance.

## 7. Abrupt cutoffs, DC drift, or clipped transients
- **what goes wrong**: Non-loop sounds end with a non-zero sample step (audible click), carry DC bias, or overshoot `-1.0 dBTP` true peak (`cdsq/checks/sound.toml`).
- **how to spot it**: Check waveform ends against the zero line, inspect DC offset and true peak in the summary strip, and look for flat-topped waveform peaks or vertical spectral splash at the tail.
- **what to do**: Apply smooth `>= 3 ms` raised-cosine end fades on non-loops, high-pass / remove DC mean, and keep true peak `<= -1.0 dBTP` (`<= -3.0 dBTP` for continuous ambience).

## 8. Harsh or scolding UI cues and oversized tails
- **what goes wrong**: Error cues sound like aggressive buzzers/sirens, or UI cues linger with long reverb tails that collide with speech (`cdsz/guide.md`).
- **how to spot it**: Inspect error cues for harsh high-frequency saw/square harmonics and check tail decay (`<= 250 ms` for crisp UI cues unless `ring-out` was ordered).
- **what to do**: Voice non-scolding errors with warm low-mid wood/marimba descending intervals and keep UI tails tight and dry unless room reverb is requested.

## 9. Unmarked events or drifted marks vs audio transients
- **what goes wrong**: Downstream film or motion editors cannot cut to hits, notes, or loop seams because marks are omitted or placed off the actual acoustic onset (`cdsz/guide.md`).
- **how to spot it**: Compare dashed mark lines on the waveform/spectrogram picture against the visible onset spikes and loop wrap boundary.
- **what to do**: Emit a `Time` mark for every hit, note onset, and loop seam at the exact millisecond of physical contact/onset, even in `rough` mode.

## 10. Imitation of a known brand mark
- **what goes wrong**: A generated jingle echoes a famous commercial audio logo (e.g. a well-known four-note or five-note trademark chime).
- **how to spot it**: Read the pitch sequence, rhythm, and timbre in the brief and spectrogram alongside known trademarks.
- **what to do**: Reject or regenerate using fresh interval proportions, rhythm, and voicing rules rather than copying any existing mark.
