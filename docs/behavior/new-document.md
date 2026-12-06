# Create a New Document

File > New (Ctrl+N), the New button of the standard toolbar, the New
button after the last document tab and the Welcome Screen's New Document
open the Create a New Document dialog. With "Do not show this dialog
again" ticked (or Options > General > Show New Document dialog box
cleared) these commands create the drawing at once with the settings last
used in the dialog. Every new drawing opens in its own tab.

## Layout

| Section | Control | Default |
|---|---|---|
| General | Name | the next `Untitled-N` of the session |
| | Editor: Vector editor or Bitmap editor | Vector editor |
| | Preset (destination) and a menu button with Save Preset / Delete Preset | TraceDraw default |
| | Number of pages | 1 (1..999) |
| | Primary color mode: CMYK or RGB | CMYK |
| | Bitmap editor background: Transparent or White | White |
| Dimensions | Page size (paper list, or Custom) | A4 |
| | Width, with the drawing units list | 210 mm, millimeters |
| | Height, with the portrait and landscape buttons | 297 mm, portrait |
| | Resolution (list and field), dpi | 300 |
| Color settings (collapsed) | RGB, CMYK and grayscale profiles, rendering intent | sRGB IEC61966-2.1, the built-in CMYK, Dot Gain 20%, Relative colorimetric |

Under the sections: a help button, "Do not show this dialog again", OK
and Cancel. Enter presses OK.

The dialog is 480 x 507 px with Color
settings closed; each open section row adds 33 px): the common dialog
frame (`options.md`), bold section headings, labels right-aligned to
190 px, 28 px controls from 195 px in rows 33 px apart: white text
fields with a grey border (blue while typing), grey lists, number fields
with up and down arrows inside their border (typed values apply on Enter
or when the field loses focus), the orientation buttons framed when
chosen, the Resolution field with its list of usual resolutions behind
an arrow, a triangle before Color settings, and 100 x 28 px OK and
Cancel buttons.

## Presets

| Preset | Colour mode | Size | Units | Resolution |
|---|---|---|---|---|
| TraceDraw default | CMYK | A4 | mm | 300 dpi |
| Default CMYK | CMYK | A4 | mm | 300 dpi |
| Default RGB | RGB | A4 | mm | 300 dpi |
| Web | RGB | 1920 x 1080 px | px | 72 dpi |

Choosing a preset sets those five values. Changing any of them afterwards
shows Custom unless the values match the preset again. Save Preset asks
for a name and adds the current values to the list; Delete Preset removes
the selected saved preset (built-in ones cannot be deleted).

Choosing a page size keeps the current orientation. A typed width and
height that match a paper size in either orientation select its name;
anything else shows Custom.

## Pixels

A pixel is one dot at the drawing's resolution: 1920 px is 162.56 mm at
300 dpi and 677.33 mm at 72 dpi. The dialog measures pixels at its own
Resolution; when the units are pixels, changing the resolution keeps the
page's pixel size. Everywhere else pixels follow the active drawing's
resolution.

## Result

OK opens a drawing with the given name, number of pages (each named
"Page N" with one layer), page size, resolution (document metadata, used
for rasterised effects), primary colour mode and profiles, and switches
the property bar's units to the chosen drawing units. New text in it is
black in its primary colour mode (100 % K in CMYK, RGB black in RGB),
and so are the outline of new graphics and an outline turned on in
Properties, so a CMYK drawing's colour pickers start in CMYK and an RGB
drawing's in RGB. Only the untouched default black follows the mode:
colours the user set and saved (Tools > Save as Defaults), a chosen
black included, stay exactly as saved (see
[object-styles.md](object-styles.md#default-properties)). The dialog's values
are kept in the settings file (`new_document`) for the next time.

Choosing Bitmap editor creates a bitmap document in its own tab. Each page
starts with an opaque white Background layer that covers the page. This layer
starts with position and transparency locks. Select its row to paint on it,
or click its padlock to turn it into a regular layer. Choose Transparent to
start with no background layer. A checkerboard previews transparent and partly
transparent pixels within the page. Exports retain the original pixel transparency.
Duplicating or pasting the background creates a regular layer with its pixels.
The bitmap editor uses the selected interface theme and keeps its own menus,
toolbox, tool options, brush settings and dockers. It opens in Move.
The Move property bar lets you choose a page size preset, enter the artboard
width and height, and switch between portrait and landscape. Its unit selector
also offers pixels at the document resolution. Each change to the artboard
applies to the current page and is a single undo step. The artboard centre
stays in place and the layer pixels are preserved, including outside the new
boundary. Any uncovered part of the artboard shows the transparency checkerboard.
Double-clicking a picture in a vector document opens Edit Inside for that
picture (see [edit-inside-picture.md](edit-inside-picture.md)). A bitmap
document saved as `.tdraw` reopens in the bitmap editor. Existing drawings
keep their vector editor, including drawings that contain bitmap objects.

After a stroke, switching to another tab keeps the bitmap tool, active layer,
pixel selection and undo history with the drawing. Switching back resumes the
edit. On the desktop, large pictures can show a reduced preview of the current
layers while their full detail is prepared. An asterisk marks unsaved pixels
even while another tab is active, and recovery backups include the editable layers. Saving includes the current
pixels. Opening a second window on the same drawing commits the edit so both
windows see the same picture.

Dropping pictures in the object workspace places independent bitmap objects
at the pointer release position. Import and Paste place them in the view.
Objects can be selected, marquee-selected, moved, scaled and rotated inside
or outside the page. A drag can start directly on an unselected picture.
The standard toolbar is shared with the vector editor, including file commands,
zoom, rulers, grid and guides. At the right end of
the status bar, Mask Outside Page hides content outside the page and the sun
or moon switches between the light and dark interface. Clipboard and history
buttons act on the bitmap selection or the current pixel edit. The Print
button, File > Print and Ctrl+P open the same Print dialog. Print and Print
Preview include the bitmap artwork on the page (see [printing.md](printing.md)).

Zoom in to see the active page's individual pixels with sharp edges. By
default, an aligned pixel grid covers the page once a document pixel spans
more than five physical screen pixels. It covers the page, including the
checkerboard visible through transparent layers. View >
Pixel Grid toggles only the lines. See [Pixel grid](rulers-grid-guidelines.md#bitmap-workspace).

A pixel tool can edit a picture in place while the page and other objects
stay in view. A stroke or selection drag starts at the press position.
Brush, Sprayer, Fill and Gradient can start on empty space, making a new
bitmap object when there is artwork. Tools that need existing pixels, such as
Magic Wand and Heal, take their target from the picture under the pointer or
the picture already in edit. The fixed page is never an object.

### Bitmap image size

In a bitmap document, open Image > Image Size to see the estimated RGBA
composite size and its pixel dimensions. Enter a width and height in pixels,
percent or physical units. The dimensions are linked by default. Resolution
can be entered in pixels per inch or pixels per centimetre.

With Resample checked, changing resolution preserves physical dimensions
when a physical unit is selected and preserves pixel dimensions when pixels
or percent is selected. Choose a sampling method to recalculate raster
layer pixels. Automatic preserves detail on enlargement and uses sharper
bicubic sampling on reduction. Uncheck Resample to use the original pixel count
while changing the physical size and resolution. The relationship is
physical size in millimetres = pixels × 25.4 ÷ DPI. Reset restores the opening
values.

The dialog uses the current page as the reference and applies its width and
height scale factors to each page and its layers, including objects outside
the page. Linked pictures, and embedded pictures with retained source data,
scale their placement and retain their original source pixels. Undo or redo
Image Size as one step.

### Bitmap page size

Open Image > Page Size to compare the current and proposed size of the
active page. Enter the width and height in pixels, percent or physical
units. Pixels use the document's current resolution. Relative accepts signed
amounts to add to the opening dimensions. The anchor defaults to the centre.
Choose another cell in the nine-point grid to hold an edge or corner in
place. Reset restores the opening values.

The current page's layers retain their sizes and pixel data, and the document
keeps its resolution. With a visible background layer, Extension Color adds
a fill layer beneath the existing artwork that covers just the additional
area. It defaults to the toolbox background color. A page with a hidden
background layer or without one grows transparently.
When the page shrinks, artwork beyond the new edge remains in the workspace.
Undo or redo Page Size as one step. The Move property bar also changes the
current page boundary, keeping the page's centre in place.

### Bitmap tool colours

Click either of the two overlapping swatches in the toolbox to pick the
foreground or background colour. The foreground starts black and the
background starts white. Press X or click the swap arrow to exchange them.
Press D or click the reset button to restore black and white. Painting,
fills, new text and shape fills use the foreground colour. For a gradient
from foreground to background, clear To see-through in the tool options.

### Bitmap shapes

Open the shape flyout from the corner of the shape button, or right-click
or hold the button. It offers Rectangle, Ellipse, Triangle, Polygon, Star,
Line, and Custom Shape. F6 activates the last shape used, and Shift+F6
cycles through the group. For Custom Shape, choose a preset in the property
bar. The property bar also sets the fill, outline, opacity, line width and
number of sides or points as appropriate for the tool.

Drag from one corner to the other, or from one endpoint to the other for a
line. Each drag aligns to document pixels and creates a new shape layer on
the current page above the selected layer in the same stack, or at the top
of the stack. Opacity multiplies the alpha of the fill and outline colours.
The new layer is selected and can be moved independently with Move. Undo
removes one shape at a time. Use the rectangular selection tool to select
pixels.

### Bitmap text

Click the canvas with the Text tool and start typing at the caret. In Move,
double-click existing text to edit it at the clicked character. While editing,
click inside the text to place the caret or drag through it to select a range.
Enter starts a new line. Ctrl+Enter (Command+Enter on macOS) or Esc finishes
typing. Switch to Move to select, move or transform the text as an object.

The system input method shows composition and candidates by the canvas
caret. When you confirm a candidate, the resulting text goes into the text
layer.

### Bitmap layers

The bitmap editor opens with Properties docked above Layers. Drag the divider
between the panels to resize them. Click Layers or Channels in the lower panel
to switch views. Choose Window > Panels > Properties to open the Properties
panel. To close it, click the close button at the right end of its title bar.
When visible, Properties follows the selected layer, mask thumbnail or effect
row while the lower panel keeps its current tab. This includes pixel layers
inside a picture. You can inspect locked items, with the controls they protect
disabled.

Layers shows a single page's layers directly. In a document with multiple
pages, it lists all pages in document order, including empty pages. Page
headings match the bottom page tabs and highlight the current page.
Each page starts expanded. Click a page name to go to that page or its arrow
to collapse or expand its rows. Within each page, pictures and text are
listed in stacking order from front to back, including objects outside the
page. Shared pictures appear once under Master Page. Selecting one uses the
current page if its layer applies there, or opens the first applicable page.

Click a picture or text row to go to its page and make that object active.
In Move, Shift-clicking a row or Ctrl-clicking its name (Command on macOS)
adds an object to the current page's selection or removes it. Ctrl-click the
thumbnail of a visible, editable layer to activate it and load its alpha as the
pixel selection. Opaque pixels are fully selected, transparent pixels are left
out, and partially transparent pixels keep their alpha as the selection weight.
While a pixel tool is active, clicking another picture's row commits the current
picture's edits and keeps the same tool active on the new picture.

Use the filter menu above the list to choose Kind, Name, Blend mode, Attribute
or Selected. In Kind, click the pixels, adjustment, text, shape or embedded
image icon to toggle that kind. With several kinds active, the list shows
layers matching any of them. A compound picture matches each kind it contains.
In Name, enter part of the layer name. Attribute matches visibility or lock
state. Click Clear filter to show all layers again. Filters apply to the outer
layer list across all pages and preserve the current canvas and selection.
A picture stays on a single row when it contains several pixel layers.
A group can expand to show its members.

Select a single picture or text layer to set its blend mode, overall opacity
and fill opacity. Changing the blend mode updates how that layer combines
with visible content below it on the canvas. During a pixel edit these
controls target the outer picture. For a picture with several pixel layers,
choose Edit Contents and select a pixel thumbnail. Properties then shows that
layer's blend mode, opacity and clipping. Overall
opacity fades the entire object. Fill opacity fades its own art while preserving
its effects. Selecting an embedded picture while painting writes back the
previous picture's edits and makes the embedded picture the target for these
controls. Choose Rasterize Layer in its row menu to paint on it while preserving
its page placement and image transform.

The lock buttons above the layer list protect different operations. Click an
active lock again to release it.

| Lock | Behaviour |
|---|---|
| Lock transparency | Preserves the opacity of painted pixels and keeps clear pixels transparent. |
| Lock pixels | Protects image contents while allowing pixel selections and copying. |
| Lock position | Holds the layer in place and prevents transforms. |
| Lock to page | Keeps the layer on its current page and allows movement within that page. |
| Lock all | Protects the whole layer and clears its canvas selection. Click its row to inspect it in Layers or use the padlock on the row to unlock it. |


Use the eye to show or hide a picture. New adds a transparent layer above the
active picture on its document layer, or at the top of the current document
layer when there is no active picture. Select an empty layer from the list to
start painting.
Once painted, its transform bounds follow the occupied pixels. For an imported
picture, clear margins stay in the file and the transform controls follow the visible pixels.
The panel can also duplicate or delete a picture and change its opacity.
Double-click the name to rename it. Drag a row to the upper or lower half of
another row on the same document layer on the active page to place its picture
in front of or behind the other picture. Undo restores the previous stacking order.

In Move, click a picture or shape on the canvas to select it, or drag over
several objects to select them as a group. Show Transform Controls in the
property bar displays the same fitted outline and eight resize handles as
Free Transform. The checkbox is off by default. Ctrl+T opens Free Transform
and shows the controls regardless of that setting. The pointer shows the resize
direction at an edge or corner handle and move arrows inside the box. In each
corner's outer rotation area, the curved double arrow follows the angle of
the corner. The pointer keeps the active action's shape during the drag.
In Free Transform, pressing inside the box moves the selected objects from
the first pointer movement. Dragging an edge resizes it, and dragging a corner
preserves the proportions around the opposite corner. Hold Shift at a corner
to resize the two axes independently. During a drag, a plain picture and its
handles can move a fraction of a document pixel. At 100% zoom and above,
pausing or releasing the pointer shows the resampled document pixels at
the current placement.
A Move drag starts on the first physical pixel of pointer travel, even near
a guide. Each axis can snap after the pointer leaves its starting snap radius
on that axis. At normal viewing sizes the picture follows the pointer. When
zoomed in to see individual document pixels, the preview and the released
picture use the same pixel boundaries. The release position finishes the move.
The canvas keeps ordinary visible pictures ready to draw in layer order,
so a picture can move beneath another and reveal the pixels it covered.
Scaling and rotation can also preview a plain picture between the layers
above and below it. The picture stays in its new position while the page
render finishes. With Show Transform Controls off, a Move drag shows the
picture itself.

Each completed Move drag is one undo step in the current edit. Ctrl+Z during
a drag cancels that drag first. In Free Transform, each completed drag can
be undone with Ctrl+Z and redone with Ctrl+Shift+Z or Ctrl+Y while previewing.
Changes on the property bar also have their own steps. Enter applies the
result as one editing step. File operations such as Save apply the current
preview. Escape discards it. Pixel selections display moving
black and white dashes. The selection outline follows the pixels during a
move. The layer grows as needed to keep pixels moved outside its previous
bounds. Double-clicking a picture's thumbnail keeps its layer
selected. To edit the pixels, choose a pixel tool and click a picture, or
choose Edit Image Contents from a single-layer picture's row menu. For a
picture with internal layers, choose Edit Contents in its row menu or in
Properties. The Layers panel shows the internal layers. Click a pixel or mask
thumbnail to show its settings in Properties. Back to page applies the pixel
edits and returns to Move with the picture layer selected. Paste and Paste as Layer
add a picture to the current page's stack. In Edit Contents, these commands and
importing a bitmap add a layer inside the open picture.

To keep an effect editable, choose it in the Effects panel and click New
Adjustment Layer. The adjustment sits above the active pixel layer and
changes the layers below it. If a pixel selection is active, its coverage
becomes the adjustment's mask, including partially selected pixels. Click
the adjustment's thumbnail in the picture contents to edit its settings
in Properties.

Switching to Move keeps the picture open in Edit Contents. Outside that view,
Move keeps an active pixel selection so it can be moved. With no pixel selection,
Move commits the edits and returns to object selection. Switching pictures or
pages writes the finished pixel edits back
to the document as a single step. Switching document tabs preserves a settled
edit with its tab. Saving writes back the active edits.

### Bitmap channels

Click Channels to see thumbnails of the active page's composite, including
live pixel edits. Each channel's thumbnail appears to the left of its name
and updates when you switch pages. RGB displays full colour. Red, Green and
Blue show the corresponding component in grayscale. Alpha shows opacity,
from black for transparent areas on the page to white for fully opaque pixels.
Click a channel row to preview it on the canvas while keeping the layer
selection. Click Layers to return to the layer list and restore the RGB view.

## Checks

- `new_document::tests::build_makes_the_pages_size_resolution_and_colour_mode`
- `new_document::tests::editing_a_value_turns_the_preset_into_custom`
- `new_document::tests::page_sizes_keep_the_orientation_and_typed_sizes_find_their_name`
- `new_document::tests::ok_opens_a_new_tab_and_remembers_the_settings`
- `new_document::tests::new_canvas_defaults_to_the_vector_editor`
- `new_document::tests::transparent_bitmap_canvas_opens_the_standalone_editor_in_a_new_tab`
- `new_document::tests::new_bitmap_pages_share_default_white_background_pixels_and_save_their_locks`
- `canvas::tests::bitmap_transparency_checker_follows_each_visible_page`
- `ui::bitmap_layers_tests::new_bitmap_background_and_drawn_rectangles_are_separate_visible_layers`
- `new_document::tests::switching_tabs_restores_the_bitmap_editor_mode`
- `ui::bitmap_layers_tests::the_bitmap_status_bar_keeps_the_view_toggles_at_the_bottom_right`
- `ui::tests::the_bitmap_document_prints_from_the_standard_toolbar_and_shortcut`
- `ui::tests::bitmap_selection_parameters_own_enter_and_escape`
- `ui::bitmap_layers_tests::ctrl_clicking_a_picture_thumbnail_loads_its_alpha_as_an_undoable_selection`
- `ui::bitmap_layers_tests::bitmap_properties_follow_the_picked_component_thumbnails`
- `ui::bitmap_workspace::tests::bitmap_effect_drawer_can_keep_the_preview_as_an_adjustment_layer`
- `pixel_edit_app::tests::standalone_bitmap_selection_moves_beyond_the_picture_without_clipping`
- `pixel_edit_app::tests::standalone_bitmap_selected_pixels_follow_the_drag_using_cached_textures`
- `ui::bitmap_layers_tests::rectangular_bitmap_selection_stays_active_and_moves_past_the_layer_edge`
- `ui::bitmap_layers_tests::bitmap_transform_controls_and_shortcut_work_independently`
- `ui::bitmap_layers_tests::bitmap_move_controls_make_one_history_step_per_drag`
- `ui::bitmap_layers_tests::bitmap_picture_moves_on_the_first_drag_frame_and_stays_at_release`
- `ui::bitmap_layers_tests::moving_an_unselected_picture_reuses_its_layers_on_the_first_frame`
- `ui::bitmap_layers_tests::bitmap_picture_leaves_a_nearby_page_alignment_one_axis_at_a_time`
- `ui::bitmap_layers_tests::bitmap_move_refreshes_the_press_target_after_a_same_page_edit`
- `bitmap_object_preview::tests::magnified_document_pixels_stay_sharp_while_another_picture_moves`
- `ui::bitmap_layers_tests::switching_bitmap_pages_shows_the_current_page_while_its_render_waits`
- `ui::bitmap_layers_tests::an_unselected_bitmap_rectangle_follows_the_first_pixel_of_motion`
- `ui::bitmap_layers_tests::an_unselected_bitmap_rectangle_follows_a_same_frame_motion_outside_the_canvas`
- `bitmap_transform::tests::imported_bitmap_controls_follow_visible_pixels`
- `bitmap_transform::tests::painted_bitmap_controls_follow_ink_on_a_page_sized_layer`
- `ui::bitmap_layers_tests::undo_cancels_an_unfinished_bitmap_object_transform_before_stepping_history`
- `ui::bitmap_layers_tests::undo_cancels_an_unfinished_bitmap_pixel_move_before_stepping_history`
- `ui::bitmap_layers_tests::bitmap_object_free_transform_undo_and_redo_stay_in_the_session`
- `ui::bitmap_layers_tests::bitmap_pixel_free_transform_waits_for_confirmation`
- `ui::bitmap_layers_tests::bitmap_pixel_free_transform_keeps_its_selection_when_ctrl_clicking_a_thumbnail`
- `ui::bitmap_layers_tests::bitmap_pixel_transform_property_drag_and_reset_join_preview_history`
- `ui::bitmap_layers_tests::bitmap_file_output_applies_the_free_transform_preview`
- `ui::bitmap_layers_tests::bitmap_object_free_transform_cursor_matches_the_handle`
- `ui::bitmap_layers_tests::bitmap_object_rotation_reuses_the_layers_and_shows_each_angle`
- `ui::bitmap_layers_tests::bitmap_free_transform_tests::first_move_uses_button_coordinates_when_events_share_a_frame`
- `ui::bitmap_layers_tests::bitmap_free_transform_tests::first_horizontal_inward_corner_motion_scales_picture_and_box`
- `ui::bitmap_layers_tests::magnified_bitmap_rotation_follows_the_first_motion_then_resamples_document_pixels`
- `ui::bitmap_layers_tests::vector_picture_popup_keeps_its_rotation_handle`
- `ui::bitmap_layers_tests::bitmap_pixel_free_transform_cursor_follows_the_rotated_box`
- `pixel_edit_app::tests::bitmap_ants_only_generate_dashes_in_the_visible_part_of_a_long_edge`
- `ui::tests::the_bitmap_canvas_keeps_the_picture_in_place_when_tools_change`
- `ui::tests::bitmap_text_can_be_typed_on_a_blank_page_and_moved`
- `ui::tests::vector_bitmap_text_still_uses_its_floating_input`
- `ui::tests::bitmap_double_click_on_canvas_keeps_the_picture_selected`
- `ui::tests::bitmap_double_click_in_one_frame_selects_an_unselected_picture`
- `ui::tests::bitmap_double_click_on_a_shape_keeps_the_move_tool_with_the_page_mask_on`
- `ui::tests::bitmap_double_click_on_the_center_of_a_selection_keeps_resize_handles`
- `ui::tests::bitmap_double_click_center_can_start_a_one_frame_move`
- `ui::bitmap_layers_tests::double_clicking_a_picture_thumbnail_keeps_it_selected_without_opening_pixel_edit`
- `ui::tests::bitmap_brush_and_rectangle_draw_on_an_empty_page`
- `ui::tests::bitmap_gradient_and_zoom_box_work_from_a_blank_page`
- `ui::tests::a_fast_bitmap_drag_edits_the_picture_where_it_started`
- `ui::tests::bitmap_picture_layers_follow_canvas_selection`
- `ui::bitmap_layers_tests::the_layer_panel_lists_all_pages_and_goes_to_the_picked_picture`
- `ui::bitmap_layers_tests::the_layer_panel_lists_shared_pictures_once_and_uses_an_applicable_page`
- `ui::bitmap_layers_tests::picking_a_picture_on_another_page_commits_the_previous_pages_pixels`
- `ui::bitmap_layers_tests::clicking_another_picture_row_keeps_the_brush_and_commits_its_previous_work`
- `ui::bitmap_layers_tests::selecting_an_embedded_picture_finishes_paint_and_targets_its_appearance`
- `ui::bitmap_layers_tests::layer_appearance_controls_apply_blend_and_fill_opacity`
- `ui::bitmap_layers_tests::choosing_multiply_in_the_drawer_updates_only_the_picked_picture_and_undoes`
- `ui::bitmap_layers_tests::the_layer_drawer_switches_between_layers_and_channel_previews`
- `pixel_channel_view::tests::channel_thumbnails_use_the_page_composite`
- `pixel_channel_view::tests::thumbnails_refresh_for_page_switches_and_document_edits`
- `ui::bitmap_layers_tests::bitmap_alpha_channel_includes_the_uncommitted_brush_stroke`
- `ui::bitmap_layers_tests::pixel_layer_blend_control_refreshes_the_live_page_composite`
- `ui::bitmap_layers_tests::clicking_all_kind_filters_changes_the_list_and_can_be_cleared`
- `ui::bitmap_layers_tests::name_attribute_mode_and_selected_filters_change_the_layer_list`
- `ui::bitmap_layer_controls::tests::layer_filters_match_kind_name_blend_visibility_and_selection`
- `ui::bitmap_layer_controls::tests::lock_buttons_emit_their_own_toggle_and_only_full_lock_can_be_cleared_while_locked`
- `ui::bitmap_layers_tests::full_lock_button_commits_the_picture_and_lets_it_be_unlocked_and_painted_again`
- `ui::bitmap_workspace::tests::bitmap_component_locks_make_inner_layer_appearance_read_only`
- `ui::bitmap_workspace::tests::bitmap_image_drawer_disables_flips_until_position_is_unlocked`
- `pixel_edit_app::tests::transparency_lock_keeps_clear_and_semitransparent_pixels_during_a_brush_drag`
- `bitmap_layer_locks::tests::pixel_lock_allows_selection_and_rejects_paint_and_picture_commands`
- `bitmap_layer_locks::tests::position_and_page_locks_protect_independent_axes_of_movement`
- `bitmap_layer_locks::tests::locks_round_trip_and_the_vector_picture_editor_does_not_use_them`
- `ui::bitmap_layers_tests::dragging_picture_rows_reorders_the_canvas_and_undo_restores_it`
- `ui::bitmap_layers_tests::new_bitmap_layer_can_hold_paint_with_an_existing_picture_on_the_page`
- `ui::bitmap_layers_tests::renaming_a_picture_and_dragging_its_opacity_are_separate_undo_steps`
- `ui::bitmap_layer_actions::tests::clear_pictures_go_just_above_active_picture_in_one_step`
- `canvas::tests::bitmap_pixel_edits_keep_the_objects_in_order_and_respect_opacity`
- `canvas::tests::bitmap_layer_modes_are_rendered_with_vector_effects_preview_off`
- `canvas::tests::bitmap_channels_follow_the_composite_and_live_pixels`
- `canvas::tests::bitmap_blend_preview_matches_the_committed_page_composite`
- `pixel_light::tests::lighting_updates_the_standalone_bitmap_composite`
- `ui::bitmap_layer_order::tests::picture_order_is_limited_to_one_layer_on_the_current_page`
- `drop_files::tests::a_picture_dropped_beside_the_bitmap_page_is_visible_with_a_pixel_tool_chosen`
- `app::tests::changing_bitmap_pages_commits_edits_and_imports_into_the_new_page`
- `documents::tests::switching_bitmap_tabs_keeps_the_pixels_and_layers_in_the_original_drawing`
- `ui::bitmap_layers_tests::cold_bitmap_tab_release_shows_the_live_layers_in_the_selected_channel`
- `pixel_edit_app::bitmap_overlay_preview::tests::full_compositing_releases_a_pending_sampled_preview`
- `documents::tests::leaving_a_vector_picture_for_a_bitmap_tab_keeps_its_layers_in_the_vector_drawing`
- `documents::tests::bitmap_save_to_keeps_pixels_from_an_open_picture_or_a_draft`
