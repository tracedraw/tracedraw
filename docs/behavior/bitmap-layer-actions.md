# Bitmap layer actions

## Panels

In the standalone bitmap workspace, **Properties** sits above the
**Layers** and **Channels** tabs, with a resizable divider in between.
Choose **Window > Panels > Properties** to open it, or click the close
button at the right end of its title bar to close it. Its controls follow
the selected layer or mask. You can also right-click a layer
and choose **Properties** to open the panel.

**Layers** lists the layers in front-to-back order. In a multi-page
document, each page has a heading. Click the arrow to collapse its
layers or click the page name to switch to that page. A single-page
document shows its layers directly. Each picture and each new shape has
one row. A layer group can expand to show its members.

**Channels** shows RGB, Red, Green, Blue and Alpha for the current
page, with a thumbnail to the left of each name. Click a row to view
that channel on the canvas. Return to **Layers** for the full-color
view.

## Layer actions

The **Layers** tab has seven actions along its bottom edge. The actions
follow the current page and pause during Free Transform.

| Button | What it does |
| --- | --- |
| **Link Layers** | **Shift**-click to select multiple picture layers on a page, then click the chain. Moving or using **Ctrl+T** on a linked layer also transforms its linked layers that can move. Select a linked member and click the chain again to unlink it. |
| **Layer style** | The **fx** button opens **Layer style** on **Blending Options**. Set the blend mode, opacity and fill opacity or enable and edit several effects in the same window. The applied effects appear under their layer in the list. |
| **Add Mask** | Uses the current pixel selection as the mask, including its soft edges. With no selection it reveals the whole layer. Hold **Alt** while clicking to invert the initial mask. The button enters mask editing if the active layer already has a mask. |
| **New Fill or Adjustment Layer** | Adds a separate layer for a fill or an adjustment. The current pixel selection limits the new layer when a selection is present. |
| **New Layer Group** | Creates a group above the active layer. When multiple editable siblings are selected, they go into the new group. Hold **Ctrl** (**Cmd** on macOS) while clicking to make an empty group below the active layer. Hold **Alt** while clicking to name the group and group even a single editable layer. Expand or collapse a group in the list. Its eye controls the visibility of its contents. |
| **New Layer** | Creates a transparent layer at the page size and document resolution, above the active layer or inside a selected group. Hold **Ctrl** (**Cmd** on macOS) while clicking to create the layer below the active layer. Hold **Alt** while clicking to name the layer before creating it. The Background stays at the bottom. |
| **Delete layer** | Asks before removing the selected page layers. Hold **Alt** while clicking to delete immediately. Deleting a group removes its contents as well. With a pixel layer selected in **Edit Contents**, the button removes that layer and keeps the rest of the picture. A picture keeps at least one pixel layer. When editing a mask, the button removes that mask and keeps its layer. Locked layers and the Background are protected from deletion. |

## Layer styles

Select a picture layer and choose **Properties > Layer style** to style
the whole picture. This uses the composite of its visible contents and
their masks, including edits in progress. The **fx** button at the bottom
of **Layers** follows the selected row. Select the picture row to style
the composite, or open **Edit Contents** and select the pixel layer to style.
For a picture with one pixel layer, **fx** continues to style the layer
being edited.

In the three-column dialog, the left column lists **Blending Options**
and the effects, the middle column shows settings for the selected item,
and the right column holds the confirmation and preview controls. In a
narrow window, choose a settings page from the list above the controls.
Click an effect name to open its settings. A new effect turns on when
you first open it. If you clear its checkbox, it stays off when you
return to its settings. For a configured effect, use its checkbox to switch
it on or off and keep its saved parameters.

The effects include bevel and emboss, stroke, inner shadow, inner and
outer glow, satin, color overlay, gradient overlay, pattern overlay and
drop shadow. Satin adds interior shading with controls for angle,
distance and softness. Gradient Overlay has two color swatches, each
with its own alpha. The gradient strip shows both colors in the order
set by **Reverse**. Pattern Overlay repeats a two-color checker pattern.
Distances and sizes for picture effects use document pixels at the current
resolution. A new drop shadow starts with black at 75% in Multiply mode,
a 120° light angle, a 5 px offset, a 5 px blur size and zero spread.
Opacity applies to the layer and its effects together. Fill opacity changes
the visibility of the layer's pixels while keeping its styles visible.

Switching settings pages keeps all effects in one draft for the selected
layer. **Preview** is on by default and shows the draft in the sample and
on the canvas. Turn it off to see the original appearance while keeping
the draft. **OK** applies the blending and effect changes as one undo
step. On the desktop, large images are prepared in the background.

If you confirm a whole-picture style during a pixel editing session,
**OK** writes the pending picture edits first and then writes the parent
layer style. These are kept as separate document undo steps so either
part can be undone independently.
**Cancel**, the close button and **Esc** discard the draft or cancel a
pending apply. The picture stays open with its edits, selection, mask
target and local undo history when you cancel.

Applied styles are listed in an expanded **Effects** section directly
under their layer. Click **fx** at the right end of the layer row to
collapse or expand it. Click an effect name or the **Effects** heading
to select its layer. Double-click an effect name to open its saved
settings in **Layer style**. Double-click **Effects** to open the first
listed effect in the same window.

Use the eye beside an effect to show or hide that effect. Use the eye
beside **Effects** to show or hide the whole set while keeping the
individual visibility settings. In a multi-page document you can toggle
style visibility from the list while staying on the current page.
These controls also work on the layers shown in **Edit Contents**, where
visibility and style changes use the picture's local undo history.

## Layer masks

Select a layer and click **Add Mask** to attach a mask to it. For a
picture with multiple pixel layers, open **Edit Contents** and select the layer to mask. The mask thumbnail appears beside the image thumbnail.
Click the mask thumbnail to target the mask and open its **Properties**. Paint on the mask to hide
or reveal pixels without erasing them. White reveals the layer, black
hides it, and intermediate values reveal it partially. Use **Enable mask**
to toggle it. **Shift**-clicking a mask thumbnail on a picture or adjustment
row also toggles the mask. **Density** controls the strength of the mask from
0% to 100%. **Feather** softens its edge from 0 to 250 document pixels.
A new mask starts enabled at 100% density and 0 px feather.
**Invert Mask** reverses the revealed and hidden areas. **Apply Mask**
writes the mask into the pixel layer. **Delete Mask** removes it. Click
the image thumbnail to return to editing the layer pixels. Adjustment
masks have controls for enabling, density, feather, inversion and deletion.

## Pixel layers inside a picture

The page list shows each picture, shape, fill, and adjustment on its own row.
A new brush stroke appears in the list as soon as it has a target layer.
For a picture with several internal pixel layers, choose **Edit Contents**
in its row menu or in **Properties**. The **Layers** panel switches to the
picture's components in front-to-back order. **Back to page** applies the
pixel edits and returns to Move with the picture layer selected. Each component
row shows its thumbnail, name, visibility and any mask, lock or clipping indicator. Click the pixel thumbnail to
select the layer and open its name, blend mode, opacity, clipping and style
controls in **Properties**. **Ctrl**-click the pixel thumbnail (**Cmd** on
macOS) to load its alpha as a pixel selection. Click the mask thumbnail to
open that layer's mask settings. The **Properties** heading identifies the
selected pixel layer.

Use **New Layer**, **Add Mask** or **Delete layer** on the bottom bar to
work inside the picture. The **Layer** menu operates on the active contents layer
for commands such as **Duplicate**, **Up**, **Down** and **Merge Down**.
**Edit > Paste as Layer** adds a layer inside the picture. These commands are
also available from the layer's row menu. Double-click the layer name to rename it.

In **Effects**, choose an effect and click **New Adjustment Layer** to
keep its settings above the active pixel layer inside the picture. The
current pixel selection supplies the mask. For an adjustment with
settings, select its pixel thumbnail and edit the controls in
**Properties**. A slider drag previews its values and records one undo step.

New pixel layers, mask changes, text, painting and styles on a pixel
layer are recorded in the picture's local editing history. Use **Ctrl+Z**
to undo those changes while the session is open.

## Fills and adjustments

A fill covers the current page at the document resolution. Solid Color
Fill starts with the current foreground color. Gradient Fill starts
with the current foreground and background colors, current gradient
shape and a 0° angle. Pattern Fill alternates those two colors in a
checker pattern with 32-pixel squares by default.

An adjustment uses the current page as its initial extent and affects
the composited colors of layers below it. The mask, blend mode, layer
opacity and fill opacity control how the adjusted color mixes in. Alpha
stays the same, so clear areas stay clear. Moving the adjustment in the layer
list changes which layers it affects. The eye toggles the adjustment's
visibility. Paste clipboard copies containing adjustment layers in a bitmap
document.

The menu includes brightness/contrast/intensity, contrast enhancement,
tone curve, exposure, vibrance, hue/saturation/lightness, color balance,
desaturate, photo filter, channel mixer, invert colors, posterize,
threshold, gradient map, selective color and color lookup. Exposure
starts at 0 stops with an offset of 0 and gamma of 1. Vibrance starts
with both vibrance and saturation at 0. Threshold separates dark and
light pixels at level 128 by default.

An adjustment with settings opens a dialog. Invert Colors is added
immediately. Color Lookup opens a file picker and accepts a single 3D
`.cube` color table with 2 to 65 samples per axis. The table is saved
with the document.

Select an adjustment thumbnail to edit its settings in **Properties**.
Changes preview on the page while you drag a slider. Releasing it records
one undo step. Press **Esc** while dragging to restore the previous value.
For Color Lookup, **Edit settings** opens the file picker
to replace the table. To edit a fill, double-click its thumbnail or
choose **Edit settings** in **Properties**. If the panel is collapsed,
right-click the layer and choose **Properties** to open it.

Use **Ctrl+Z** to undo a layer operation.
