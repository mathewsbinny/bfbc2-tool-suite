//! The NavKit diagnostics' pictures (round PX1): a raster canvas in world coordinates written as an RGBA PNG, in place
//! of the Python tools' matplotlib figures - the same colours and marks, without axes, titles or legends (each tool's
//! help names what the colours mean). A deliberate difference from the Python: the numbers the tools print and the
//! files they write besides the pictures are the Python's exactly.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::indexing_slicing,
    reason = "pixel coordinates: clipped to the canvas before indexing"
)]

use crate::pyproc::{Fail, PyErr, PyResult};

/// An RGB colour.
pub type Rgb = [u8; 3];

/// `#rrggbb` as an [`Rgb`] (black for anything else).
#[must_use]
pub fn hex(s: &str) -> Rgb {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// A picture of `w` x `h` pixels; (0, 0) is the top left.
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    px: Vec<u8>,
    /// World window (x0, z0, x1, z1) of [`Canvas::world`]: x right, z up.
    view: [f64; 4],
}

impl Canvas {
    /// A canvas filled with `bg`.
    #[must_use]
    pub fn new(w: usize, h: usize, bg: Rgb) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        let mut px = Vec::with_capacity(w * h * 4);
        for _ in 0..w * h {
            px.extend_from_slice(&[bg[0], bg[1], bg[2], 255]);
        }
        Canvas {
            w,
            h,
            px,
            view: [0.0, 0.0, w as f64, h as f64],
        }
    }

    /// A canvas showing the world window (x0, z0, x1, z1), its longer side `size` pixels.
    #[must_use]
    pub fn world(view: [f64; 4], size: usize, bg: Rgb) -> Self {
        let (dx, dz) = ((view[2] - view[0]).max(1e-9), (view[3] - view[1]).max(1e-9));
        let s = size as f64 / dx.max(dz);
        let mut c = Canvas::new((dx * s).round() as usize, (dz * s).round() as usize, bg);
        c.view = view;
        c
    }

    /// The pixel of world (x, z), unclipped.
    #[must_use]
    pub fn at(&self, x: f64, z: f64) -> (i64, i64) {
        let v = self.view;
        let u = (x - v[0]) / (v[2] - v[0]) * self.w as f64;
        let t = (v[3] - z) / (v[3] - v[1]) * self.h as f64;
        (u.floor() as i64, t.floor() as i64)
    }

    /// Pixels per world unit.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.w as f64 / (self.view[2] - self.view[0])
    }

    /// One pixel (outside the canvas: nothing).
    pub fn set(&mut self, x: usize, y: usize, c: Rgb) {
        if x < self.w && y < self.h {
            let o = (y * self.w + x) * 4;
            self.px[o..o + 3].copy_from_slice(&c);
        }
    }

    fn seti(&mut self, x: i64, y: i64, c: Rgb) {
        if x >= 0 && y >= 0 {
            self.set(x as usize, y as usize, c);
        }
    }

    /// A filled square of side `r * 2 + 1` pixels around a pixel.
    pub fn square(&mut self, x: i64, y: i64, r: i64, c: Rgb) {
        for dy in -r..=r {
            for dx in -r..=r {
                self.seti(x + dx, y + dy, c);
            }
        }
    }

    /// A filled square at world (x, z) covering `side` world units.
    pub fn cell(&mut self, x: f64, z: f64, side: f64, c: Rgb) {
        let (a, b) = self.at(x - side / 2.0, z + side / 2.0);
        let (e, f) = self.at(x + side / 2.0, z - side / 2.0);
        for y in b..=f.max(b) {
            for xx in a..=e.max(a) {
                self.seti(xx, y, c);
            }
        }
    }

    /// A ring of radius `r` pixels around a pixel.
    pub fn ring(&mut self, x: i64, y: i64, r: i64, c: Rgb) {
        let r = r.max(1);
        for dy in -r..=r {
            for dx in -r..=r {
                let d = dx * dx + dy * dy;
                if d <= r * r && d > (r - 1) * (r - 1) {
                    self.seti(x + dx, y + dy, c);
                }
            }
        }
    }

    /// A cross (`x`) or plus (`+`) of arm `r` pixels.
    pub fn mark(&mut self, x: i64, y: i64, r: i64, diagonal: bool, c: Rgb) {
        for d in -r..=r {
            if diagonal {
                self.seti(x + d, y + d, c);
                self.seti(x + d, y - d, c);
            } else {
                self.seti(x + d, y, c);
                self.seti(x, y + d, c);
            }
        }
    }

    /// A line between two pixels.
    pub fn line(&mut self, (x0, y0): (i64, i64), (x1, y1): (i64, i64), c: Rgb) {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for k in 0..=n {
            let t = k as f64 / n as f64;
            let x = x0 as f64 + (x1 - x0) as f64 * t;
            let y = y0 as f64 + (y1 - y0) as f64 * t;
            self.seti(x.round() as i64, y.round() as i64, c);
        }
    }

    /// The picture as a PNG file.
    ///
    /// # Errors
    /// The file could not be written (Python's `OSError`).
    pub fn save(&self, path: &str) -> PyResult<()> {
        let img = bc2_menu::pil::Rgba {
            w: self.w,
            h: self.h,
            px: self.px.clone(),
        };
        bc2_menu::pil::png_write(path, &img).map_err(|e| Fail::Err(PyErr::new("OSError", e.to_string())))
    }
}
