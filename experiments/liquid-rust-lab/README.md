# Experimental liquid-rust backend

This standalone Cargo manifest builds the same hks-shell source tree with an extra backend enabled only for the existing Glass Lab scene. The normal root manifest and committed root Cargo.lock are intentionally unaffected by the dependency upgrade. This experiment requires Rust 1.99+ and resolves its own Cargo.lock on first build; the upstream Git dependency is pinned to e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4 (0.2.6). WGPU is pinned to 30.0.2, matching upstream's lockfile.

This standalone manifest enables `lab` by default. The root manifest's
`--features lab` build uses the built-in shader and requires no extra Git dependency.

Run from the repository root.

```bash
cargo run --release --manifest-path experiments/liquid-rust-lab/Cargo.toml -- --glass-lab-scene
```

LMB drags the lens, Space compares with identity (no glass), MMB moves the window; Esc closes. This backend uses the existing background and Wayland input, renders the backdrop to an sRGB texture, and lets upstream liquid-rust render the final glass. The background is cached while the lens moves. The initial material is Clear Bar with light frost and low dispersion; no animation, so comparison isolates optics. Only content within this window is refracted. This does not install or modify Niri.

The first experimental build must resolve dependencies online; the root install.sh remains locked. After a successful experimental resolution, use --locked for subsequent builds with the local experimental lockfile. No compilation or visual validation was performed in the connector environment.

## Attribution

[liquid-rust](https://github.com/al1h3n/liquid-rust) by al1h3n, licensed MIT OR Apache-2.0. See the upstream [MIT](https://github.com/al1h3n/liquid-rust/blob/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4/LICENSE-MIT) and [Apache-2.0](https://github.com/al1h3n/liquid-rust/blob/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4/LICENSE-APACHE) license files. This is a dependency, not a source/history import. Retain the applicable upstream license notices in any distributed binary package containing it.

## Refraction tuning

The lens starts at strength 3 (refraction 1.0, bevel depth 40 points, frost 1.8), using upstream Clear Bar. Keys 1, 2 and 3 select refraction/depth/frost 0.78/28/0.8, 0.90/34/1.2 and 1.0/40/1.8 respectively. Dispersion is 0.05. Space compares with identity. The footer identifies the upstream renderer and active strength. No custom displacement shader is substituted. The effect remains local to the test window.

The lab uses Rounded(30) with room for Apple's 60% continuous-corner profile in the 96pt height. The background and complete optical result are rasterized at 2x per axis and resolved with four linear-light samples per surface pixel. The extra textures are reused while dragging; native resolution is used if the GPU texture limit prevents 2x. The upstream shader and ordinary shell rendering remain untouched. This is SSAA, not a post-process blur of the final image.
