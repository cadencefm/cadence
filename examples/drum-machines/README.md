# Drum Machines

**32 bars · 126 / 128 / 130 / 126 BPM · 4 pure-synthesis drum sections · ~1:00**

A 100% pure-synthesis multi-kit drum machine showcase loading `TR-909 Synth`, `TR-808 Synth`, and `EDM Kit Synth` across six shared-instrument lanes, four reusable conductor sections, eleven Launch Bank clips, and a studio `Drums` group bus with stereo `Room` (Reverb) and `Echo` (Delay) returns into a Master `Limiter`. Zero audio sample files are loaded — every kick, snare, clap, rimshot, tom, conga, cowbell, clave, maraca, hi-hat, ride, and crash cymbal is synthesized live in real time by Cadence's modular Rack DSP.

[Project](project.json) · [Build script](build.jsonl) · [Arrangement Space Spec](../../docs/spec/arrangement-space.md) · [Modular Rack Guide](../../docs/guide/03-instruments-and-sound.md)

## Sections & Styles

| Section | Bars & Feel | Active Kit(s) & Voices |
|---|---|---|
| **1 · `909 Warehouse`** | Bars 1–8 · `126 BPM` · `12%` shuffle | **`TR-909 Synth` (all 11 zones):** Classic 2-bar `909 Groove` (`BD 36` four-on-the-floor + step-15/31 pickup, bar-1 `CR 44` modal/ROM crash splash, `SD 37` + `CP 43` backbeat + ghost snares + step-30 fill, `CH 42`↔`OH 46` choke groove), joined in bars 5–8 by `RD 45` bell ride, `RS 41` rimshot syncopation, and bar-8 `HT 40 → MT 39 → LT 38` bridged-T tom turnaround. |
| **2 · `808 Electro`** | Bars 9–16 · `128 BPM` · `8%` swing | **`TR-808 Synth` (all 16 zones):** Syncopated Detroit/Miami 808 boom `BD 36`, dual-sine `SD 37` + 4-burst `CP 43` backbeat, `RS 41` rim accents, 6-oscillator CMOS square `CH 42`↔`OH 46` choke hats and `CY 45` cymbal splash, paired with the `CB 44` cowbell hook, `CL 50` 3-2 clave, `MA 51` 16th maracas, `LC 47 / MC 48 / HC 49` conga tumbao, and bar-16 `HT 40 → MT 39 → LT 38` tom fill. |
| **3 · `Club Break`** | Bars 17–24 · `130 BPM` · `4%` swing | **`EDM Kit Synth` (all 11 zones):** Four-bar syncopated breakbeat (`BD 36`, `SD 37` ghost notes, `RS 41` modal rim bar) dropping into a four-bar club anthem (`BD 36 + SD 37 + CP 43`), topped with fast `CH 42`↔`OH 46` FM hats, `CR 44` dual-plate crash impact, `RD 45` bell ride, and bar-24 `HT 40 → MT 39 → LT 38` tom turnaround. |
| **4 · `Machine Jam`** | Bars 25–32 · `126 BPM` · `10%` shuffle | **Hybrid All-3 Synth Kits:** Layered cross-machine groove combining `TR-808 Synth` deep sub boom, conga tumbao, cowbell, and clave (`808 Main` + `808 Perc`), `TR-909 Synth` 6-bit ROM hats, ride, crash, and rimshot (`909 Tops`), and `EDM Kit Synth` punchy layered backbeat and tom turnarounds (`EDM Main`). |

## Open, rebuild & render

```sh
# Open Drum Machines in Cadence
cargo run --release -- --project examples/drum-machines/project.json

# Rebuild project.json from the typed JSONL actions in build.jsonl
cargo run --release -- --empty --preset-dir presets \
  --script examples/drum-machines/build.jsonl \
  --output examples/drum-machines/project.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release -- --project examples/drum-machines/project.json \
  --render drum-machines.wav --render-report drum-machines.report.json
```
