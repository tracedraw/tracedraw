# Contour Docker Controls Design

## Intent

Polish the Contour docker's controls after the first layout update: prevent selection styling from making alignment choices appear to shift, replace the Corner and Color Blend dropdowns with compact icon choices, improve vertical separation, and simplify the action area.

## Scope and constraints

- Change only the Contour docker presentation; keep the Contour toolbar unchanged.
- Preserve every setting, action, value, tooltip meaning, command, and apply timing.
- Alignment, corner, and blend choices use fixed-size icon buttons with consistent geometry and tooltips.
- Use the existing corner join pictures and add small direct/clockwise/counterclockwise blend-direction pictures.
- Add vertical spacing around the alignment and acceleration control groups.
- Keep Apply as a full-width labeled button with its icon. Put Clear Contour, Break Apart, and Copy Contour From together in a separate row as icon-only buttons with tooltips.

## Approaches

- **Recommended: fixed-size icon choices in the docker, reusing existing control behavior.** This matches the requested compact appearance and keeps the selected state from changing button geometry.
- Keep the dropdowns and add icons beside their labels. This retains labels but does not provide the requested direct icon choices.
- Change the shared toolbar and docker controls together. This would affect the toolbar, which is outside scope.

## Verification

Build TraceDraw and visually inspect the Contour docker at its normal width. Check that button geometry stays fixed when changing alignment, all three corner and blend choices are available, and the action buttons occupy the requested two rows. Do not change contour behavior.
