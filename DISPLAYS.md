# Displays

The Displays page queries active Niri outputs through the JSON IPC CLI using Python 3 (standard library only). It offers the monitor's advertised resolutions and refresh rates, fractional scale, rotation, logical resolution, and read-only VRR status. It uses the shared animated dropdown and smooth scroll components.

Changing a setting starts an independent 15-second confirmation watchdog. Keep commits the live change for the current compositor session; Revert, timeout or closing the settings process attempts to restore the prior value. Errors are shown in the page. No custom modes, output disabling, or automatic config.kdl modifications are performed. The user can set persistent output values in Niri config manually. A selectable read-only arrangement preview shows actual logical monitor positions and proportions. Drag-to-rearrange and VRR control are not implemented yet.

Reference: https://niri-wm.github.io/niri/Configuration%3A-Outputs.html and https://niri-wm.github.io/niri/IPC.html

Scale presets run from 80% to 300% in 20-percentage-point increments. Custom… accepts percentages from 75% to 300%, including fractional values; the actual scale reported by Niri remains visible in the selector. Apply (or Enter) starts the same 15-second confirmation watchdog. Cancel or Escape dismisses the editor without changing the display.
