# Font Preview Docker Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a separate Font Preview Docker with favorites, recent fonts, progressive font rows, click-to-apply, and drag-to-create text.

**Architecture:** Add a focused Docker module with ephemeral sample/filter/paging state and persist favorite families in `Settings`. Reuse `App::font_families`, `Settings::recent_fonts`, and `FontPreviews`; page All-font rows by the visible panel height and render their previews on demand. Register the new tab in the existing Docker/menu/localization systems, and handle a font-preview drag at the canvas boundary by creating text through the command pipeline.

**Tech Stack:** Rust, egui/eframe, TraceDraw app settings and command system, existing font preview cache.

**Spec:** `docs/superpowers/specs/2026-11-23-font-preview-docker.md`

## Global Constraints

- Rust-only native egui/eframe app; keep the app compiling for `wasm32-unknown-unknown`.
- Every user-visible behavior is a `tracedraw_core::Command` applied through `Engine::run`; UI code reads the document and builds commands, never mutates it directly.
- Never panic on user input.
- User-visible strings go through the localization tables and follow `docs/i18n.md`.
- Keep frames responsive; do not build or render the full font-preview catalog at once.
- Measure frame time before and after the feature using the project's frame-time test; schedule remaining visible previews for later frames with an 8 ms-per-frame budget, matching the existing font-catalog filtering budget.
- Add tests for every new behavior and update `docs/features.md` and acceptance documentation.

## Review Focus

- Empty or whitespace-only sample text must not create an invisible object: cover with an empty-sample drag test in Task 3.
- Dropping outside the drawing must not create a shape: cover with a drop-target test in Task 3.
- A font shared by Favorites and Recent must appear once, in Favorites: cover in Task 1.
- Searching after progressive loading must restart at the first matching batch without stale rows: cover in Task 1.
- A very large catalog must initially add only a viewport-sized batch and append rows on scroll: cover batch calculations in Task 1 and the Docker UI test in Task 2.

---

### Task 1: Font Preview state, grouping, and progressive paging

**Files:**
- Create: `apps/tracedraw/src/ui/font_preview_docker.rs`
- Modify: `apps/tracedraw/src/ui/mod.rs` to declare the new module
- Modify: `apps/tracedraw/src/settings.rs`
- Modify: `apps/tracedraw/src/app.rs`
- Modify: `Cargo.lock` to add the missing `encoding_rs` dependency entry required by the rebased workspace manifests

**Interfaces:**
- `FontPreviewState` owns `sample_text`, `filter`, `loaded_all`, and the filter key used to reset paging.
- `FontGroups` contains `favorites`, `recent`, and `all` family names.
- `group_font_families(all: &[String], favorites: &[String], recent: &[String], query: &str) -> FontGroups` filters case-insensitively, sorts Favorites and All alphabetically, keeps Recents newest-first, and removes duplicates in that priority order.
- `initial_batch_size(viewport_height: f32, row_height: f32) -> usize` returns enough rows to fill the available panel, with a minimum of one.
- `next_batch_end(loaded: usize, total: usize, page_size: usize) -> usize` appends one page without exceeding the filtered catalog.
- `Settings::font_preview_favorites: Vec<String>` stores favorite families with `#[serde(default)]`.
- `FontPreviewState::sample_text()` returns the edited sample or the localized Font Sampler default when the field has not been edited; paging starts with `loaded_all == 0` and resets when `filter` changes.

- [x] **Step 1: Write failing tests** named `font_groups_filter_sort_and_deduplicate`, `initial_font_batch_fills_viewport`, `scrolling_appends_one_font_batch`, `filter_change_resets_progressive_loading`, and `font_preview_favorites_default_and_round_trip`.
- [x] **Step 2: Run the focused tests** with `cargo +1.97.0 test -p tracedraw <test-name>` and confirm each fails for the missing behavior.
- [x] **Step 3: Declare `ui::font_preview_docker` in `ui/mod.rs`; implement the state and pure helpers** in `font_preview_docker.rs`; add favorite settings with a backward-compatible serde default; add the state to `App` and initialize it; keep the one-entry `Cargo.lock` correction so locked workspace checks can run.
- [x] **Step 4: Run focused tests** and confirm all new state/grouping/paging/settings tests pass.

### Task 2: Docker UI, progressive row loading, and registration

**Files:**
- Modify: `apps/tracedraw/src/ui/font_preview_docker.rs`
- Modify: `apps/tracedraw/src/ui/mod.rs`
- Modify: `apps/tracedraw/src/ui/dockers.rs`
- Modify: `apps/tracedraw/src/ui/dockers2.rs`
- Modify: `apps/tracedraw/src/app.rs`
- Modify: `apps/tracedraw/src/ui/menus.rs`
- Modify: `apps/tracedraw/lang/en.toml` and the corresponding `apps/tracedraw/lang/*.toml` localization tables

**Interfaces:**
- `pub fn font_preview_docker(app: &mut App, ui: &mut egui::Ui)` draws the controls and visible groups.
- Each font row shows a cached sample preview, family name, and favorite toggle. Row click calls the existing text-font application path only when selected text is the target.
- The All-font section appends `next_batch_end` rows when the scroll position approaches its end; its initial row count is based on the remaining viewport after Favorites and Recent. Keep prior rows and scroll position when appending; filter or group-membership changes reset its loaded count. A sample-text edit changes preview cache keys without resetting font pagination.
- Applying or creating text with a font calls the existing recent-font history helper so the app-wide order stays current.
- The list uses a fixed one-line preview row height so the initial and subsequent batch sizes can be calculated from the viewport. Create textures only for visible or near-visible rows, schedule generation within an 8 ms-per-frame budget matching the existing font-catalog filtering budget, and request another frame for remaining rows.

- [ ] **Step 1: Add failing UI tests** named `font_preview_docker_opens_from_text_menu`, `font_preview_favorite_toggle_persists`, `font_preview_click_applies_to_selected_text`, and `font_preview_click_without_text_selection_does_not_change_document`; also test the empty Favorites/Recent states.
- [ ] **Step 2: Run the focused UI tests** and confirm they fail before implementation.
- [ ] **Step 3: Register `DockerTab::FontPreview`** in the tab enum, `ALL`, stable key/title mapping, icon dispatch, Docker page dispatch, and Text menu; add translated labels and action strings.
- [ ] **Step 4: Implement the panel** using `app.font_families`, `app.settings.recent_fonts`, `app.settings.font_preview_favorites`, and `app.font_previews`; render only rows in or near view and append a viewport-sized All-font batch on scroll. Sample-text edits refresh visible previews without resetting pagination; filter or group changes reset it. Update `settings.recent_fonts` through the existing helper after apply or drop.
- [ ] **Step 5: Run the focused UI tests** and confirm tab registration, group layout, star toggling, click-to-apply, visible-sized initial loading, append-on-scroll, and filter-reset behavior pass.

### Task 3: Drag a preview onto the drawing to create text

**Files:**
- Modify: `apps/tracedraw/src/ui/font_preview_docker.rs`
- Modify: `apps/tracedraw/src/app.rs`
- Modify: the canvas-drop handler in `apps/tracedraw/src/interaction.rs`
- Test: `apps/tracedraw/src/pick_drag_tests.rs`

**Interfaces:**
- `FontPreviewDrag { family: String, sample_text: String }` is the drag payload; the text is snapshotted when the drag begins.
- `App::create_font_preview_text(at: Point, text: &str, family: &str) -> Option<ShapeId>` creates one selected artistic text shape at the document-space point using the normal new-text size. Implement it with `App::new_shape_styled`, which adds the shape through `Command::AddShape` and the normal undo history.

- [ ] **Step 1: Write failing interaction tests** in `pick_drag_tests.rs` named `dropping_font_preview_creates_text_at_canvas_point`, `dropping_font_preview_outside_canvas_does_nothing`, and `dropping_empty_font_preview_does_nothing`; assert exact text, family, position, selection, and one undo step for a successful drop.
- [ ] **Step 2: Run those tests** and confirm the success case currently fails because the preview payload is not handled.
- [ ] **Step 3: Add `FontPreviewDrag` to font rows** and handle `Response::dnd_release_payload` in `App::canvas_input` in `apps/tracedraw/src/interaction.rs`; convert the canvas pointer to a document point and call `App::create_font_preview_text`. Reject invalid targets or empty samples without changing the document.
- [ ] **Step 4: Run the drag/drop tests** and confirm creation, placement, font assignment, and no-op rejection behavior pass.

### Task 4: Help, feature status, and full verification

**Files:**
- Modify: `docs/help/en/text/fonts.md`
- Modify: `docs/help/en/reference/dockers.md`
- Modify: `docs/help/en/reference/menus.md`
- Modify: `docs/features.md`
- Modify: `docs/acceptance.md`
- Modify: localized help pages as required by `docs/i18n.md`

- [ ] **Step 1: Add help and acceptance coverage** for Favorites, the five recent fonts, progressive scroll loading, click-to-apply, and drag-to-create; add the new Docker to the feature inventory.
- [ ] **Step 2: Run focused tests** for the new state, UI, and canvas-drop behavior.
- [ ] **Step 3: Run workspace tests and checks** with the pinned toolchain: `cargo +1.97.0 test --workspace`, `cargo +1.97.0 build -p tracedraw`, `cargo +1.97.0 check -p tracedraw --target wasm32-unknown-unknown`, and `cargo +1.97.0 clippy --workspace`.
- [ ] **Step 4: Run `cargo +1.97.0 test --release -- --ignored frame_times --nocapture` and compare frame timings before/after; then run the project UI smoke check for the built desktop binary and confirm the new Docker opens, appends multiple font batches on scroll, and accepts font-preview drops.
