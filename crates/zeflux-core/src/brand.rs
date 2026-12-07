use serde::{Deserialize, Serialize};

/// Base Euclidean modular grid dimension for the Resonant Aperture "Z" monogram.
pub const BRAND_GRID_SIZE: f32 = 64.0;

/// Minimum icon pixel size at which the chromatic optical beam is rendered.
/// Below 18px (e.g. 16px macOS Menu Bar), render monochrome blades only.
pub const OPTICAL_BEAM_MIN_PX: f32 = 18.0;

/// Upper aperture prism blade normalized vertices (`u = x / 64.0`, `v = y / 64.0`).
/// Every coordinate is an exact dyadic fraction (`k / 64`) with zero IEEE-754 rounding error.
pub const UPPER_BLADE: [(f32, f32); 6] = [
    (0.125, 0.125),
    (0.78125, 0.125),
    (0.3125, 0.59375),
    (0.125, 0.59375),
    (0.40625, 0.3125),
    (0.125, 0.3125),
];

/// Lower aperture prism blade normalized vertices (`180°` point-symmetric to `UPPER_BLADE`).
pub const LOWER_BLADE: [(f32, f32); 6] = [
    (0.875, 0.875),
    (0.21875, 0.875),
    (0.6875, 0.40625),
    (0.875, 0.40625),
    (0.59375, 0.6875),
    (0.875, 0.6875),
];

/// Diagonal 45-degree chromatic Fresnel beam centered inside the aperture slit (`3:6:3` ratio).
pub const OPTICAL_BEAM: [(f32, f32); 6] = [
    (0.828125, 0.125),
    (0.875, 0.125),
    (0.875, 0.171875),
    (0.171875, 0.875),
    (0.125, 0.875),
    (0.125, 0.828125),
];

/// Rendering variant for the Resonant Aperture monogram.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BrandMarkVariant {
    /// Pure monochrome blades with negative-space diagonal aperture slit.
    Monochrome,
    /// Architectural blades with 45-degree chromatic Fresnel refraction beam.
    #[default]
    Optical,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blades_are_exact_180_degree_point_symmetric() {
        for (upper, lower) in UPPER_BLADE.iter().zip(LOWER_BLADE.iter()) {
            assert_eq!(upper.0 + lower.0, 1.0);
            assert_eq!(upper.1 + lower.1, 1.0);
        }
    }

    #[test]
    fn beam_lies_inside_normalized_active_inset() {
        for &(u, v) in &OPTICAL_BEAM {
            assert!((0.125..=0.875).contains(&u));
            assert!((0.125..=0.875).contains(&v));
        }
        // Opposite corners of the beam are 180-degree symmetric across (0.5, 0.5)
        for i in 0..3 {
            let a = OPTICAL_BEAM[i];
            let b = OPTICAL_BEAM[i + 3];
            assert_eq!(a.0 + b.0, 1.0);
            assert_eq!(a.1 + b.1, 1.0);
        }
    }

    #[test]
    fn all_vertices_are_exact_64th_grid_multiples() {
        for poly in [&UPPER_BLADE[..], &LOWER_BLADE[..], &OPTICAL_BEAM[..]] {
            for &(u, v) in poly {
                assert_eq!((u * BRAND_GRID_SIZE).fract(), 0.0);
                assert_eq!((v * BRAND_GRID_SIZE).fract(), 0.0);
            }
        }
    }
}
