//! Where the capsule goes: the screen with the focus, the bottom centre of its work area, and
//! the part of the window that takes clicks. Pure geometry in the platform's global screen
//! coordinates, y downwards: points from the main display's top left on macOS (Quartz),
//! physical pixels of the virtual screen on Windows.

/// The window, in logical pixels: room for the capsule's halo around the failure card.
pub(super) const WINDOW: (f64, f64) = (528.0, 320.0);
/// Logical pixels between the window's bottom and the work area's (the capsule's own bottom is
/// another 56 above it, `--capsule-bottom` in `capsule.css`).
pub(super) const BOTTOM_GAP: f64 = 16.0;
/// The failure card inside the window, logical pixels from its top left (`capsule.css`).
const CARD: Rect = Rect {
    x: 64.0,
    y: 56.0,
    width: 400.0,
    height: 208.0,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Rect {
    pub(crate) fn centre(&self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }

    /// Half-open, as screens tile: a point on the edge between two belongs to one.
    pub(crate) fn contains(&self, point: Point) -> bool {
        point.x >= self.x
            && point.x < self.x + self.width
            && point.y >= self.y
            && point.y < self.y + self.height
    }

    fn distance_to(&self, point: Point) -> f64 {
        let dx = (self.x - point.x)
            .max(point.x - self.x - self.width)
            .max(0.0);
        let dy = (self.y - point.y)
            .max(point.y - self.y - self.height)
            .max(0.0);
        dx.hypot(dy)
    }
}

/// A display: its bounds and work area (without the menu bar, Dock or taskbar), and how many
/// global units one logical pixel takes on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Screen {
    pub(crate) bounds: Rect,
    pub(crate) work_area: Rect,
    pub(crate) scale: f64,
}

/// Where the window was put, for showing it again and for knowing where the card is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placed {
    pub(crate) frame: Rect,
    pub(crate) scale: f64,
}

impl Placed {
    /// The failure card, in global coordinates.
    pub(crate) fn card(&self) -> Rect {
        Rect {
            x: self.frame.x + CARD.x * self.scale,
            y: self.frame.y + CARD.y * self.scale,
            width: CARD.width * self.scale,
            height: CARD.height * self.scale,
        }
    }
}

/// A monitor as Tauri gives it, in physical pixels, as a screen in global units. On macOS a
/// monitor's "physical" pixels are its points times its own scale, so dividing by that scale
/// gives Quartz points back, where one logical pixel is one point.
pub(crate) fn screen(bounds: Rect, work_area: Rect, scale: f64, is_in_points: bool) -> Screen {
    let units = if is_in_points && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let convert = |rect: Rect| Rect {
        x: rect.x / units,
        y: rect.y / units,
        width: rect.width / units,
        height: rect.height / units,
    };
    Screen {
        bounds: convert(bounds),
        work_area: convert(work_area),
        scale: if is_in_points { 1.0 } else { scale },
    }
}

/// The screen holding `point`, else the nearest one.
pub(crate) fn pick(screens: &[Screen], point: Point) -> Option<&Screen> {
    screens
        .iter()
        .find(|screen| screen.bounds.contains(point))
        .or_else(|| {
            screens.iter().min_by(|a, b| {
                a.bounds
                    .distance_to(point)
                    .total_cmp(&b.bounds.distance_to(point))
            })
        })
}

/// The window at the bottom centre of `screen`'s work area, whole pixels, never outside it.
pub(crate) fn bottom_centre(screen: &Screen) -> Placed {
    let area = screen.work_area;
    let width = (WINDOW.0 * screen.scale).round().min(area.width.max(1.0));
    let height = (WINDOW.1 * screen.scale).round().min(area.height.max(1.0));
    let gap = (BOTTOM_GAP * screen.scale).round();
    let x = (area.x + (area.width - width) / 2.0).round();
    let y = (area.y + area.height - height - gap).round().max(area.y);
    Placed {
        frame: Rect {
            x,
            y,
            width,
            height,
        },
        scale: screen.scale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// A 1512×982 point MacBook with a 2560×1440 display to its left, tops aligned.
    fn mac_screens() -> Vec<Screen> {
        vec![
            Screen {
                bounds: rect(0.0, 0.0, 1512.0, 982.0),
                work_area: rect(0.0, 38.0, 1512.0, 870.0),
                scale: 1.0,
            },
            Screen {
                bounds: rect(-2560.0, 0.0, 2560.0, 1440.0),
                work_area: rect(-2560.0, 25.0, 2560.0, 1415.0),
                scale: 1.0,
            },
        ]
    }

    #[test]
    fn reads_mac_monitors_back_in_points_and_windows_ones_in_pixels() {
        // A Retina display left of the main one: Tauri scales each by its own factor.
        let retina = screen(
            rect(-5120.0, 0.0, 5120.0, 2880.0),
            rect(-5120.0, 50.0, 5120.0, 2830.0),
            2.0,
            true,
        );
        assert_eq!(retina.bounds, rect(-2560.0, 0.0, 2560.0, 1440.0));
        assert_eq!(retina.work_area, rect(-2560.0, 25.0, 2560.0, 1415.0));
        assert_eq!(retina.scale, 1.0);
        let windows = screen(
            rect(1920.0, 0.0, 3840.0, 2160.0),
            rect(1920.0, 0.0, 3840.0, 2088.0),
            1.5,
            false,
        );
        assert_eq!(windows.bounds, rect(1920.0, 0.0, 3840.0, 2160.0));
        assert_eq!(windows.scale, 1.5);
    }

    #[test]
    fn picks_the_screen_holding_the_focused_window() {
        let screens = mac_screens();
        let left = pick(
            &screens,
            Point {
                x: -900.0,
                y: 700.0,
            },
        )
        .unwrap();
        assert_eq!(left.bounds.x, -2560.0);
        let main = pick(&screens, Point { x: 10.0, y: 10.0 }).unwrap();
        assert_eq!(main.bounds.x, 0.0);
        // On the shared edge, the screen it starts.
        let edge = pick(&screens, Point { x: 0.0, y: 500.0 }).unwrap();
        assert_eq!(edge.bounds.x, 0.0);
    }

    #[test]
    fn takes_the_nearest_screen_for_a_point_off_every_screen() {
        let screens = mac_screens();
        // Below the MacBook, where the taller display does not reach.
        let near = pick(
            &screens,
            Point {
                x: 700.0,
                y: 1300.0,
            },
        )
        .unwrap();
        assert_eq!(near.bounds.x, 0.0);
        let far_left = pick(
            &screens,
            Point {
                x: -4000.0,
                y: 300.0,
            },
        )
        .unwrap();
        assert_eq!(far_left.bounds.x, -2560.0);
        assert!(pick(&[], Point { x: 0.0, y: 0.0 }).is_none());
    }

    #[test]
    fn sits_above_the_dock_at_the_bottom_centre_in_points() {
        let screens = mac_screens();
        let placed = bottom_centre(&screens[0]);
        assert_eq!(
            placed.frame,
            rect(492.0, 38.0 + 870.0 - 320.0 - 16.0, 528.0, 320.0)
        );
        let left = bottom_centre(&screens[1]);
        assert_eq!(left.frame.x, -2560.0 + 1016.0);
    }

    #[test]
    fn sizes_by_the_screen_it_lands_on_in_physical_pixels() {
        // Windows: a 150% display to the right of a 100% one, taskbar 72 pixels high.
        let screen = Screen {
            bounds: rect(1920.0, 0.0, 3840.0, 2160.0),
            work_area: rect(1920.0, 0.0, 3840.0, 2088.0),
            scale: 1.5,
        };
        let placed = bottom_centre(&screen);
        assert_eq!(
            placed.frame,
            rect(1920.0 + 1524.0, 2088.0 - 480.0 - 24.0, 792.0, 480.0)
        );
        assert_eq!(
            placed.card(),
            rect(3444.0 + 96.0, 1584.0 + 84.0, 600.0, 312.0)
        );
    }

    #[test]
    fn never_leaves_a_tiny_work_area() {
        let screen = Screen {
            bounds: rect(100.0, 100.0, 300.0, 80.0),
            work_area: rect(100.0, 100.0, 300.0, 80.0),
            scale: 1.0,
        };
        let placed = bottom_centre(&screen);
        assert_eq!(placed.frame, rect(100.0, 100.0, 300.0, 80.0));
    }

    #[test]
    fn the_card_takes_clicks_and_its_halo_does_not() {
        let placed = Placed {
            frame: rect(492.0, 572.0, 528.0, 320.0),
            scale: 1.0,
        };
        let card = placed.card();
        assert!(card.contains(Point {
            x: 492.0 + 70.0,
            y: 572.0 + 60.0
        }));
        assert!(card.contains(Point {
            x: 492.0 + 463.0,
            y: 572.0 + 263.0
        }));
        // The window's see-through margin around the card.
        assert!(!card.contains(Point {
            x: 492.0 + 30.0,
            y: 572.0 + 150.0
        }));
        assert!(!card.contains(Point {
            x: 492.0 + 264.0,
            y: 572.0 + 300.0
        }));
        assert!(!card.contains(Point {
            x: 492.0 + 264.0,
            y: 572.0 + 20.0
        }));
    }
}
