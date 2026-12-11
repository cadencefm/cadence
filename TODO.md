# Cadence engineering backlog

Keep only outstanding work here. The [architecture](ARCHITECTURE.md), [interaction contract](docs/spec/lenses-and-interaction.md) and [engineering guidelines](AGENTS.md) define the acceptance criteria. See the [user guide](docs/guide/README.md) for the workflows.

## Release checks requiring hardware

- [ ] Exercise input and output device changes on a physical audio interface while playing. Check stream recovery, monitoring, recording, and transport position after a sample-rate or buffer-size change.
- [ ] Run a physical controller through MIDI Learn, note and CC recording, profile persistence, and device reconnect. Check pad and display feedback using the [device guide](docs/guide/06-devices-audio-and-midi.md).
