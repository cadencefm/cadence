## Summary

- Describe what changed and why.
- Link completed issues with `Closes` and partial work with `Refs`.

## Design and review

- What can a musician or caller do now? Which operation owns the change?
- For a boundary change, what bypass disappeared? Point to the type or behavioral test that protects it.
- As the reviewer, try a plausible next change independently. What mistake did you try, and what stopped it?

## Production-grade quality

- **Regression testing** — What must stay stable? Which deterministic results were byte-identical, and which changes were intentional?
- **Quality assessment** — What target did you set before implementation? Describe the listening, visual, interaction or performance evidence, tradeoffs and any recalibration. For sound or interaction changes, what happens at the extremes, to neighboring parts and when you turn back or undo?

## Follow-ups

<!-- https://github.com/cadencefm/cadence/blob/main/CONTRIBUTING.md#follow-ups -->
- What did you fix along the way?
- Link the issue for anything the maintainer agreed to leave and the check still needed, or write “None”. Include intermittent failures and rerun results.

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo clippy --no-default-features --all-targets -- -D warnings`
- [ ] `cargo clippy --workspace -- -D warnings`
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
- [ ] `cargo test -p cadence-engine --lib`
- [ ] `cargo test --workspace`
- [ ] `cargo test --release --test audio_invariants` *(if touching `core`, `engine`, or `examples`)*
- [ ] `cargo run --locked --profile release-fast --no-default-features --example factory -- check` *(if touching `core`, `engine`, `formats`, `presets`, `factory-sources`, or `factory-samples`)*
- [ ] Visual PNG inspection of GPU renders *(if modifying GUI rendering or layouts)*
