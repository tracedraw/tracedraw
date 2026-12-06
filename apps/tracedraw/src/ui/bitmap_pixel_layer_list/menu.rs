//! Context commands for the standalone bitmap workspace's component rows.

use std::ops::RangeInclusive;

use crate::app::App;
use crate::i18n::tr;
use crate::pixel_edit::{Dirty, MergeMode, PixelImage, PixelLayer};
use crate::pixel_edit_app::{MaskTarget, PixelEdit};
use crate::ui::menus;
use crate::ui::pixel_bar::new_layer_name;
use crate::ui::pixel_cmds::PixelCmd;
use crate::ui::pixel_layers::{draw_icon, LayerIcon};
use egui::{Color32, Popup, Rect, Response, Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Properties,
    Rename,
    New,
    Duplicate,
    CopyTo,
    CutTo,
    Paste,
    Delete,
    Visibility,
    Lock,
    Clip,
    Up,
    Down,
    MergeDown,
    Flatten,
    AddMask,
    EditMask,
    InvertMask,
    ApplyMask,
    DeleteMask,
    Rasterize,
    ClearStyle,
    FitSurface,
}

impl Action {
    pub(super) fn enabled(self, edit: &PixelEdit, index: usize) -> bool {
        let layers = &edit.pi.layers;
        let Some(layer) = layers.get(index) else {
            return false;
        };
        if self == Self::Properties {
            return true;
        }
        if edit.bitmap_components_locked() {
            return false;
        }
        let below = index.checked_sub(1).and_then(|index| layers.get(index));
        let pixels_editable = !layer.locked && layer.adjust.is_none();
        let mask_editable = !layer.locked && edit.target != MaskTarget::QuickMask;
        match self {
            Self::CopyTo => layer.adjust.is_none() && edit.pi.sel.is_some(),
            Self::CutTo => pixels_editable && edit.pi.sel.is_some(),
            Self::Delete => !layer.locked && layers.len() > 1,
            Self::Clip => !layer.locked && (below.is_some() || layer.clip),
            Self::Up => !layer.locked && index + 1 < layers.len(),
            Self::Down => !layer.locked && below.is_some(),
            Self::MergeDown => merge_pair(layers, index).is_some(),
            Self::Flatten => edit.pi.is_layered() && layers.iter().all(|layer| !layer.locked),
            Self::AddMask => mask_editable && layer.mask.is_none(),
            Self::EditMask | Self::InvertMask | Self::DeleteMask => {
                mask_editable && layer.mask.is_some()
            }
            Self::ApplyMask => mask_editable && pixels_editable && layer.mask.is_some(),
            Self::Rasterize => pixels_editable && (layer.text.is_some() || layer.bitmap_shape),
            Self::ClearStyle => pixels_editable && layer.style.is_some(),
            Self::FitSurface => pixels_editable && below.is_some(),
            _ => true,
        }
    }
}

impl App {
    pub(in crate::ui) fn bitmap_contents_layer_menu(&mut self, ui: &mut Ui) {
        let available = self.bitmap_contents_open() && !self.bitmap_free_transform_active();
        let mut entry = |ui: &mut Ui, key: &str, action: Action| {
            let enabled = available
                && self
                    .pixel_edit
                    .as_deref()
                    .is_some_and(|edit| action.enabled(edit, edit.pi.active));
            if menus::item(ui, key, "", enabled) {
                if let Some(edit) = self.pixel_edit.as_deref_mut() {
                    edit.set_edit_layer_mask(false);
                    run(edit, action);
                }
                crate::ui::bitmap_layer_properties::select_component(ui.ctx(), self);
            }
        };
        entry(ui, PixelCmd::LayerNew.key(), Action::New);
        entry(ui, "bitmap.layers.rasterize", Action::Rasterize);
        entry(ui, PixelCmd::LayerDuplicate.key(), Action::Duplicate);
        entry(ui, PixelCmd::LayerDelete.key(), Action::Delete);
        menus::sep(ui);
        entry(ui, PixelCmd::LayerUp.key(), Action::Up);
        entry(ui, PixelCmd::LayerDown.key(), Action::Down);
        menus::sep(ui);
        entry(ui, PixelCmd::MergeDown.key(), Action::MergeDown);
        entry(ui, PixelCmd::Flatten.key(), Action::Flatten);
    }
}

pub(super) fn show(response: &Response, edit: &PixelEdit, index: usize) -> Option<Action> {
    let layer = edit.pi.layers.get(index)?;
    let (visibility, eye) = if layer.visible {
        ("pixel.layer.hide_cmd", LayerIcon::Hidden)
    } else {
        ("pixel.layer.show_cmd", LayerIcon::Shown)
    };
    let (lock, padlock) = if layer.locked {
        ("pixel.layer.unlock_cmd", LayerIcon::Unlocked)
    } else {
        ("pixel.layer.lock_cmd", LayerIcon::Locked)
    };
    Popup::context_menu(response)
        .id(response.id.with("component_menu"))
        .style(menus::menu_popup_style)
        .show(|ui| {
            menus::compact_body(ui, |ui| {
                let mut picked = None;
                let mut entry = |ui: &mut Ui, key: &str, icon, action: Action| {
                    let paint = |p: &egui::Painter, r: Rect, ink: Color32| {
                        draw_icon(p, r.expand(2.0), icon, ink);
                    };
                    if menus::item_drawn(ui, &tr(key), "", action.enabled(edit, index), key, &paint)
                    {
                        picked = Some(action);
                    }
                };
                for (key, icon, action) in [
                    (
                        "docker.properties",
                        LayerIcon::TextLayer,
                        Action::Properties,
                    ),
                    ("pixel.layer.rename_cmd", LayerIcon::Rename, Action::Rename),
                    ("docker.new_layer", LayerIcon::New, Action::New),
                    (
                        "pixel.layer.duplicate",
                        LayerIcon::Duplicate,
                        Action::Duplicate,
                    ),
                ] {
                    entry(ui, key, icon, action);
                }
                if edit.pi.sel.is_some() {
                    entry(ui, "pixel.layer.copy_to", LayerIcon::CopyTo, Action::CopyTo);
                    entry(ui, "pixel.layer.cut_to", LayerIcon::CutTo, Action::CutTo);
                }
                entry(ui, "pixel.layer.paste", LayerIcon::Paste, Action::Paste);
                entry(ui, "pixel.layer.delete", LayerIcon::Delete, Action::Delete);
                menus::sep(ui);
                for (key, icon, action) in [
                    (visibility, eye, Action::Visibility),
                    (lock, padlock, Action::Lock),
                    ("pixel.layer.clip", LayerIcon::Clip, Action::Clip),
                    ("pixel.layer.up", LayerIcon::Up, Action::Up),
                    ("pixel.layer.down", LayerIcon::Down, Action::Down),
                    (
                        "pixel.layer.merge_down",
                        LayerIcon::MergeDown,
                        Action::MergeDown,
                    ),
                    ("pixel.layer.flatten", LayerIcon::Flatten, Action::Flatten),
                ] {
                    entry(ui, key, icon, action);
                }
                menus::sep(ui);
                if layer.mask.is_some() {
                    for (key, icon, action) in [
                        ("pixel.mask.edit", LayerIcon::EditMask, Action::EditMask),
                        (
                            "pixel.mask.invert",
                            LayerIcon::InvertMask,
                            Action::InvertMask,
                        ),
                        ("pixel.mask.apply", LayerIcon::ApplyMask, Action::ApplyMask),
                        (
                            "pixel.mask.delete",
                            LayerIcon::DeleteMask,
                            Action::DeleteMask,
                        ),
                    ] {
                        entry(ui, key, icon, action);
                    }
                } else {
                    entry(ui, "pixel.mask.add", LayerIcon::AddMask, Action::AddMask);
                }
                if layer.text.is_some() || layer.bitmap_shape {
                    entry(
                        ui,
                        "bitmap.layers.rasterize",
                        LayerIcon::Flatten,
                        Action::Rasterize,
                    );
                }
                if layer.style.is_some() {
                    entry(
                        ui,
                        "bitmap.layers.style_clear",
                        LayerIcon::Style,
                        Action::ClearStyle,
                    );
                }
                if index > 0 {
                    entry(
                        ui,
                        "pixel.layer.fit_surface",
                        LayerIcon::FitSurface,
                        Action::FitSurface,
                    );
                }
                picked
            })
        })
        .and_then(|result| result.inner)
}

pub(super) fn run(edit: &mut PixelEdit, action: Action) {
    if matches!(
        action,
        Action::Properties | Action::Rename | Action::Visibility
    ) || !action.enabled(edit, edit.pi.active)
    {
        return;
    }
    let layer_count = edit.pi.layers.len();
    edit.end_text();
    if edit.pi.layers.len() != layer_count || !action.enabled(edit, edit.pi.active) {
        return;
    }
    let changed = match action {
        Action::EditMask => {
            edit.set_edit_layer_mask(true);
            return;
        }
        Action::Paste => edit.paste_pixels(new_layer_name(edit)),
        Action::ApplyMask => edit.apply_all(true, |picture| {
            picture.apply_bitmap_layer_mask().then(|| full(picture))
        }),
        Action::FitSurface => {
            let map = crate::pixel_surface::SurfaceMap::new(
                &crate::pixel_surface::seen_beneath(&edit.pi),
                edit.depth.as_ref(),
            );
            let (depth, light) = (edit.opts.surface_depth, edit.opts.surface_light);
            edit.apply(true, |picture| {
                crate::pixel_surface::fit_to_surface(picture, &map, depth, light)
            })
        }
        _ => {
            let name = matches!(
                action,
                Action::New | Action::Duplicate | Action::CopyTo | Action::CutTo
            )
            .then(|| new_layer_name(edit));
            edit.apply_all(true, |picture| change(picture, action, name))
        }
    };
    if changed {
        edit.view.borrow_mut().thumbs.stale = true;
        if matches!(action, Action::AddMask | Action::InvertMask) {
            edit.set_edit_layer_mask(true);
        } else if matches!(
            action,
            Action::ApplyMask | Action::DeleteMask | Action::MergeDown
        ) {
            edit.set_edit_layer_mask(false);
        }
    }
}

fn full(picture: &PixelImage) -> Dirty {
    [0, 0, picture.width(), picture.height()]
}

fn change(picture: &mut PixelImage, action: Action, name: Option<String>) -> Option<Dirty> {
    let index = picture.active;
    let changed = match action {
        Action::New => {
            picture.add_layer(name?);
            true
        }
        Action::Duplicate => {
            let adjustment = picture.layers.get(index)?.adjust.clone();
            picture.duplicate_layer(name?);
            picture.layers.get_mut(picture.active)?.adjust = adjustment;
            true
        }
        Action::CopyTo | Action::CutTo => {
            picture.selection_to_layer(name?, action == Action::CutTo)
        }
        Action::Delete => picture.delete_layer(),
        Action::Up | Action::Down => picture.move_layer(action == Action::Up),
        Action::MergeDown => merge_down(picture).is_some(),
        Action::Flatten => flatten(picture),
        Action::AddMask => {
            if !picture.add_layer_mask() {
                return None;
            }
            picture.sel = None;
            true
        }
        Action::DeleteMask => picture.delete_layer_mask(),
        _ => {
            let layer = picture.layers.get_mut(index)?;
            match action {
                Action::Lock => layer.locked = !layer.locked,
                Action::Clip => layer.clip = !layer.clip,
                Action::InvertMask => {
                    layer.mask_properties.inverted = !layer.mask_properties.inverted
                }
                Action::Rasterize => {
                    layer.text = None;
                    layer.bitmap_shape = false;
                }
                Action::ClearStyle => {
                    layer.style.take()?;
                    layer.configured_style_effects = 0;
                }
                _ => return None,
            }
            true
        }
    };
    changed.then(|| full(picture))
}

fn merge_pair(layers: &[PixelLayer], top: usize) -> Option<RangeInclusive<usize>> {
    let below = top.checked_sub(1)?;
    let lower = layers.get(below)?;
    let upper = layers.get(top)?;
    if lower.locked || upper.locked || lower.adjust.is_some() {
        return None;
    }
    let backdrop = &layers[..below];
    if lower.clip && backdrop.iter().any(|layer| layer.adjust.is_none()) {
        return None;
    }
    // Adjustments and non-normal blends can sample the full backdrop.
    let visible = |layer: &PixelLayer| layer.visible && layer.opacity > 0.0;
    let needs_backdrop = |layer: &PixelLayer| {
        visible(layer) && (layer.adjust.is_some() || layer.merge != MergeMode::Normal)
    };
    if (needs_backdrop(lower) || needs_backdrop(upper)) && backdrop.iter().any(visible) {
        return None;
    }
    // Keep the source alpha used by clipping above the pair, including
    // clips separated from the pair by adjustment layers.
    let above = layers.iter().skip(top + 1);
    if above
        .take_while(|layer| layer.clip || layer.adjust.is_some())
        .any(|layer| layer.clip)
    {
        return None;
    }
    Some(below..=top)
}

fn merge_down(picture: &mut PixelImage) -> Option<()> {
    let range = merge_pair(&picture.layers, picture.active)?;
    let below = *range.start();

    // apply_all restores the original image if the pair cannot be rendered.
    let mut pair = PixelImage::new(std::mem::take(&mut picture.img));
    pair.layers = picture.layers.drain(range).collect();
    pair.active = 1;
    let pixels = pair
        .composite_bitmap_layers(full(&pair), None)?
        .into_owned();
    let lower = pair.layers.into_iter().next()?;
    picture.layers.insert(below, PixelLayer::new(lower.name));
    picture.active = below;
    picture.img = pixels;
    Some(())
}

fn flatten(picture: &mut PixelImage) -> bool {
    let Some(pixels) = picture.composite_bitmap_layers(full(picture), None) else {
        return false;
    };
    let pixels = pixels.into_owned();
    let Some(base) = picture.layers.first_mut() else {
        return false;
    };
    *base = PixelLayer::new(std::mem::take(&mut base.name));
    picture.layers.truncate(1);
    picture.active = 0;
    picture.img = pixels;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::ui::bitmap_layers::selected_picture;
    use image::{GrayImage, Luma, Rgba, RgbaImage};

    #[test]
    fn merge_down_allows_clipping_inside_the_pair_and_guards_outside_dependencies() {
        let mut layers = ["Base", "Middle", "Top", "Overlay"].map(PixelLayer::new);
        layers[1].clip = true;
        assert_eq!(merge_pair(&layers, 1), Some(0..=1));
        assert!(merge_pair(&layers, 2).is_none());
        layers[1].clip = false;
        layers[2].clip = true;
        assert_eq!(merge_pair(&layers, 2), Some(1..=2));
        assert!(merge_pair(&layers, 1).is_none());
        layers[2].clip = false;
        layers[2].merge = MergeMode::Multiply;
        assert!(merge_pair(&layers, 2).is_none());
        layers[0].visible = false;
        assert_eq!(merge_pair(&layers, 2), Some(1..=2));
        layers[0].visible = true;
        layers[2].merge = MergeMode::Normal;
        layers[2].adjust = Some(crate::fx::new_effect("invert_colors"));
        assert!(merge_pair(&layers, 2).is_none());
        layers[3].clip = true;
        assert!(merge_pair(&layers, 1).is_none());
        layers[3].clip = false;
        assert_eq!(merge_pair(&layers, 1), Some(0..=1));
    }

    #[test]
    fn merge_down_bakes_the_bitmap_masks_as_displayed_and_undo_restores_layers() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let background = Rgba([30, 80, 140, 255]);
        let foreground = Rgba([210, 60, 40, 255]);
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(5, 2, background), None));
        let id = selected_picture(&app).expect("selected bitmap picture");
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("bitmap editor");
        let bottom = &mut edit.pi.layers[0];
        bottom.name = "Background".into();
        bottom.mask = Some(GrayImage::from_pixel(5, 2, Luma([127])));
        bottom.mask_properties.enabled = false;
        edit.pi
            .insert_layer("Foreground", RgbaImage::from_pixel(5, 2, foreground));
        let top = &mut edit.pi.layers[1];
        top.mask = Some(GrayImage::from_fn(5, 2, |x, _| {
            if x < 2 {
                Luma([255])
            } else {
                Luma([0])
            }
        }));
        top.mask_properties.inverted = true;
        top.mask_properties.density = 80;
        top.mask_properties.feather = 1;
        let original = edit.pi.clone();
        let before = edit.pi.composite_bitmap_region(full(&edit.pi), None);
        assert!(before.is_some());

        run(edit, Action::MergeDown);

        assert_eq!(edit.pi.layers.len(), 1);
        assert_eq!(edit.pi.layers[edit.pi.active].name, "Background");
        assert!(edit.pi.layers[edit.pi.active].mask.is_none());
        assert_eq!(
            edit.pi.composite_bitmap_region(full(&edit.pi), None),
            before
        );
        edit.undo();
        assert_eq!(edit.pi, original);
        edit.redo();
        assert_eq!(
            edit.pi.composite_bitmap_region(full(&edit.pi), None),
            before
        );
    }

    #[test]
    fn mask_menu_applies_and_undoes_the_mask_of_its_active_component() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let ink = Rgba([120, 60, 180, 255]);
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(3, 2, ink), None));
        let id = selected_picture(&app).expect("selected bitmap picture");
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("pixel session");
        let (width, height) = edit.pi.img.dimensions();
        assert!(edit.apply_all(true, |picture| {
            picture.insert_layer("Ink", RgbaImage::from_pixel(width, height, ink));
            Some(full(picture))
        }));
        edit.set_selection(Some(GrayImage::from_pixel(width, height, Luma([64]))));
        assert_eq!(edit.pi.active, 1);

        run(edit, Action::AddMask);
        assert_eq!(edit.target, MaskTarget::LayerMask);
        assert!(edit.pi.sel.is_none());
        assert!(edit
            .pi
            .layers
            .first()
            .is_some_and(|layer| layer.mask.is_none()));
        run(edit, Action::InvertMask);
        assert!(edit
            .bitmap_mask_properties()
            .is_some_and(|mask| mask.inverted));
        run(edit, Action::ApplyMask);
        assert_eq!(edit.target, MaskTarget::Pixels);
        assert!(edit.bitmap_mask_properties().is_none());
        assert_eq!(edit.pi.img.get_pixel(0, 0)[3], 191);

        edit.undo();
        assert_eq!(edit.target, MaskTarget::LayerMask);
        assert!(edit
            .bitmap_mask_properties()
            .is_some_and(|mask| mask.inverted));
        assert_eq!(*edit.pi.img.get_pixel(0, 0), ink);
        run(edit, Action::Lock);
        assert!(!Action::DeleteMask.enabled(edit, edit.pi.active));
        assert!(!Action::Delete.enabled(edit, edit.pi.active));
        run(edit, Action::DeleteMask);
        assert!(edit.bitmap_mask_properties().is_some());
    }
}
