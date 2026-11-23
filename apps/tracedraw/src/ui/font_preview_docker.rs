//! Font Preview state and catalog helpers.

use std::collections::HashSet;

/// Transient input and progressive catalog loading for Font Preview.
#[derive(Debug, Default)]
pub struct FontPreviewState {
    /// None until edited; an explicitly empty sample stays empty.
    pub sample_text: Option<String>,
    pub filter: String,
    pub loaded_all: usize,
    paging_filter: String,
}

impl FontPreviewState {
    pub fn sample_text(&self) -> String {
        self.sample_text
            .clone()
            .unwrap_or_else(|| crate::i18n::tr("font_sampler.default_text"))
    }

    /// Call before loading rows after editing the filter.
    pub fn reset_paging_if_filter_changed(&mut self) {
        if self.paging_filter != self.filter {
            self.loaded_all = 0;
            self.paging_filter.clone_from(&self.filter);
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FontGroups {
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
    pub all: Vec<String>,
}

/// Group a filtered catalog in priority order, with at most five recents.
pub fn group_font_families(
    all: &[String],
    favorites: &[String],
    recent: &[String],
    query: &str,
) -> FontGroups {
    let query = query.to_lowercase();
    let matches = |family: &&String| family.to_lowercase().contains(&query);
    let mut seen = HashSet::new();
    let mut favorites: Vec<_> = favorites
        .iter()
        .filter(matches)
        .filter(|family| seen.insert((*family).clone()))
        .cloned()
        .collect();
    favorites.sort_unstable();
    let recent = recent
        .iter()
        .filter(matches)
        .filter(|family| seen.insert((*family).clone()))
        .take(5)
        .cloned()
        .collect();
    let mut all: Vec<_> = all
        .iter()
        .filter(matches)
        .filter(|family| seen.insert((*family).clone()))
        .cloned()
        .collect();
    all.sort_unstable();
    FontGroups {
        favorites,
        recent,
        all,
    }
}

/// Round up to fill the viewport, even when its final row is partial.
pub fn initial_batch_size(viewport_height: f32, row_height: f32) -> usize {
    if !viewport_height.is_finite() || !row_height.is_finite() || row_height <= 0.0 {
        return 1;
    }
    ((viewport_height / row_height).ceil() as usize).max(1)
}

pub fn next_batch_end(loaded: usize, total: usize, page_size: usize) -> usize {
    loaded.saturating_add(page_size).min(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn font_groups_filter_sort_and_deduplicate() {
        let all = names(&[
            "Zulu", "Alpha", "Beta", "Alpha", "Delta", "Gamma", "Eta", "Theta", "Iota",
        ]);
        let favorites = names(&["Zulu", "Alpha", "Zulu"]);
        let recent = names(&[
            "Zulu", "Gamma", "Beta", "Gamma", "Delta", "Eta", "Theta", "Iota",
        ]);
        let groups = group_font_families(&all, &favorites, &recent, "");
        assert_eq!(groups.favorites, names(&["Alpha", "Zulu"]));
        assert_eq!(
            groups.recent,
            names(&["Gamma", "Beta", "Delta", "Eta", "Theta"])
        );
        assert_eq!(groups.all, names(&["Iota"]));
        let groups = group_font_families(&all, &favorites, &recent, "AL");
        assert_eq!(groups.favorites, names(&["Alpha"]));
        assert!(groups.recent.is_empty());
        assert!(groups.all.is_empty());
        let groups = group_font_families(&all, &[], &[], "a");
        assert_eq!(
            groups.all,
            names(&["Alpha", "Beta", "Delta", "Eta", "Gamma", "Iota", "Theta"])
        );
        let groups = group_font_families(&all, &favorites, &recent, "absent");
        assert!(groups.favorites.is_empty() && groups.recent.is_empty() && groups.all.is_empty());
    }

    #[test]
    fn initial_font_batch_fills_viewport() {
        assert_eq!(initial_batch_size(301.0, 30.0), 11);
        assert_eq!(initial_batch_size(300.0, 30.0), 10);
        assert_eq!(initial_batch_size(0.0, 30.0), 1);
        assert_eq!(initial_batch_size(-10.0, 30.0), 1);
        assert_eq!(initial_batch_size(300.0, 0.0), 1);
        assert_eq!(initial_batch_size(f32::NAN, 30.0), 1);
    }

    #[test]
    fn scrolling_appends_one_font_batch() {
        assert_eq!(next_batch_end(0, 25, 10), 10);
        assert_eq!(next_batch_end(10, 25, 10), 20);
        assert_eq!(next_batch_end(20, 25, 10), 25);
        assert_eq!(next_batch_end(25, 25, 10), 25);
        assert_eq!(next_batch_end(0, 0, 10), 0);
        assert_eq!(next_batch_end(usize::MAX - 1, usize::MAX, 10), usize::MAX);
    }

    #[test]
    fn filter_change_resets_progressive_loading() {
        let mut state = FontPreviewState::default();
        assert_eq!(state.loaded_all, 0);
        state.loaded_all = 20;
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 20);
        state.filter = "sans".into();
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 0);
        state.loaded_all = 10;
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 10);
        state.filter.clear();
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 0);
    }

    #[test]
    fn sample_text_preserves_edits_including_empty_text() {
        let mut state = FontPreviewState::default();
        assert_eq!(
            state.sample_text(),
            crate::i18n::tr("font_sampler.default_text")
        );
        for sample in ["Custom sample", "", "   "] {
            state.sample_text = Some(sample.into());
            assert_eq!(state.sample_text(), sample);
        }
    }
}
