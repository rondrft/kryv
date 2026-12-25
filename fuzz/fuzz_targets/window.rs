#![no_main]

// The application cannot be a dependency of this crate, and this file only has arithmetic.
#[allow(dead_code)]
#[path = "../../app/src/placement.rs"]
mod placement;

use libfuzzer_sys::fuzz_target;
use placement::{Area, Bounds, Placement, corrected, restored};

fuzz_target!(|bytes: &[u8]| {
    let Ok(saved) = serde_json::from_slice::<Placement>(bytes) else {
        return;
    };
    let area = |x, y, width, height, scale| Area {
        bounds: Bounds { x, y, width, height },
        scale,
    };
    let areas = [
        area(0, 0, 1920, 1032, 1.0),
        area(-3840, -200, 3840, 2064, 2.0),
    ];
    if let Some((bounds, _)) = restored(saved, &areas) {
        assert_eq!(corrected(bounds, &areas), None);
    }
});
