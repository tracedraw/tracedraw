# Contour Docker Layout Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reorganize the Contour docker controls into clear sections while preserving every control and its current behavior.

**Architecture:** Keep the Contour toolbar's compact layout unchanged. Add a docker-specific presentation path that reuses the existing contour state synchronization, control widgets, and apply behavior rather than duplicating behavior.

**Tech Stack:** Rust, egui, TraceDraw's existing docker form and i18n helpers.

**Spec:** `docs/superpowers/specs/2026-11-26-contour-docker-layout-design.md`

## Global Constraints

- Keep all current contour settings and actions available.
- Change only the Contour docker composition; leave the Contour toolbar layout unchanged.
- Do not change values, defaults, tooltips, commands, or when settings apply.
- Use existing localization keys where possible; add translated section labels only if the current strings do not fit.
- No controls will be added or removed.

## Review Focus

- Narrow docker widths: section content remains readable and does not clip.
- Wide docker widths: sections remain visibly grouped rather than reverting to a crowded single row.
- Control inventory: all four direction choices, Steps, Offset, Corner, blend mode, three colors, both acceleration sliders, and four action buttons remain present. Do not add the Link acceleration checkbox shown in the reference image; it is not an existing Contour control.
- Toolbar behavior: the compact Contour toolbar layout remains unchanged.
- Interaction behavior: existing widgets still use the same state updates, application timing, tooltips, and commands.

---

### Task 1: Arrange the Contour docker controls

**Files:**
- Modify: `apps/tracedraw/src/ui/contour_bar.rs`
- Modify: `apps/tracedraw/src/ui/dockers2.rs` only if needed to route the docker to the new layout.
- Modify: `apps/tracedraw/lang/*.toml` only if new localized section labels are required.

**Interfaces:**
- Consumes: existing `contour_controls_in`, `contour_actions_in`, contour settings, and `docker_form::section` helpers.
- Produces: a docker layout with alignment, corner, color blend, acceleration, and actions sections; toolbar rendering keeps its existing layout.

- [x] **Step 1: Add a docker-specific layout using the existing widgets and update flow.** Group direction choices and Steps/Offset under Contour alignment; Corner on its own; blend mode and all three colors under Color blend; both existing acceleration sliders under Acceleration; all four existing actions at the bottom. Reuse the existing setting values, tooltips, `changed` handling, and apply behavior. Do not add the Link acceleration checkbox shown in the reference image because it is not an existing Contour control.
- [x] **Step 2: Keep the toolbar layout unchanged.** Route only the Contour docker through the new sectioned presentation. Confirm `contour_bar` still uses the existing compact controls and actions path.
- [x] **Step 3: Review the diff and build.** Confirm the change is limited to presentation and any necessary localized labels. Run `cargo build -p tracedraw`; attempt to inspect the Contour docker at narrow and wide widths and compare the visible controls with the inventory in Review Focus. If local screenshot tooling is unavailable, record that limitation for manual follow-up.
