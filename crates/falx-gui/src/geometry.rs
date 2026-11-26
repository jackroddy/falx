//! Points and rectangles in screen points, so the layout arithmetic of the
//! window needs no toolkit type.

/// A position, or an offset, in screen points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// A rectangle in screen points: its top left corner and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: Point,
    pub width: f32,
    pub height: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Point {
        Point { x, y }
    }
}

impl Rect {
    pub fn new(min: Point, width: f32, height: f32) -> Rect {
        Rect { min, width, height }
    }

    pub fn center(&self) -> Point {
        Point::new(
            self.min.x + self.width / 2.0,
            self.min.y + self.height / 2.0,
        )
    }
}
