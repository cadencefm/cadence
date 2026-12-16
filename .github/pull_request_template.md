## Summary

- Describe what changed and why.
- Link any related issue (`Closes #...`).

## Design and review

- What can a musician or caller do now? Which operation owns the change?
- For a boundary change, what bypass disappeared? Point to the type or behavioral test that protects it.
- As the reviewer, try a plausible next change independently. What mistake did you try, and what stopped it?

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo clippy --no-default-features --all-targets -- -D warnings`
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
- [ ] `cargo test -p cadence-engine --lib`
- [ ] `cargo test --workspace`
- [ ] `cargo test --release --test audio_invariants` *(if touching `core`, `engine`, or `examples`)*
- [ ] Visual PNG inspection of GPU renders *(if modifying GUI rendering or layouts)*
