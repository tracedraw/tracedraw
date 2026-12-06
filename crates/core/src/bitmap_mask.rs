//! Editable raster mask settings for standalone bitmap layers.

use serde::{Deserialize, Serialize};

/// Properties of a bitmap mask, independent of its source pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct BitmapMaskProperties {
    pub enabled: bool,
    pub density: u8,
    pub feather: u16,
    pub inverted: bool,
}

impl Default for BitmapMaskProperties {
    fn default() -> Self {
        Self {
            enabled: true,
            density: 100,
            feather: 0,
            inverted: false,
        }
    }
}

impl BitmapMaskProperties {
    pub const MAX_FEATHER: u16 = 250;
    const DATA_KEY: &str = "bitmap.mask_properties";

    /// Read mask metadata without loading the source pixels. A recorded null
    /// means no mask, while legacy drawings may have no metadata entry.
    pub fn from_data(data: &[(String, String)]) -> Option<Option<Self>> {
        let (_, encoded) = data.iter().find(|(key, _)| key == Self::DATA_KEY)?;
        serde_json::from_str::<Option<Self>>(encoded)
            .ok()
            .map(|properties| properties.map(Self::normalized))
    }

    /// Older adjustment layers store a mask in their image's alpha.
    pub fn adjustment_from_data(data: &[(String, String)]) -> Option<Self> {
        Self::from_data(data).unwrap_or_else(|| Some(Self::default()))
    }

    /// Record the mask settings or its absence for the layer list.
    pub fn update_data(data: &mut Vec<(String, String)>, properties: Option<Self>) {
        if let Ok(encoded) = serde_json::to_string(&properties.map(Self::normalized)) {
            data.retain(|(key, _)| key != Self::DATA_KEY);
            data.push((Self::DATA_KEY.into(), encoded));
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn normalized(self) -> Self {
        Self {
            density: self.density.min(100),
            feather: self.feather.min(Self::MAX_FEATHER),
            ..self
        }
    }

    /// Mask alpha after inversion and density. Zero density shows the
    /// layer everywhere within its own bounds.
    pub fn alpha(self, source: u8) -> u8 {
        let source = if self.inverted { 255 - source } else { source };
        let hidden = u16::from(255 - source);
        let density = u16::from(self.density.min(100));
        255 - ((hidden * density + 50) / 100) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_mask_metadata_distinguishes_legacy_layers_from_removed_masks() {
        let mut data = Vec::new();
        assert_eq!(BitmapMaskProperties::from_data(&data), None);
        assert_eq!(
            BitmapMaskProperties::adjustment_from_data(&data),
            Some(BitmapMaskProperties::default())
        );

        BitmapMaskProperties::update_data(&mut data, None);
        assert_eq!(BitmapMaskProperties::from_data(&data), Some(None));
        assert_eq!(BitmapMaskProperties::adjustment_from_data(&data), None);

        let mask = BitmapMaskProperties {
            density: 120,
            feather: 300,
            inverted: true,
            ..Default::default()
        };
        BitmapMaskProperties::update_data(&mut data, Some(mask));
        assert_eq!(
            BitmapMaskProperties::from_data(&data),
            Some(Some(mask.normalized()))
        );
        assert_eq!(
            BitmapMaskProperties::adjustment_from_data(&data),
            Some(mask.normalized())
        );
        assert_eq!(data.len(), 1);
    }
}
