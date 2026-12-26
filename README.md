# MZ Studio — Rust core starter

MZ Studio is an early-stage project aimed at making video editing, motion graphics, 3D animation, audio and AI-assisted creative production work together in one local-first creative workspace.

This is an **experimental, independently runnable Rust core library**, not the full editor or an installer. It contains the following initial components:

| Component | What it does |
|---|---|
| Music and video clock | Maps exact tempo and rational-frame timing to audio samples, with bounded input and rounding. |
| Preview transport | Tracks play, pause, seek and loop state from an audio-sample clock. |
| Preview cache | Bounded RGB frame storage with generation/revision checks for stale results. |
| PCM mixer | Sample-aligned stereo mixing, gain, fades and separate stems, with bounded WAV conversion. |

No third-party crates, AI API keys, media downloads or paid services are required for this starter.

## Run locally

Install Rust (stable) and run:

```sh
cargo test --locked
cargo run --locked --example timeline
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

The example reports frame 30 at audio sample 48,000 on a 30 fps timeline.

## Direction

- A shared editable timeline connecting scene, motion, music and video documents.
- Local, deterministic rendering and incremental caching to reduce redundant work.
- Fast real-time preview and sample-accurate sound.
- Open/interoperable interchange and explicit fallbacks for unsupported effects.
- AI-assisted development and editing with bounded context, reusable skills, transparent validation and user control.

These are **goals**, not shipped editor features. This repository does not currently include a GUI, codecs, GPU compositor, 3D renderer, recording device, provider integration or production application. The local prototype is still undergoing staged migration. No public adoption or downstream dependency metrics are claimed.

## Contributing

Small, reproducible improvements and bug reports are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md). Please do not include private or copyrighted client assets in fixtures.

MIT licensed; see [LICENSE](LICENSE).

## Related project and upstream credits

[MZ Agent Hub](https://github.com/BrenMZ/mz-agent-hub) is maintained in its own repository. See [ACKNOWLEDGMENTS.md](ACKNOWLEDGMENTS.md) for the credited upstream projects and their contributors.
