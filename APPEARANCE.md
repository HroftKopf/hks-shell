# Appearance

Settings → Appearance selects Light or Dark for hks-shell Settings, the launcher and newly opened notification banner windows. The selection is persisted as the root `theme` key in config.toml. The launcher daemon reloads the config automatically.

The same click writes `org.gnome.desktop.interface color-scheme` through GSettings (prefer-light or prefer-dark), verifies the value and reports failure separately from the shell setting. On Niri, applications using the GTK Settings portal can follow this preference. On Arch, install `gsettings-desktop-schemas` and `xdg-desktop-portal-gtk` if missing, and ensure the GTK Settings backend is selected. This does not forcibly overwrite GTK themes, Qt style configuration, apps' explicit theme choices, or Niri config. Older applications may not follow the preference. External theme changes are not automatically imported into hks-shell.

Launcher-specific controls now live in Settings → Launcher. Launcher opacity is an optional `glass.launcher_opacity` percentage (35–100); the slider previews the numerical setting and saves it on release. Reduce transparency forces fully opaque material without discarding the saved opacity. Corner radius and geometry remain read-only. The Launcher page uses shared smooth scrolling and one-third viewport bottom spacing.

Existing image artwork is not inverted. Automatic scheduled theme switching is not implemented.

Appearance presents fixed light and dark miniature previews. Both use the same system theme action. Settings uses one rounded window with a 90% opaque sidebar backing, a fully opaque content backing, and no sidebar divider or edge shadow. Controls remain fully opaque; the Wayland surface no longer advertises a fully opaque interior.

Settings requests native compositor backdrop blur exclusively beneath the translucent sidebar via ext-background-effect-v1. The rounded blur region follows the sidebar on resize; the right pane and foreground controls stay opaque. Compositors without the protocol retain transparency without blur.

The Settings window interpolates its light/dark palette over 200 ms with ease-in-out, including foreground and background colors, outlines and monochrome symbols (bounded SVG cache). Window opacity, sidebar blur, geometry, and preview artwork remain unchanged. Other applications follow their own theme transition behavior; the launcher and new banners use the saved theme, not this Settings animation.

The sidebar Search and the shared Back/Forward capsule use an opt-in analytic glass material: translucent neutral tint, directional rim reflections, soft bevel lighting, and the existing compact control shadow. Focus keeps the accent ring. This material interpolates with the 200 ms theme transition. It does not sample or refract the desktop; the existing native sidebar backdrop blur remains independent and the right pane stays opaque. No other settings controls or launcher geometry are changed.

Liquid Glass in Appearance offers Clear and Tinted, persisted as `glass.liquid_glass_tinted`. The two header controls share this preset; Tinted also increases default launcher opacity, unless explicitly overridden in Launcher. Settings glass samples a GPU snapshot of already painted local layers, bends samples near the contour and softly filters the material. The snapshot is copied only in a padded region around each control. It does not contain desktop/compositor pixels. The search capsule is fixed above the scrolling account and category layer; clicks remain on the search field when content passes under it. Sidebar native blur and its 90% backing remain unchanged. Other applications are not affected by this material preference.

Control refraction now uses a normalized 5×5 Gaussian-like backdrop filter, with 4.5 design-pixel sample spacing. Only already painted content is blurred; search text and navigation icons are composited afterward. Clear and Tinted retain their different tint opacity.

The search backdrop now uses a dense 25-tap-per-axis Gaussian (13 bilinear pairs/center samples per axis), rather than widely separated taps that produced ghosted letters. The search uses an isolated rounded mask for scrolling content; normal rows are clipped below the capsule, and the foreground search text is painted afterward. No scrolling pixels are intended to protrude above or around the search.

Settings glass revision separable-v2 uses separate GPU horizontal and vertical Gaussian passes (25 bilinear samples per axis, normalized, approximately 9 physical-pixel sigma), with a padded local snapshot. The isolated search source is subdued before frosting, and the final rounded mask is unchanged. GPU scissors now independently enforce glyph clipping at fractional scales. Settings prints its glass revision at startup so an old running window can be distinguished from the newly installed executable.

The normal scrolling sidebar viewport has an 18 design-pixel soft top edge, composited as a smooth alpha ramp before the hard scissor. The isolated refractive search source does not use that fade. This avoids sharp cut-off fragments immediately below the capsule, without drawing outside the protected header.

Appearance now uses a continuous Clear–Tinted material slider and a live GPU-rendered preview, showing the current wallpaper thumbnail when available, otherwise a built-in illustration. Changes update Settings immediately and write the shared material level during drag at most once per 40 ms, with a final commit on release. The launcher reloads its config through its existing loop. The shared level maps launcher alpha from 82% to 94%, and Settings control tint from 20% to 72%; explicitly moving this shared slider removes the old launcher-only opacity override. Reduce transparency still takes precedence. The sidebar no longer duplicates or fades categories: one scrolling scene is masked to the capsule opening plus the full viewport below, and the glass samples that scene in painter order.

Current revision (appearance-sync-v3 / continuous-scroll-v3): the sidebar mask extrudes the upper half of the search capsule through the viewport instead of cutting moving glyphs at its lower arc. The launcher tracks config inode, size, ctime and mtime and reloads unconditionally on opening, before reattaching the retained renderer. HKS_APPEARANCE_DEBUG=1 logs the actual config path, theme, material level and resolved alpha/tint. Appearance also loads the existing wallpaper preview asynchronously without changing wallpapers. Installing a binary does not replace a running daemon; restart the daemon once after upgrading to this revision, then subsequent settings changes should be live.

Current material tuning: the optical preview uses colored registration bands and crossing lines with a real refractive capsule, rather than a wallpaper or flat fill. The shared level now maps explicit launcher opacity from 46% to 94% and its analytic rim highlight from 0.22 to 0.08. The default retains 82% opacity (level 75), and the previous Tinted preset maps to 100. The launcher shader now consumes highlight_strength for directional rim lighting. Settings uses a stronger local displacement of up to 9 design pixels with an expanded sampling margin. Reduce transparency still overrides the launcher material and is reported in Appearance. A separate manual Launcher opacity can override density until the shared slider is moved. Neither the launcher shader nor the Wayland blur protocol samples or refracts compositor desktop pixels.


### Frosted and Liquid material profiles

In the full edition, choose **Settings → Appearance → System glass style**. Select Liquid Glass again after upgrading to regenerate a previously saved profile. The Clear–Tinted slider controls density separately. Switching styles clears the launcher opacity override. Reduce transparency still takes precedence.

Both styles request a backdrop region matching the launcher contour. In Settings, glass controls sample previously painted content inside the window. Desktop refraction behind the launcher requires compositor support.

| Style | Global Niri blur | Launcher on niri-lg |
| --- | --- | --- |
| Frosted Glass | 3 passes, offset 3.0 | Diffusion only, lens off |
| Liquid Glass | 1 pass, offset 1.5 | Convex lens with light diffusion (frost 1.8) |

The global blur setting affects other blur-enabled windows and layers. The [niri-lg](https://github.com/HroftKopf/niri-lg/tree/feature/hks-glass-26.04) lens rule matches only `hks-shell-continuous`. The compositor uses the client material region to exclude the shadow and unused transparent space. The 40 logical pixel bevel is capped at half the shorter side, or 27 pixels for a 54 pixel high launcher. The foreground is drawn over the refracted backdrop.

### Compositor selection

hks-shell validates the complete staged configuration with `niri validate`. It tries the niri-lg rule first, then the [Niri-glass](https://github.com/zaroutt/Niri-glass) extension, then ordinary Niri blur. Settings reports which Liquid profile was saved. Validation checks configuration compatibility. The running compositor must also support the selected profile.

If your session uses a different binary or a separate configuration, point Settings at the matching paths. Both overrides are optional.

```sh
HKS_NIRI_BIN=/absolute/path/to/niri \
HKS_NIRI_CONFIG=/absolute/path/to/config.kdl \
hks-shell --settings
```

On first use the helper backs up the regular Niri config file and appends an include for `hks-shell-system-glass.kdl`. A failed validation leaves the live Niri files untouched. The shell preference is still saved. hks-shell never installs or replaces the compositor.

### Liquid header optics refinement
The Liquid search and navigation capsules now have a low-density near-neutral tint (4–20%), no idle outline, and a lighter external shadow. Dark mode uses a backing-like tint instead of an elevated grey fill. The shader removes the broad white sheen and computes a narrow directional glint and opposing lowlight from the luminance of the actual sampled local background. Both blur axes use 16% of the Frosted radius and the refraction bevel narrows according to the control height. Focus styling and painter-order scrolling remain unchanged. The Frosted shader and material values remain unchanged. This targets the supplied light macOS reference without assuming the dark theme has identical colors.


### Standalone Glass Lab

The four developer commands require Full Shell with the `lab` feature.
The installer omits them from both editions. Build the developer binary
from the repository root with `cargo build --release --locked --features lab`.
Run `./target/release/hks-shell --glass-lab` to move a 240 × 96 lens over real windows. Drag with the left mouse button. Right-click or press Escape to close. Use `--glass-lab-flat` for the plain 28% opacity reference.

The optical lab refreshes a separate validated include, `hks-shell-glass-lab.kdl`, scoped to `hks-shell-glass-lab-liquid`. It leaves the global blur profile alone. The Wayland blur region stays unset because an explicitly empty region can suppress the entire background effect. On niri-lg the lens uses the launcher optics with zero frost so the bend is easy to inspect. Niri-glass uses its own optical rule. Stock Niri shows a clear capsule with a client-side rim and logs that desktop refraction is unavailable.

### Local refraction test scene (stock Niri)
`./target/release/hks-shell --glass-lab-scene` opens a separate 880×520 logical-pixel window containing a 240×96 draggable lens over color bands, a grid and light/dark text. The WGPU renderer snapshots the actual painter-ordered local background and samples it with an analytic circular capsule SDF and smooth 14px bevel displacement (18px coefficient). The lab samples the unblurred texture directly, with thin directional rim highlights and 3.5% tint. Space toggles refraction for A/B comparison; drag the capsule with the left button, drag outside it to move the window, Escape or right click closes. No compositor modification or desktop capture; the effect applies only inside this test window. Existing launcher, settings and desktop glass modes remain unchanged.


### Refraction Lab v2: convex optical bevel
Inspired by the public [WWDC25 Lensing overview](https://developer.apple.com/videos/play/wwdc2025/219/) and the independent [kube.io refraction derivation](https://kube.io/blog/liquid-glass-css-svg/), replace the earlier outward arbitrary displacement with a convex bevel cross-section and Snell-law ray bending (air to glass IOR 1.5, 26px bevel, 18px effective ray depth). The exact analytic capsule normal directs sampling inward, the slope goes smoothly to zero at the center, and blur remains zero. This is a simplified optical model, not Apple's implementation. LMB now always moves the lens (click elsewhere to reposition), MMB moves the window; arrow keys provide an additional way to move the lens. `HKS_GLASS_LAB_DEBUG=1` logs grab coordinates. The scene keeps polling Wayland while idle. No changes to the main UI.


### Experimental upstream liquid-rust backend
See [experiments/liquid-rust-lab/README.md](experiments/liquid-rust-lab/README.md). The experiment reuses the native lab scene and pointer handling, but passes the existing opaque background into the pinned upstream renderer with Clear/frost=0. The regular locked installation remains unchanged; no compositor integration is attempted.
