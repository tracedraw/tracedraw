# Font Preview Docker Design

## Goal

Add a separate Font Preview Docker for comparing available fonts with editable sample text and inserting that text in a chosen font. Keep the existing Font Sampler unchanged.

## Approved behavior

- The panel has sample text input, font search, and groups for Favorites, the five most recently used fonts, and All fonts, in that order.
- Start with the same localized sample text used by Font Sampler; the user can replace it. An empty or whitespace-only sample does not create text.
- A font appears in only one group. Favorites are alphabetic; recent fonts retain most-recent-first order; All fonts are alphabetic.
- Favorites persist in preferences. The recent group uses TraceDraw's app-wide recent-font history and always shows at most five entries.
- Applying a font or creating text from a preview updates the app-wide recent-font history.
- At first open, load enough All-font rows to fill the available panel. As the user scrolls near the end, append another viewport-sized batch while keeping existing rows. Continue until the filtered catalog is exhausted. Filtering starts from the first batch again.
- Render previews only for rows entering or near the viewport, reusing the existing font preview cache. Schedule preview generation with an 8 ms-per-frame budget, matching the existing font-catalog filtering budget, and request another frame for remaining visible previews.
- Clicking a row applies that family to selected text. With no text selected, a click does not change the document. The star control only changes favorite status.
- Dragging a font row onto the drawing creates one text object at the drop point, with the sample string and selected family. The new text uses TraceDraw's normal new-text size. Dropping outside the drawing or dragging an empty sample creates nothing.
- Search filters every group case-insensitively; groups with no matches are hidden.

## Architecture

- Add a native Rust Docker and a Text menu entry. The existing Font Sampler remains available.
- Store sample/filter/paging state in the new Docker state and favorite families in `Settings`.
- Reuse the current available-font catalog, app-wide recent-font list, and `FontPreviews` cache.
- Carry the chosen family and a snapshot of the sample text in an egui drag payload. On a valid canvas drop, create the text through TraceDraw's command path so the action is undoable.

## Acceptance criteria

1. Favorites persist across restart and appear before recent and all-font groups.
2. The recent group shows no more than five most-recently-used families.
3. Groups are deduplicated, correctly ordered, and respond to case-insensitive search.
4. The first All-font batch fills the available panel; scrolling appends the next batch without losing earlier rows; search resets progressive loading.
5. Preview work stays limited to visible or near-visible rows and does not render the whole catalog at once.
6. Clicking a preview applies its font only when text is selected.
7. Dropping a non-empty preview on the drawing creates exactly one text shape at the drop point with the sample and chosen font, using the normal new-text size. The operation is undoable. Drops outside the drawing and empty samples create nothing.

## Constraints

- The project remains Rust-only with egui/eframe and keeps compiling for `wasm32-unknown-unknown`.
- User-visible changes use `tracedraw_core::Command` through the app command pipeline; UI code does not mutate the document directly.
- All visible text goes through the localization tables.
- Keep the interface responsive for large font catalogs.
