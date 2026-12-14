# Experimental liquid-rust backend

This standalone Cargo manifest builds the same hks-shell source tree with an extra backend enabled only for the existing Glass Lab scene. The normal root manifest and committed root Cargo.lock are intentionally unaffected by the dependency upgrade. This experiment requires Rust 1.99+ and resolves its own Cargo.lock on first build; the upstream Git dependency is pinned to e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4 (0.2.6). WGPU is pinned to 30.0.2, matching upstream's lockfile.

From the repository root:

```bash
cargo run --release --manifest-path experiments/liquid-rust-lab/Cargo.toml -- --glass-lab-scene
```

LMB drags the lens, Space compares with identity (no glass), MMB moves the window; Esc closes. The old binary still runs the original shader. This backend uses the existing background and Wayland input, renders the backdrop to an sRGB texture, and lets upstream liquid-rust render the final glass. The background is cached while the lens moves. The initial material is Clear with frost=0; no animation, so comparison isolates optics. Only content within this window is refracted. This does not install or modify Niri.

The first experimental build must resolve dependencies online; the root install.sh remains locked. After a successful experimental resolution, use --locked for subsequent builds with the local experimental lockfile. No compilation or visual validation was performed in the connector environment.

## Attribution

[liquid-rust](https://github.com/al1h3n/liquid-rust) by al1h3n, licensed MIT OR Apache-2.0. See the upstream [MIT](https://github.com/al1h3n/liquid-rust/blob/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4/LICENSE-MIT) and [Apache-2.0](https://github.com/al1h3n/liquid-rust/blob/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4/LICENSE-APACHE) license files. This is a dependency, not a source/history import. Retain the applicable upstream license notices in any distributed binary package containing it.

## Refraction tuning

The lens starts at strength 3 (refraction 1.0, bevel depth 44 points), using upstream Clear with frost=0. Keys 1, 2 and 3 select 0.7/30, 0.85/36 and 1.0/44 respectively. Space compares with identity. The footer identifies the upstream renderer and active strength. No custom displacement shader is substituted. The effect remains local to the test window.
