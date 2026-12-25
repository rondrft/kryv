//! Where the window goes. Everything here is arithmetic, so it can be tested without a screen.

use serde::{Deserialize, Serialize};

/// Part of the screen that the window takes the first time.
const SHARE: f64 = 0.8;

/// Smallest size that is chosen without asking, unless the screen is smaller. The user can go
/// further, down to the minimum of `tauri.conf.json`.
const COMFORTABLE: (f64, f64) = (960.0, 640.0);

/// Largest size that is chosen without asking. Beyond it the lines are too long to read.
const LARGEST: (f64, f64) = (1600.0, 1000.0);

/// Anything beyond this in the saved file is damage.
const LIMIT: f64 = 32_000.0;

/// A rectangle of the desktop, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The part of a monitor that the taskbar leaves free.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub bounds: Bounds,
    /// Physical pixels for each logical one.
    pub scale: f64,
}

/// The window between runs. The size is in logical pixels, so that it looks the same after
/// changing the scale of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// Corner of the window without maximizing, in physical pixels of the desktop.
    pub x: i32,
    pub y: i32,
    pub width: f64,
    pub height: f64,
    pub is_maximized: bool,
}

impl Bounds {
    /// The same without a strip on every side.
    pub fn inset(self, strip: i32) -> Self {
        Self {
            x: self.x + strip,
            y: self.y + strip,
            width: (self.width - 2 * strip).max(0),
            height: (self.height - 2 * strip).max(0),
        }
    }

    fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    /// Pixels that both share.
    fn overlap(self, other: Self) -> i64 {
        let width = (self.right().min(other.right())).saturating_sub(self.x.max(other.x));
        let height = (self.bottom().min(other.bottom())).saturating_sub(self.y.max(other.y));
        i64::from(width.max(0)) * i64::from(height.max(0))
    }

    /// Moves it into the area, and shrinks it only if it does not fit.
    fn inside(self, area: Self) -> Self {
        let width = self.width.min(area.width);
        let height = self.height.min(area.height);
        Self {
            x: self.x.clamp(area.x, area.right() - width),
            y: self.y.clamp(area.y, area.bottom() - height),
            width,
            height,
        }
    }
}

/// Bounds for a window that was never opened, in the middle of the area.
pub fn initial(area: Area) -> Bounds {
    let length = |available: i32, least: f64, most: f64| {
        let chosen = (f64::from(available) * SHARE).clamp(least * area.scale, most * area.scale);
        (chosen.round() as i32).min(available)
    };
    let width = length(area.bounds.width, COMFORTABLE.0, LARGEST.0);
    let height = length(area.bounds.height, COMFORTABLE.1, LARGEST.1);
    Bounds {
        x: area.bounds.x + (area.bounds.width - width) / 2,
        y: area.bounds.y + (area.bounds.height - height) / 2,
        width,
        height,
    }
}

/// Bounds for a window that was open before, and the area where they are. The first area is the
/// one of the main monitor, which takes the windows of the monitors that are gone.
pub fn restored(saved: Placement, areas: &[Area]) -> Option<(Bounds, Area)> {
    let is_size = |length: f64| (1.0..LIMIT).contains(&length);
    if !is_size(saved.width) || !is_size(saved.height) {
        return None;
    }
    let bounds_in = |area: Area| Bounds {
        x: saved.x,
        y: saved.y,
        width: (saved.width * area.scale).round() as i32,
        height: (saved.height * area.scale).round() as i32,
    };
    let area = best(areas, |area| bounds_in(area).overlap(area.bounds))?;
    let bounds = bounds_in(area);
    if bounds.overlap(area.bounds) > 0 {
        return Some((bounds.inside(area.bounds), area));
    }
    // Its monitor is gone, so only the size is worth keeping.
    let main = *areas.first()?;
    let Bounds { width, height, .. } = bounds_in(main).inside(main.bounds);
    let centered = Bounds {
        x: main.bounds.x + (main.bounds.width - width) / 2,
        y: main.bounds.y + (main.bounds.height - height) / 2,
        width,
        height,
    };
    Some((centered, main))
}

/// Where an open window has to go to be whole on the screen. `None` if it already is.
pub fn corrected(window: Bounds, areas: &[Area]) -> Option<Bounds> {
    let area = best(areas, |area| window.overlap(area.bounds))?;
    let bounds = window.inside(area.bounds);
    (bounds != window).then_some(bounds)
}

/// The first of the areas with the highest score.
fn best(areas: &[Area], score: impl Fn(Area) -> i64) -> Option<Area> {
    let mut best: Option<(i64, Area)> = None;
    for &area in areas {
        let score = score(area);
        if best.is_none_or(|(highest, _)| score > highest) {
            best = Some((score, area));
        }
    }
    best.map(|(_, area)| area)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: i32, y: i32, width: i32, height: i32) -> Bounds {
        Bounds {
            x,
            y,
            width,
            height,
        }
    }

    fn area(x: i32, y: i32, width: i32, height: i32, scale: f64) -> Area {
        Area {
            bounds: bounds(x, y, width, height),
            scale,
        }
    }

    fn saved(x: i32, y: i32, width: f64, height: f64) -> Placement {
        Placement {
            x,
            y,
            width,
            height,
            is_maximized: false,
        }
    }

    #[test]
    fn a_strip_is_left_on_every_side() {
        assert_eq!(bounds(10, 0, 100, 50).inset(2), bounds(12, 2, 96, 46));
        assert_eq!(bounds(0, 0, 3, 0).inset(2), bounds(2, 2, 0, 0));
    }

    fn is_inside(window: Bounds, area: Area) -> bool {
        window.inside(area.bounds) == window
    }

    /// Screens without a taskbar of 48 logical pixels at the bottom.
    fn screens() -> Vec<Area> {
        [
            (1024, 768, 1.0),
            (1280, 720, 1.5),
            (1366, 768, 1.25),
            (1920, 1080, 1.0),
            (1920, 1080, 1.5),
            (1920, 1080, 1.75),
            (2560, 1440, 1.5),
            (3440, 1440, 1.0),
            (3840, 2160, 2.0),
            (1080, 1920, 1.0),
        ]
        .map(|(width, height, scale)| {
            let taskbar = (48.0 * scale) as i32;
            area(0, 0, width, height - taskbar, scale)
        })
        .to_vec()
    }

    #[test]
    fn the_first_window_is_whole_and_centered_on_every_screen() {
        for screen in screens() {
            let window = initial(screen);
            assert!(is_inside(window, screen), "{window:?} in {screen:?}");
            let left = window.x - screen.bounds.x;
            let right = screen.bounds.right() - window.right();
            assert!((left - right).abs() <= 1, "{window:?} in {screen:?}");
        }
    }

    #[test]
    fn the_first_window_takes_most_of_the_screen_within_limits() {
        let size = |screen| {
            let window = initial(screen);
            (window.width, window.height)
        };
        assert_eq!(size(area(0, 0, 1920, 1032, 1.0)), (1536, 826));
        assert_eq!(size(area(0, 0, 1024, 720, 1.0)), (960, 640));
        // 1366x768 at 125 %: the comfortable height does not fit, and the taskbar stays free.
        assert_eq!(size(area(0, 0, 1366, 708, 1.25)), (1200, 708));
        assert_eq!(size(area(0, 0, 3440, 1392, 1.0)), (1600, 1000));
        assert_eq!(size(area(0, 0, 3840, 2064, 2.0)), (3072, 1651));
    }

    #[test]
    fn the_first_window_respects_a_taskbar_on_any_edge() {
        for screen in [
            area(0, 48, 1024, 720, 1.0),
            area(0, 0, 1024, 720, 1.0),
            area(62, 0, 962, 768, 1.0),
            area(0, 0, 962, 768, 1.0),
        ] {
            assert!(is_inside(initial(screen), screen));
        }
    }

    #[test]
    fn a_window_comes_back_where_it_was() {
        let screens = [area(0, 0, 1920, 1032, 1.0), area(-2560, 0, 2560, 1368, 1.5)];
        let window = restored(saved(100, 80, 1200.0, 700.0), &screens);
        assert_eq!(window, Some((bounds(100, 80, 1200, 700), screens[0])));
        // To the left of the main monitor, where the scale is another one.
        let window = restored(saved(-2000, 80, 1200.0, 700.0), &screens);
        assert_eq!(window, Some((bounds(-2000, 80, 1800, 1050), screens[1])));
    }

    #[test]
    fn a_window_of_a_missing_monitor_goes_to_the_main_one() {
        let main = area(0, 0, 1366, 720, 1.0);
        let window = restored(saved(2200, 300, 1000.0, 600.0), &[main]);
        assert_eq!(window, Some((bounds(183, 60, 1000, 600), main)));
        let window = restored(saved(-4000, -900, 3000.0, 2000.0), &[main]);
        assert_eq!(window, Some((main.bounds, main)));
    }

    #[test]
    fn a_window_that_sticks_out_is_pushed_back() {
        let main = area(0, 48, 1024, 720, 1.0);
        for (x, y) in [(-300, 100), (800, 100), (10, 0), (10, 700), (900, 760)] {
            let (window, _) = restored(saved(x, y, 700.0, 500.0), &[main]).expect("a window");
            assert!(is_inside(window, main), "{window:?}");
            assert_eq!((window.width, window.height), (700, 500));
        }
    }

    #[test]
    fn a_window_shrinks_when_the_screen_does() {
        let small = area(0, 0, 1024, 720, 1.0);
        let window = restored(saved(200, 100, 1536.0, 826.0), &[small]);
        assert_eq!(window, Some((small.bounds, small)));
        // The same screen with a larger scale has less room.
        let scaled = area(0, 0, 1920, 1008, 1.5);
        let window = restored(saved(192, 103, 1536.0, 826.0), &[scaled]);
        assert_eq!(window, Some((scaled.bounds, scaled)));
    }

    #[test]
    fn damaged_values_are_ignored() {
        let main = area(0, 0, 1920, 1032, 1.0);
        for (width, height) in [
            (0.0, 700.0),
            (1200.0, -5.0),
            (f64::NAN, 700.0),
            (1200.0, f64::INFINITY),
            (1e12, 700.0),
        ] {
            assert_eq!(restored(saved(0, 0, width, height), &[main]), None);
        }
        let far = restored(saved(i32::MAX, i32::MIN, 1200.0, 700.0), &[main]);
        assert_eq!(far, Some((bounds(360, 166, 1200, 700), main)));
        assert_eq!(restored(saved(0, 0, 1200.0, 700.0), &[]), None);
    }

    #[test]
    fn an_open_window_moves_only_if_it_has_to() {
        let screens = [area(0, 0, 1920, 1032, 1.0), area(1920, 0, 1280, 672, 1.0)];
        assert_eq!(corrected(bounds(100, 100, 800, 600), &screens), None);
        assert_eq!(corrected(bounds(2000, 20, 800, 600), &screens), None);
        assert_eq!(
            corrected(bounds(2000, 200, 1500, 900), &screens),
            Some(bounds(1920, 0, 1280, 672))
        );
        assert_eq!(corrected(bounds(0, 0, 10, 10), &[]), None);
    }
}
