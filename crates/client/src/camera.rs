//! World ↔ screen transform. Screen units are CSS pixels; the renderer multiplies by DPR.

use xtt_doc::Point;
use xtt_protocol::Rect;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// World coordinate shown at the screen's top-left corner.
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
    /// Viewport size in CSS pixels.
    pub width: f32,
    pub height: f32,
    pub dpr: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, zoom: 1.0, width: 1.0, height: 1.0, dpr: 1.0 }
    }
}

impl Camera {
    pub fn world_to_screen(&self, p: Point) -> Point {
        Point { x: (p.x - self.x) * self.zoom, y: (p.y - self.y) * self.zoom }
    }

    pub fn screen_to_world(&self, p: Point) -> Point {
        Point { x: p.x / self.zoom + self.x, y: p.y / self.zoom + self.y }
    }

    /// Pan by a screen-space delta.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.x -= dx / self.zoom;
        self.y -= dy / self.zoom;
    }

    /// Zoom by `factor`, keeping the world point under `screen_anchor` fixed.
    pub fn zoom_at(&mut self, screen_anchor: Point, factor: f32) {
        let before = self.screen_to_world(screen_anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.x = before.x - screen_anchor.x / self.zoom;
        self.y = before.y - screen_anchor.y / self.zoom;
    }

    /// Visible world rectangle.
    pub fn view_rect(&self) -> Rect {
        Rect { x: self.x, y: self.y, w: self.width / self.zoom, h: self.height / self.zoom }
    }

    /// Column-major 4x4 matrix mapping world coords → clip space (for WGSL uniforms).
    pub fn view_proj(&self) -> [[f32; 4]; 4] {
        let sx = 2.0 * self.zoom / self.width;
        let sy = -2.0 * self.zoom / self.height;
        [
            [sx, 0.0, 0.0, 0.0],
            [0.0, sy, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [-1.0 - self.x * sx, 1.0 - self.y * sy, 0.0, 1.0],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_keeps_anchor() {
        let mut c = Camera { width: 800.0, height: 600.0, ..Default::default() };
        let anchor = Point { x: 200.0, y: 100.0 };
        let w = c.screen_to_world(anchor);
        c.zoom_at(anchor, 2.5);
        let w2 = c.screen_to_world(anchor);
        assert!((w.x - w2.x).abs() < 1e-4 && (w.y - w2.y).abs() < 1e-4);
    }

    use proptest::prelude::*;

    fn camera() -> impl Strategy<Value = Camera> {
        (-1e3f32..1e3, -1e3f32..1e3, MIN_ZOOM..MAX_ZOOM, 100f32..4000.0, 100f32..4000.0)
            .prop_map(|(x, y, zoom, width, height)| Camera { x, y, zoom, width, height, dpr: 1.0 })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn screen_world_round_trip(c in camera(), sx in -2000f32..2000.0, sy in -2000f32..2000.0) {
            let s = Point { x: sx, y: sy };
            let back = c.world_to_screen(c.screen_to_world(s));
            // f32 world coordinates: the error scales with their magnitude times the zoom.
            let tol = 1e-5 * (c.x.abs() + c.y.abs() + 2e4) * c.zoom;
            prop_assert!((back.x - sx).abs() < tol && (back.y - sy).abs() < tol, "{back:?}");
        }

        /// The view rect's corners land on the clip-space corners (y up).
        #[test]
        fn view_proj_maps_the_view_rect_to_clip_space(c in camera()) {
            let m = c.view_proj();
            let v = c.view_rect();
            let clip = |x: f32, y: f32| (m[0][0] * x + m[3][0], m[1][1] * y + m[3][1]);
            let (x0, y0) = clip(v.x, v.y);
            let (x1, y1) = clip(v.x + v.w, v.y + v.h);
            let tol = 1e-2;
            prop_assert!((x0 + 1.0).abs() < tol && (y0 - 1.0).abs() < tol, "top-left {x0} {y0}");
            prop_assert!((x1 - 1.0).abs() < tol && (y1 + 1.0).abs() < tol, "bottom-right {x1} {y1}");
        }

        #[test]
        fn zoom_is_clamped(c in camera(), f in 0.001f32..1000.0) {
            let mut c = c;
            c.zoom_at(Point { x: 0.0, y: 0.0 }, f);
            prop_assert!((MIN_ZOOM..=MAX_ZOOM).contains(&c.zoom));
        }
    }
}
