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
