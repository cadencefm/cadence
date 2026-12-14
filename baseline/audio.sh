#!/bin/sh
# Audio reference set: full renders of every example project, two stem
# exports, each factory kit rendered twice, both example takes and the
# listening-review passages. Writes a hash manifest. Uses an isolated config.
#
#     audio.sh <checkout> <output directory>
set -u
R=$1
B=$2
mkdir -p "$B/renders" "$B/stems" "$B/kits-a" "$B/kits-b" "$B/takes" "$B/audition" "$B/cfg"
cd "$R" || exit 1
export CADENCE_CONFIG_PATH="$B/cfg/config.json"
log() { printf '%s %s\n' "$(date +%H:%M:%S)" "$*" >> "$B/log.txt"; }

log "head $(git rev-parse --short HEAD); code changes: $(git status --short -- crates src tools examples Cargo.toml Cargo.lock | wc -l | tr -d ' ')"
log "build release"
cargo build --release --locked --bin cadence >> "$B/build.log" 2>&1 || { log "release build FAILED"; exit 1; }
BIN="$R/target/release/cadence"

for p in examples/*/project.json; do
  ex=$(basename "$(dirname "$p")")
  log "render $ex"
  "$BIN" --sample-roots-only --project "$p" --render "$B/renders/$ex.wav" \
    --render-report "$B/renders/$ex.report.json" --sample-rate 48000 >> "$B/render.log" 2>&1 || log "render $ex FAILED"
done

log "debug-build render of demo, to compare with release"
"$R/target/debug/cadence" --sample-roots-only --project examples/demo/project.json \
  --render "$B/renders/demo.debug-build.wav" --sample-rate 48000 >> "$B/render.log" 2>&1 || log "debug render FAILED"

for ex in demo iron-circuit; do
  log "stems $ex"
  "$BIN" --sample-roots-only --project "examples/$ex/project.json" --stems "$B/stems/$ex" \
    --bars 16 --sample-rate 48000 >> "$B/render.log" 2>&1 || log "stems $ex FAILED"
done

for run in a b; do
  for p in factory-sources/*/project.json; do
    kit=$(basename "$(dirname "$p")")
    log "kit $kit ($run)"
    d="$B/kits-$run/$kit"; mkdir -p "$d"
    "$BIN" --sample-roots-only --render-kit "$p" --out-samples "$d/audio" --out-preset "$d/kit.json" \
      --out-synth-preset "$d/synth.json" --out-voices-dir "$d/voices" >> "$B/render.log" 2>&1 || log "kit $kit FAILED"
  done
done

for t in examples/*/takes/*.take.jsonl; do
  ex=$(basename "$(dirname "$(dirname "$t")")")
  log "take $ex"
  "$BIN" --sample-roots-only --project "examples/$ex/project.json" --take "$t" --take-tail-bars 2 \
    --render "$B/takes/$ex-$(basename "$t" .take.jsonl).wav" --sample-rate 48000 >> "$B/render.log" 2>&1 || log "take $ex FAILED"
done

log "audition"
cargo run --release --locked --example audition -- --output "$B/audition/sounds" >> "$B/audition.log" 2>&1 || log "audition FAILED"

log "hash"
( cd "$B" && find renders stems kits-a kits-b takes audition -type f | LC_ALL=C sort | while read -r f; do
    printf '%s\t%s\t%s\n' "$(shasum -a 256 "$f" | cut -d' ' -f1)" "$(stat -f %z "$f")" "$f"
  done ) > "$B/manifest.tsv"
log "done: $(wc -l < "$B/manifest.tsv" | tr -d ' ') files hashed"
