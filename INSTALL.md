# Installation from Git

Install Git, a recent Rust toolchain and native build dependencies. On Arch:

```bash
sudo pacman -S --needed git base-devel rust wayland libxkbcommon vulkan-icd-loader libglvnd
```

On Debian/Ubuntu:

```bash
sudo apt install git build-essential pkg-config libwayland-dev libxkbcommon-dev libvulkan1 libgl1
```

On Fedora:

```bash
sudo dnf install git gcc pkgconf-pkg-config wayland-devel libxkbcommon-devel vulkan-loader libglvnd-gl
```

For Debian/Ubuntu/Fedora install a sufficiently recent Rust toolchain (see https://rustup.rs/) if your distribution toolchain is too old. Ensure a working GPU driver is present. NixOS uses the included shell.nix and needs Git and nix-shell.

```bash
git clone https://github.com/HroftKopf/hks-shell.git
cd hks-shell
bash install.sh
```

The installer never invokes sudo, edits compositor settings or overwrites existing user configuration. Use `~/.local/bin/hks-shell` or add `~/.local/bin` to the PATH of your graphical login session.

## Niri

Replace old checkout-specific hks-shell startup and keybind entries; do not duplicate them. Use the actual absolute paths printed by the installer, particularly if XDG_DATA_HOME is customized. Example with default XDG paths (replace USER):

```kdl
include "/home/USER/.local/share/hks-shell/niri.kdl"
spawn-at-startup "/home/USER/.local/bin/hks-shell" "--daemon"
```

Inside your existing `binds` block, if Mod+R is free:

```kdl
Mod+R { spawn "/home/USER/.local/bin/hks-shell"; }
```

Review existing blur and layer rules before including the fragment. Validate your Niri configuration. Other Wayland compositors need layer-shell and viewporter support; visuals and clipboard support differ. X11 is not supported.

## Update and remove

```bash
git pull --ff-only
bash install.sh
```

Stop the old daemon (for example `pkill -TERM -u "$USER" -x hks-shell`, or `hks-shell-bin` on NixOS) and start the new version. Before uninstalling, remove the managed include/startup/bind references from your compositor config; otherwise it may refer to a missing file.

```bash
bash uninstall.sh
```

The user configuration and history are preserved. Compatibility wrapper `run.sh` delegates to the installed program.

## Continuous-corner preview

The new outer contour uses `[glass] corner_transition = 0.56` (V3). Existing
configs are preserved: for the cleanest edge also set `edge_alpha_scale = 1.0`,
`highlight_strength = 0.0`, and `edge_feather = 0.75`. Niri 26.04+ should
advertise `ext-background-effect-v1`; the client requests its own blur region.
Update the included Niri fragment to the installed version, and remove any
inline forced blur or shadow rule matching the new `hks-shell-continuous`
namespace. Without the protocol, the old circular Niri rule is the fallback.
The custom path draws a client-side shadow; keep compositor shadow disabled.
The included Niri fragment suggests weaker global blur (2 passes, offset 2.0).
If you already have a global blur block in config.kdl, edit that block instead
of adding a duplicate. Global blur settings affect other windows as well.

Optional live settings under `[glass]` (defaults shown):

```toml
outline_width = 0.9
outline_opacity = 0.35
outline_color = "#FFFFFF"
shadow_opacity = 0.16
shadow_softness = 14.0
shadow_offset_y = 4.0
```

Radius and corner_transition changes tween over 180 ms on the custom path.
The blur/input region still uses integer Wayland surface coordinates; some
compositor-side stair-stepping can remain, especially at fractional scales.

Shadow softness is now Gaussian sigma in logical pixels (1–18); the tail
fades to zero before the 96px transparent margin. The signed-distance Gaussian
is a local approximation, not a full two-dimensional convolution. For an
especially subtle shadow try opacity 0.12, softness 14, offset_y 3.

The client shadow is masked strictly outside the glass contour, with greater
intensity below the panel. It never contributes inside the silhouette.
Keep Niri's shadow disabled for the continuous namespace.

## All launcher states

The outer V3 contour, independent outline, exterior-only shadow and
client blur/input region are shared by the empty search bar, browse and search
results (apps, files, clipboard, recent), no-results messages and calculator
panels, including wrapped answers and animated resizing. The collapsed V3
shape is unchanged at the default radius. Expanded panels retain the same
corner extents (27px vertically, 39.26px horizontally at 25 / 0.56), but the
curvature progressively eases into vertical straight sides as those grow.
Both joins have zero endpoint curvature in the continuous model; the GPU and
blur region use the same sampled curve. The shadow is calculated from the
actual current displayed area on each frame, never from a mode or target
height. Its configured softness/offset/opacity describe the compact reference;
larger areas smoothly add up to 7px sigma and 2px offset, reducing opacity by
up to 18%. It remains outside the contour, strongest below. Internal
chips, row highlights and calculator card keep their existing separate style.

The exterior shadow now follows the entire perimeter with continuous
normal-dependent weighting (top 0.18, sides 0.42, bottom 1.0), retaining the
size-dependent softness/opacity and strict zero shadow inside the glass.
The outline uses disjoint inner/ring coverage and isotropic derivative AA.
The results viewport keeps a 9px bottom inset; glyphon uses a matching safe
rectangle for result text and icons. This is not a full curved glyph mask.

## Spotlight reference geometry

Supersedes earlier fixed-extents V3 descriptions: `corner_radius = 25.0` is
now the actual radius of the circular middle arc. `corner_transition = 0.56`
uses the approved Spotlight HTML symmetric curvature ramps (0.45 * smoothing
per end) when there is enough room. The compact panel fits the transition
lengths to its height without anisotropic scaling. At 25 / 0.56 the expanded
corner extends about 31.78 logical px in each direction including smoothing.

## Fixed corners (current)

The symmetric Spotlight corner is now fitted once to the compact 55px search
bar, then reused at every panel height. The requested arc radius is capped by
27px minus up to 2px of smoothing room (25px at 56% smoothing). The longest
symmetric HTML ramps within the requested smoothing and available extent are
selected by bisection. No curve rebuild on resize; only config changes rebuild
it. Previous adaptive-height descriptions are superseded. The shadow remains
area-dependent. Surfaces unexpectedly smaller than the compact bar may still
require defensive uniform corner scaling.

The compact panel is now 56 logical px tall. Its centre is 28px and the
fixed corner extent is at most 27.5px with the existing half-pixel inset.
At 56% smoothing the maximum effective arc radius is 25.5px. The curve
is still fixed across panel heights.

## Current 56px geometry

`corner_radius = 28.0` now denotes the full smoothed corner extent, not the
radius of the middle circular arc. With `corner_transition = 0.56` the middle
arc is approximately 22.02px. The full symmetric HTML transition is retained.
The curve and size are fixed during panel resize; fractional-scale buffer
rounding is accounted for once at curve creation. Existing configurations
must set corner_radius to 28.0 explicitly. Earlier radius definitions are
superseded.

## Current circular baseline

The compact search bar is 54 logical px tall. Default corner_radius is 27.0
and corner_transition is 0.0 (ordinary circular rounding, with pixel AA
retained). Existing user configurations should set these values explicitly.
This supersedes earlier compact-height and smoothing defaults.

## Directional corner smoothing

Set `corner_transition = 0.56` to enable the horizontal curvature ramp.
At the compact height of 54px the cap retains a circular middle arc and no
vertical join ramp. As panel height grows, the vertical ramp smoothly grows
from zero to the horizontal ramp over about 19 logical px of added height.
The vertical corner extent is fixed; horizontal extent changes as the curve
becomes symmetric. Setting transition to zero restores the circular baseline.

## Current local side splice

Defaults: corner_radius = 27.0 and corner_transition = 0.64. The compact
horizontal transition and circular arc radius are retained during expansion.
Only the end of the circular arc is locally spliced into the vertical side;
its horizontal extent stays fixed and the vertical extent grows slightly to
accommodate the added transition. Previous whole-corner normalization is
superseded.

The local side splice now uses twice the previous angular budget. At 27px
and 64% smoothing, the splice extends about 20.3 logical px along the side,
with about 3.66px horizontal deficit. The compact contour is unchanged.

## Matched curvature ramps (current)

Both joins now use the same smoothstep curvature law in physical arc-length
units. The compact horizontal ramp and true circular radius are preserved;
the vertical ramp grows smoothly with available height and matches the
horizontal length at full expansion. A small horizontal extent increase is
necessary to preserve the circle without a curvature overshoot. This replaces
the quintic side splice. The configured 27px / 64% defaults are unchanged.

## Logical coordinate migration (stage 3.1)

RenderContext retains design dimensions separately from raster buffer sizes.
The outer geometry and shader use logical dimensions, with independent
actual x/y raster factors. Glyphon still uses its nominal uniform raster
scale; full text/icon and per-axis padded blur alignment are follow-up work.
No supersampling mode is enabled yet. Default corner_transition is 1.0.

## Stage 3.2: shared raster transforms

Text origins, caret layout and result clipping use logical coordinates and
per-axis raster factors. Glyphon uses the vertical raster factor for its
single glyph scale, so residual horizontal glyph-size differences from
fractional buffer rounding are possible. Text viewport follows the intro
transform. Blur uses independently converted x/y padding. No HiDPI yet.

## Stage 3.3: scale regression tests

Test the shared coordinate inverse and conservative blur regions with
`cargo test --locked`. Coverage includes 1.0, 1.1, 1.2, 1.25, 1.5, 2.0,
compact and expanded heights and intro transforms. Numerical model checks
are not a replacement for compiling Rust or exercising the actual GPU and
Wayland compositor. HiDPI remains disabled.

## Visual regression rollback

The stage 3.2 Glyphon text layout and animated viewport changes caused visual
regressions on the actual compositor. Restore the previously approved glyph
placement and viewport path verbatim, including the original physical anchor
conventions. Keep the logical glass geometry and coordinate/blur tests for
isolated verification. Do not enable supersampling before visual acceptance.

## Native fractional text scaling: reference-anchor migration

Keep the visually approved 1.2 text layout as the reference. Convert only
legacy unscaled physical anchors into logical lengths (reference / 1.2),
then apply the nominal current raster scale. Already-scaled positions,
font metrics, icon geometry, animation viewport and glass are unchanged.
This deliberately avoids height-dependent glyph scaling. Test at 1.2 first,
then at 1.0, 1.4 and 1.6. No supersampling or dynamic scale change is included.
