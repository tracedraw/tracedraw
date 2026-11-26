# Contour docker layout design

## Intent

Make the Contour docker easier to scan by grouping its existing controls into clear sections with consistent spacing, following the supplied reference image. Preserve every control and its current behavior.

## Goals and constraints

- Keep all current contour settings and actions available.
- Change only the Contour docker composition; leave the Contour toolbar layout unchanged.
- Do not change values, defaults, tooltips, commands, or when settings apply.
- Use existing localization keys where possible; add translated section labels only if the current strings do not fit.

## Approaches

- **Recommended: docker-only grouped layout using the existing control logic.** Keep state synchronization and update handling shared, while laying out the docker controls in the sections below. This preserves toolbar behavior and avoids duplicating behavior.
- Reorder the shared controls. This is simpler but also changes the toolbar, which is outside the requested scope.
- Only improve wrapping. This keeps the current structure and does not provide the clearer grouping shown in the reference.

## Proposed arrangement

1. Contour alignment: the four existing direction choices, then Steps and Offset.
2. Corner: the existing corner join control.
3. Color blend: the existing blend mode and all three color controls.
4. Acceleration: the existing Object and Color sliders.
5. Actions at the bottom: Apply, Clear Contour, Break Apart, and Copy Contour From.

## Non-goals

No controls will be added or removed. The reference image's Link acceleration checkbox is not present in TraceDraw's Contour panel and will not be added. No contour behavior or control semantics will change. The toolbar will retain its current compact arrangement.

## Verification

Inspect the resulting panel at narrow and wide widths to confirm sections remain readable and every existing control is present. Verify the changes are limited to UI layout and localization if labels are needed.
