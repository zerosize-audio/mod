# XMOD survey: <plugin>

Give file and line for each answer.

## Repository
- Agent instructions and rules that limit changes:
- Branch policy, formatter, lints, pinned Rust version:
- CI systems, and what they install:
- Tests that need files which are not in the repository (firmware, presets):

## Rendering
- Function that renders a block:
- Thread it runs on (host's audio thread, or a worker behind a ring buffer):
- Engine sample rate, fixed or the host's:
- Longest block the engine is given:
- Latency between the host's input and that block:
- Order of work for one sample or tick:
- What runs behind the engine on another thread (effects, output gain):
- Shortcuts for silence or unused features that a route must open:

## Voices
- Number, and who chooses the voice for a note (this code, or firmware):
- How to tell which voice is the newest, and which are silent:

## State
- Host parameters: where they are listed:
- Settings that only the saved state has:
- When the host restores a state (before or after audio starts):
- When the plugin is created only to be scanned:

## Sources: name, variable, range, rate

## Destinations: name, where it is last read, unit, range, rate

## Interface
- `zerosize-ui` or other; skins:
- Where tabs are listed, and every place that knows a tab by number:
