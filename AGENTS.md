# Cadence Agent & Engineering Guidelines

Read [`ARCHITECTURE.md`](ARCHITECTURE.md), this file, and the documentation of the crate you are about to change before designing, editing or reviewing code. While the workspace is being built out, read [`REFACTOR.md`](REFACTOR.md) as well: it says what is built, what is not, and in what order.

## 1. Core Engineering Philosophy

- **The scaffold is authoritative.** Every crate exists with its public types, traits and documentation. A part that is not built is a `todo!()` at the place it belongs, and `cargo clippy` lists them. Build by filling those in. When the scaffold itself is wrong, change it deliberately, in its own commit, with its documentation, and say so.
- **Nothing known to be wrong is carried.** Fix it, change the scaffold, or leave a `todo!()` at the spot that says what is missing. Do not keep a list of things to come back to anywhere else.
- **Pre-release, zero legacy.** Never add a backwards-compatibility shim, a schema converter, a transitional adapter, a forwarder, a re-export that hides a move, or a dead-code fallback. When a model or interface is wrong, replace it and update every caller, test and example in the same change.
- **Code describes the present; git is for history.** Never write a filename, test name, fixture, doc comment, comment or string that narrates an audit, a phase, a sprint, a wave, an item number, a "fix for", a "regression", a workaround, or an architecture that is gone. Code, tests and comments describe the current domain and its invariants.
- **The compiler holds the architecture.** Enforce a boundary with a crate dependency, a type, a private field, a trait or an exhaustive match. If a rule cannot be expressed that way, test it through behaviour or drop it.
- **Never use a source scanner as a test or a guarantee.** Do not write, add or keep a test, script, build step or CI check that searches, tokenizes or parses source code to police architecture, ownership, duplication or code shape. Reading the source while reviewing is fine.
- **Current behaviour is evidence, not the specification.** The editor as released is at commit `191bc75b` for reference. What it does is judged on its merits before it is rebuilt, and nothing is ported from it file by file.
- **MIT licensed, self-contained tests.** Never read, copy, commit or depend on the private gitignored `./samples/` folder. Tests build synthetic fixtures or use committed MIT assets.
- **Pushing.** Push a working branch whenever a remote copy is useful. Never rewrite remote history or force-push without explicit discussion with the owner.

### How to build a part

1. Find its place in the scaffold: the crate in the [architecture's table](ARCHITECTURE.md#the-workspace), then the module its crate documentation names. Each of `cadence-session`, `cadence-workspace` and `cadence-view` documents how to add the things it holds.
2. Identify the owner of the state it touches and the capabilities it needs. Ask for those and nothing wider. If a capability is missing, add it to its owner.
3. Write it against the interfaces. If you find yourself wanting a wider dependency, a public field, a clone of an owner's state, or a second implementation of something, stop: the boundary is missing somewhere and that is the thing to fix.
4. Test it through the interface a caller uses, beside the code it tests.
5. Remove the `todo!()` it replaces. Leave new ones only for parts that genuinely are not built.

Product questions go to the owner: what the editor should do, what a thing is called, how it should feel. One that what most DAWs do or what a musician expects already settles is settled that way and written down where it is built; the owner is asked what convention does not settle. Implementation choices are yours to settle; settle them and move on.

## 2. Hard Invariants

Crate boundaries are the table in [`ARCHITECTURE.md`](ARCHITECTURE.md#the-workspace). Adding a dependency outside it is an architectural change, not an edit. Beyond that table:

- **Pure crates take values and return values.** No file, device, thread, clock or environment variable below `cadence-store`, `cadence-audio-io`, `cadence-gpu` and the program.
- **What the audio thread runs is real-time code.** Zero heap allocation, zero locks, zero unbounded channels and zero `unwrap`, `expect`, `assert!` or `panic!` on any path it runs: in `cadence-engine`, and in whatever the engine calls in the crates below it. A function that refuses its arguments by stopping is a `const fn` called in a constant, where it stops the build instead, and a parameter table lends specifications made when the program was built. `cadence-engine` composes `cadence-dsp` and never re-implements signal math. Large engine structures are boxed so `cargo test -p cadence-engine --lib` does not overflow a debug stack.
- **Unclipped 32-bit float.** No hidden soft clipping. Level is clamped once, where sound leaves for a device or a file.
- **One specification per parameter**, in `cadence-notation` and the table of the crate that owns the parameter. Never format, parse, clamp or nudge a parameter anywhere else.
- **Bounded I/O.** Every read from disk has a cap. Every write replaces a file wholly or not at all.
- **Destructive flows confirm.** Opening, importing, loading and quitting over unsaved work ask first.
- **The design system governs the screen.** Follow [`docs/spec/design-system.md`](docs/spec/design-system.md). Colours and lengths live in the theme and the layout engine's one table. A lens names sizes; it never writes one.

## 3. Smell Radar

While reading or changing code, look for these. Fix what is in scope. Report what is not, with `file:line`.

A smell that lives only in a report is lost. Each one you report is, in the same change, one of these, and the report says which:

- **fixed**;
- **marked where it is**, as a `todo!()`, when the thing is not built;
- **planned**, when it belongs to a step of [`REFACTOR.md`](REFACTOR.md): name the step, and add a sentence to it if the step does not already cover it;
- **listed** under its crate in [`baseline/closing-pass.md`](baseline/closing-pass.md), when the code is built and working and the fix belongs to another change.

When the rebuild's two files are gone, raise it with the owner for an issue.

A breach of a hard invariant is not a smell, and is never planned or listed. It is fixed in the change that finds it, whoever wrote the code and whatever the change was for. A change that cannot hold the fix stops, and its report says so before anything else.

1. **God structures and parallel match ladders.** A new field on a hub where an owner should hold it, or a new arm in N matches where one table or trait would do.
2. **Snowflake paths.** A preset, command or flag that creates or changes something outside the one path for it.
3. **Duplicated logic and magic numbers.** A second parser, formatter, formula, validation or bound; a literal length, colour or coefficient outside its table.
4. **Leaky variants.** An internal-only case on a public enum, rejected by scattered checks.
5. **Ad hoc conversion and silent loss.** Inline unit maths, a clamp that hides a non-finite value, a load or save path that drops metadata.
6. **Encapsulation leaks.** A shadow copy of authoritative state, a public field on an owner, raw mutable access handed out, a caller repeating an owner's precondition.
7. **Asymmetric siblings.** A capability wired for some members of a closed set and silently missing for the rest.
8. **Messages where a call would do.** An enum built to ask another part of the same process to do something, or returned to say what the caller should do next.

## 4. Verification Gates

Run these before reporting work as complete, and report exact results:

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings -A clippy::todo`
3. `cargo clippy --no-default-features --all-targets -- -D warnings -A clippy::todo`
4. `cargo test --workspace`
5. `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`

`-A clippy::todo` is there while parts are unbuilt, and the count of `todo` warnings from `cargo clippy --workspace` is the measure of what remains. Report it. The gates gain an audio comparison and a screenshot inspection when the paths they check exist; [`docs/verification.md`](docs/verification.md) says what there is to compare against.

The gates do not review. A change lands on the working branch only when someone who did not write it has read its whole diff against the hard invariants and the smell radar. Whoever hands work to another agent reads what comes back, or has a reviewer who did not write it read it, before merging it. Passing gates and the author's own report are not that reading. Each thing that reading finds is settled before the change lands, as §3 settles a smell: fixed, marked, planned or listed, and a breach of a hard invariant fixed. A finding the author judges wrong is answered where the reviewer raised it, with the reason, and the reviewer or the owner settles it.

Every completion report says what was built, what is still `todo!()`, and ends with **`### Smells / Follow-ups Spotted`** (or `None spotted`).
