# Verification

How a change to Cadence is checked. Contributor rules live in [CONTRIBUTING.md](https://github.com/cadencefm/cadence/blob/main/CONTRIBUTING.md), [ARCHITECTURE.md](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) and [AGENTS.md](https://github.com/cadencefm/cadence/blob/main/AGENTS.md).

## What the compiler checks

Cargo resolves declared dependencies, so a crate cannot reach what its manifest does not list. Rust checks access to private state, the capabilities named at each call site and the exhaustive handling of closed sets. Architecture is held there. No test, script or CI step reads source code to police it.

## Gates

The gates are listed in [AGENTS.md](https://github.com/cadencefm/cadence/blob/main/AGENTS.md#4-verification-gates) and run in `.github/workflows/ci.yml`: formatting, Clippy with and without the `gui` feature, every test in the workspace, and the documentation build. Tests sit beside the code they test and reach it through the interface a caller uses. They build their own fixtures and read no file they did not make.

`cargo test -p cadence-engine --lib` also guards the debug stack: large engine structures are boxed, and a test that overflows is a defect in the code.

## Sound

Offline renders are byte-identical from run to run on one machine. A change that is meant to leave the sound alone is checked by rendering before and after and comparing. A change that is meant to alter the sound is checked by listening to both in the same passage, and the owner's ear decides.

While the editor is rebuilt, the released editor's renders of every example and factory kit can be made again and heard beside the rebuilt editor's; [`baseline/`](https://github.com/cadencefm/cadence/blob/main/baseline/README.md) says how. They are something to measure against, not the standard: where the two differ, the difference is judged on its merits, and a rule worth keeping is held by a test that states it, never by matching a recording of what the released editor did.

## Screen and feel

Tests can show that the code does what it was written to do. Whether a workflow is right is found by using it. Drive the editor through its control protocol, with the pointer and the keys, and look at what it draws: at 85%, 100% and 150% scale, in both themes, against the [design system](spec/design-system.md). Judge whether the result is clear and keeps the musician in context, not only whether it matches a recorded image.

## Musical workflow verification

Record the commit, platform, build options, device, fixture and observed result with each check. Distinguish actual live playback from an offline render, hardware from simulated input and opening a command from completing its workflow. A passing controller test cannot establish how readily a musician can reach an action.

| Exercise | Observable result |
| --- | --- |
| First session | From a clean checkout with Git LFS assets, start Material Sketch with isolated preferences, play it and find the Bank, a source and its instrument. From Moving, follow Moving Lead to Harmony, find Bass notes as another consumer, then return to the same occurrence. Check the return trip after pinning and maximizing a tile. Create a phrase from an empty project through the GUI, edit several notes together, undo, save and reopen it. |
| Shared material | In Afterglow, pin Chord Cell through Arp Shimmer and select Lush Pad in Score. Follow the respective Sound Rack links to Glass Arp and Supersaw. Return to the same step and visit. Check a visit edit against the other Build and undo. |
| Timing | Compare a 14-step phrase against a 16-step bar. Check reversed and scaled readers, an offset branch, a pickup and explicit Silence against the evaluated events. |
| Performance | Stage a launch at a cycle boundary, record a take, reopen and replay it. Compare the chosen [kept intervals](spec/material-and-timing.md#keeping-a-performance) with replay, including a change inside a bar. Check cancellation, undo and recovery after a failed save. |
| Audio and control | Verify device status, output and input monitoring, MIDI Learn, release on loss of input, and the distinction between a ride and a written value. Render a demo and its stems, reopen a bundle away from its original assets and compare the audible result. |
| Remote operation | Use an explicit socket in an isolated session. Verify the project and revision, execute an edit and reject a stale request. Compare state, rendered frame, speaker tap and a render of the corresponding passage. |
