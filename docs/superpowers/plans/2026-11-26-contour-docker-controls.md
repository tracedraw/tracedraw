# Contour Docker Controls Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Polish the Contour docker controls while preserving all existing contour behavior and leaving the toolbar unchanged.

**Architecture:** Keep `contour_controls_in` state synchronization and `app.apply_contour_settings()` flow. Change only docker presentation: use fixed-geometry icon choices, add spacing between sections, and separate the full-width Apply action from the icon-only actions.

**Tech Stack:** Rust, egui, existing TraceDraw UI icon, tooltip, and docker form helpers.

**Spec:** `docs/superpowers/specs/2026-11-26-contour-docker-controls-design.md`

## Global Constraints

- Change only the Contour docker presentation; keep the Contour toolbar unchanged.
- Preserve every setting, action, value, tooltip meaning, command, and apply timing.
- Alignment, corner, and blend choices use fixed-size icon buttons with consistent geometry and tooltips.
- Keep Apply as a full-width labeled button with its icon; place the other three actions together in a separate icon-only row.

## Review Focus

- Selection changes must not change the geometry or position of the alignment choices.
- Every alignment, corner, and blend option must remain available with its existing setting update.
- Tooltips must identify all icon-only choices and actions.
- The action layout must keep Apply separate from Clear Contour, Break Apart, and Copy Contour From.
- The Contour toolbar must keep its current controls and layout.

---

### Task 1: Refine the Contour docker controls

**Files:**
- Modify: `apps/tracedraw/src/ui/contour_bar.rs`
- Modify: `docs/superpowers/specs/2026-11-26-contour-docker-controls-design.md`

**Interfaces:**
- Consumes: `ContourSettings`, `ContourDirection`, existing tooltip helpers, `IconUi`, `Pic`, and the docker-specific `wrap` path.
- Produces: fixed-size icon choice widgets for alignment, corners, and blend direction; docker-only action rows with a wide Apply button.

- [x] **Step 1: Replace docker alignment choices with fixed-geometry icon buttons.** Preserve `ContourDirection` values, existing keys, tooltips, and update handling. Keep the toolbar branch untouched.
- [x] **Step 2: Replace the Corner and Color Blend dropdowns in the docker with icon choice groups.** Reuse the existing join pictures and draw the direct, clockwise, and counterclockwise blend symbols. Preserve the selected value and existing apply flow.
- [x] **Step 3: Add vertical breathing room and restructure docker actions.** Space the alignment and acceleration sections; render the labeled Apply button at full available width on its own row and place Clear Contour, Break Apart, and Copy Contour From as icon-only buttons with tooltips on the next row. Keep toolbar actions unchanged.
- [x] **Step 4: Build and visually inspect.** Run `cargo build -p tracedraw`, then use `scripts/visual/run.sh` to inspect the Contour docker. Check a selected-state change, both rows of actions, and that the toolbar remains unchanged. Do not run automated tests unless requested.
- [x] **Step 5: Review and commit.** Confirm only the intended UI and design/plan documentation changed, then commit with a concise signed-off message.
