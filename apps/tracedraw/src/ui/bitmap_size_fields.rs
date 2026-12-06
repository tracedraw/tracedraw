//! Readouts shared by the standalone bitmap size dialogs.

use crate::app::Units;

pub(super) fn pixel_dimension(mm: f64, dpi: f64) -> u32 {
    (mm / Units::Inches.mm() * dpi).round().max(1.0) as u32
}

/// The uncompressed RGBA composite, in binary units. No pixels are allocated.
pub(super) fn bytes_readout(width: u32, height: u32) -> String {
    let bytes = f64::from(width) * f64::from(height) * 4.0;
    for (scale, unit) in [
        (1_073_741_824.0, "GiB"),
        (1_048_576.0, "MiB"),
        (1024.0, "KiB"),
    ] {
        if bytes >= scale {
            return format!("{:.1} {unit}", bytes / scale);
        }
    }
    format!("{bytes:.0} B")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_size_fields_estimate_the_rgba_composite_without_allocating_pixels() {
        assert_eq!(bytes_readout(2, 3), "24 B");
        assert_eq!(bytes_readout(512, 512), "1.0 MiB");
        assert_eq!(bytes_readout(997, 920), "3.5 MiB");
        assert_eq!(pixel_dimension(25.4, 300.0), 300);
        assert!(bytes_readout(u32::MAX, u32::MAX).ends_with(" GiB"));
    }
}
