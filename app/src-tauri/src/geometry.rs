//! Where the window can be clicked, and how it changes size. No system calls.
//! All values are logical pixels.

use serde::{Deserialize, Serialize};

pub const HANDLE_SIZE: f64 = 28.0;
/// The karaoke button comes right after the handle, clockwise around the window.
pub const EDGE_SIZE: f64 = 14.0;
pub const MIN_WIDTH: f64 = 420.0;
pub const MIN_HEIGHT: f64 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

impl Corner {
    pub fn next(self) -> Self {
        match self {
            Self::TopLeft => Self::TopRight,
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
    Nw,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn has_size(&self, (width, height): (f64, f64)) -> bool {
        (width - self.width).abs() < 1.5 && (height - self.height).abs() < 1.5
    }
}

/// Whether a point, measured from the window's top left, should take clicks
/// instead of letting them through.
pub fn takes_clicks(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    corner: Corner,
    button: bool,
    resizing: bool,
) -> bool {
    if x < 0.0 || y < 0.0 || x >= width || y >= height {
        return false;
    }
    let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
    let top = matches!(corner, Corner::TopLeft | Corner::TopRight);
    // From the corner that the handle is in.
    let from_side = if left { x } else { width - x };
    let from_end = if top { y } else { height - y };
    let beside = left == top; // or else above or below
    let (along, across) = if beside {
        (from_side, from_end)
    } else {
        (from_end, from_side)
    };
    let buttons = if button { 2.0 } else { 1.0 } * HANDLE_SIZE;
    if across < HANDLE_SIZE && along < buttons {
        return true;
    }
    resizing
        && (x < EDGE_SIZE || y < EDGE_SIZE || x >= width - EDGE_SIZE || y >= height - EDGE_SIZE)
}

/// Whether the handle, a square with sides of `size` in a corner of the window, can
/// be clicked on one of the screens. Without it the window could not be moved back.
pub fn in_reach(window: Rect, corner: Corner, size: f64, screens: &[Rect]) -> bool {
    const ENOUGH: f64 = 4.0;
    let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
    let top = matches!(corner, Corner::TopLeft | Corner::TopRight);
    let x = window.x + if left { 0.0 } else { window.width - size };
    let y = window.y + if top { 0.0 } else { window.height - size };
    screens.iter().any(|screen| {
        let across = (x + size).min(screen.x + screen.width) - x.max(screen.x);
        let down = (y + size).min(screen.y + screen.height) - y.max(screen.y);
        across >= ENOUGH && down >= ENOUGH
    })
}

/// Where a window of this size goes: lower middle of `area`, but never above it.
pub fn resting_place(area: Rect, width: f64, height: f64) -> (f64, f64) {
    const MARGIN: f64 = 24.0;
    (
        area.x + (area.width - width) / 2.0,
        (area.y + area.height - height - MARGIN).max(area.y),
    )
}

/// The window after dragging `edge` by `dx`, `dy`. The opposite edge stays put,
/// also when the smallest or the `largest` size is reached.
pub fn resized(start: Rect, edge: Edge, dx: f64, dy: f64, largest: (f64, f64)) -> Rect {
    let width = |width: f64| width.min(largest.0).max(MIN_WIDTH);
    let height = |height: f64| height.min(largest.1).max(MIN_HEIGHT);
    let mut rect = start;
    match edge {
        Edge::E | Edge::Ne | Edge::Se => rect.width = width(start.width + dx),
        Edge::W | Edge::Nw | Edge::Sw => {
            rect.width = width(start.width - dx);
            rect.x = start.x + start.width - rect.width;
        }
        Edge::N | Edge::S => {}
    }
    match edge {
        Edge::S | Edge::Se | Edge::Sw => rect.height = height(start.height + dy),
        Edge::N | Edge::Ne | Edge::Nw => {
            rect.height = height(start.height - dy);
            rect.y = start.y + start.height - rect.height;
        }
        Edge::E | Edge::W => {}
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f64, f64) = (1512.0, 982.0);
    const START: Rect = Rect {
        x: 100.0,
        y: 200.0,
        width: 800.0,
        height: 180.0,
    };

    #[test]
    fn the_handle_must_be_on_a_screen() {
        let screen = |x: f64| Rect {
            x,
            y: 0.0,
            width: 1000.0,
            height: 600.0,
        };
        let window = |x: f64, y: f64| Rect {
            x,
            y,
            width: 400.0,
            height: 100.0,
        };
        let reach = |at, corner| in_reach(at, corner, 28.0, &[screen(0.0), screen(1000.0)]);
        assert!(reach(window(1500.0, 50.0), Corner::TopLeft));
        assert!(
            !reach(window(2100.0, 50.0), Corner::TopLeft),
            "an unplugged screen"
        );
        assert!(!reach(window(-100.0, 50.0), Corner::TopLeft));
        assert!(reach(window(-100.0, 50.0), Corner::TopRight));
        assert!(!reach(window(100.0, 590.0), Corner::BottomLeft));
        assert!(reach(window(-10.0, -10.0), Corner::TopLeft), "partly off");
    }

    #[test]
    fn only_the_handle_takes_clicks() {
        let hit = |x, y, corner| takes_clicks(x, y, 800.0, 180.0, corner, false, false);
        assert!(hit(5.0, 5.0, Corner::TopLeft));
        assert!(!hit(5.0, 5.0, Corner::TopRight));
        assert!(hit(795.0, 5.0, Corner::TopRight));
        assert!(hit(795.0, 175.0, Corner::BottomRight));
        assert!(hit(5.0, 175.0, Corner::BottomLeft));
        assert!(!hit(400.0, 90.0, Corner::TopLeft));
        assert!(!hit(28.0, 5.0, Corner::TopLeft));
    }

    #[test]
    fn the_karaoke_button_comes_clockwise_after_the_handle() {
        let hit = |x, y, corner| takes_clicks(x, y, 800.0, 180.0, corner, true, false);
        for (x, y, corner) in [
            (40.0, 5.0, Corner::TopLeft),
            (795.0, 40.0, Corner::TopRight),
            (760.0, 175.0, Corner::BottomRight),
            (5.0, 140.0, Corner::BottomLeft),
        ] {
            assert!(hit(x, y, corner), "{corner:?}");
            assert!(!takes_clicks(x, y, 800.0, 180.0, corner, false, false));
        }
        assert!(!hit(5.0, 40.0, Corner::TopLeft));
        assert!(!hit(60.0, 5.0, Corner::TopLeft));
    }

    #[test]
    fn outside_never_takes_clicks() {
        for (x, y) in [(-1.0, 5.0), (5.0, -1.0), (800.0, 5.0), (5.0, 180.0)] {
            for corner in [
                Corner::TopLeft,
                Corner::TopRight,
                Corner::BottomRight,
                Corner::BottomLeft,
            ] {
                assert!(
                    !takes_clicks(x, y, 800.0, 180.0, corner, true, true),
                    "{x} {y} {corner:?}"
                );
            }
        }
    }

    #[test]
    fn edges_take_clicks_only_while_resizing() {
        for (x, y) in [(400.0, 3.0), (400.0, 177.0), (3.0, 90.0), (797.0, 90.0)] {
            assert!(!takes_clicks(
                x,
                y,
                800.0,
                180.0,
                Corner::TopLeft,
                false,
                false
            ));
            assert!(takes_clicks(
                x,
                y,
                800.0,
                180.0,
                Corner::TopLeft,
                false,
                true
            ));
        }
        assert!(!takes_clicks(
            400.0,
            90.0,
            800.0,
            180.0,
            Corner::TopLeft,
            true,
            true
        ));
    }

    #[test]
    fn rests_in_the_lower_middle_and_never_above_the_area() {
        let area = |height| Rect {
            x: 0.0,
            y: 25.0,
            width: 1512.0,
            height,
        };
        assert_eq!(resting_place(area(900.0), 800.0, 180.0), (356.0, 721.0));
        assert_eq!(resting_place(area(100.0), 800.0, 180.0), (356.0, 25.0));
    }

    #[test]
    fn four_steps_return_to_the_first_corner() {
        let start = Corner::default();
        assert_eq!(start.next().next().next().next(), start);
    }

    #[test]
    fn resizing_keeps_the_opposite_edge() {
        let rect = resized(START, Edge::Nw, 50.0, 20.0, SCREEN);
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (150.0, 220.0, 750.0, 160.0)
        );
        let rect = resized(START, Edge::Se, 50.0, 20.0, SCREEN);
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (100.0, 200.0, 850.0, 200.0)
        );
        assert_eq!(resized(START, Edge::N, 50.0, 0.0, SCREEN), START);
    }

    #[test]
    fn largest_size_is_the_screen() {
        let rect = resized(START, Edge::Nw, -5000.0, -5000.0, SCREEN);
        assert_eq!((rect.width, rect.height), SCREEN);
        assert_eq!(rect.x + rect.width, START.x + START.width);
        assert_eq!(rect.y + rect.height, START.y + START.height);
    }

    #[test]
    fn smallest_size_does_not_push_the_window() {
        let rect = resized(START, Edge::Nw, 5000.0, 5000.0, SCREEN);
        assert_eq!((rect.width, rect.height), (MIN_WIDTH, MIN_HEIGHT));
        assert_eq!(rect.x + rect.width, START.x + START.width);
        assert_eq!(rect.y + rect.height, START.y + START.height);
    }
}
