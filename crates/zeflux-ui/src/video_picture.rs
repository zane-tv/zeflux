//! Paints video frames with rounded corners, wherever their pixels are.

use gpui::{Bounds, Pixels, Window};
use std::rc::Rc;
use std::sync::Arc;
use zeflux_gpu::paint_shader_image;
use zeflux_media::{VideoFrame, VideoPicture};

/// The video frame a window shows, with whatever that window uploaded to paint it.
pub struct ShownFrame {
    frame: Arc<VideoFrame>,
    #[cfg(target_os = "macos")]
    corners: std::cell::RefCell<Option<surface::CornerTile>>,
}

impl ShownFrame {
    pub fn size(&self) -> (f32, f32) {
        (self.frame.width as f32, self.frame.height as f32)
    }

    /// Paints the whole frame into `bounds`.
    pub fn paint(&self, window: &mut Window, bounds: Bounds<Pixels>, corner_radius: Pixels) {
        match &self.frame.picture {
            VideoPicture::Pixels(image) => {
                paint_shader_image(window, bounds, corner_radius, image);
            }
            #[cfg(target_os = "macos")]
            VideoPicture::Surface(picture) => {
                surface::paint(window, bounds, corner_radius, picture, &self.corners);
            }
        }
    }

    /// Frees what `window` uploaded for this frame.
    fn release(&self, window: &mut Window) {
        let uploaded = match &self.frame.picture {
            VideoPicture::Pixels(image) => Some(Arc::clone(image)),
            #[cfg(target_os = "macos")]
            VideoPicture::Surface(_) => self.corners.take().map(|tile| tile.image),
        };
        if let Some(image) = uploaded {
            let _ = window.drop_image(image);
        }
    }
}

/// Puts `next` into `slot` and frees what `window` uploaded for the frame that was there.
pub fn replace_shown_frame(
    window: &mut Window,
    slot: &mut Option<Rc<ShownFrame>>,
    next: Option<Arc<VideoFrame>>,
) {
    let next = next.map(|frame| {
        Rc::new(ShownFrame {
            frame,
            #[cfg(target_os = "macos")]
            corners: Default::default(),
        })
    });
    if let Some(previous) = std::mem::replace(slot, next) {
        previous.release(window);
    }
}

/// GPUI paints a picture straight from the GPU, but it cannot round its corners. So it paints all but
/// the four corners, and an image of these, which it can round, fills the gaps.
#[cfg(target_os = "macos")]
mod surface {
    use gpui::{point, px, Bounds, ContentMask, Corners, Pixels, RenderImage, Window};
    use image::{Frame, RgbaImage};
    use smallvec::smallvec;
    use std::cell::RefCell;
    use std::sync::Arc;
    use zeflux_media::media_engine::VideoSurface;

    /// The four corners of a picture as they look on screen, pushed together into one square.
    pub struct CornerTile {
        shape: Shape,
        pub image: Arc<RenderImage>,
    }

    /// The size of a picture on screen and the radius of its corners, in device pixels.
    #[derive(Clone, Copy, PartialEq)]
    struct Shape {
        width: u32,
        height: u32,
        radius: u32,
    }

    impl Shape {
        /// Where column or row `at` of the tile lies in the picture, from 0 to 1.
        fn place(&self, at: u32, length: u32) -> f32 {
            let at = if at < self.radius { at } else { length - 2 * self.radius + at };
            (at as f32 + 0.5) / length as f32
        }

        fn cut(&self, picture: &VideoSurface) -> Option<CornerTile> {
            let side = 2 * self.radius;
            let [columns, rows] = [self.width, self.height]
                .map(|length| (0..side).map(|at| self.place(at, length)).collect::<Vec<_>>());
            let bgra = picture.read(|bytes| bytes.bgra(&columns, &rows))?;
            let frame = Frame::new(RgbaImage::from_raw(side, side, bgra)?);
            Some(CornerTile { shape: *self, image: Arc::new(RenderImage::new(smallvec![frame])) })
        }
    }

    pub fn paint(
        window: &mut Window,
        bounds: Bounds<Pixels>,
        corner_radius: Pixels,
        picture: &VideoSurface,
        corners: &RefCell<Option<CornerTile>>,
    ) {
        // Whole device pixels, so that the pieces meet exactly.
        let scale = window.scale_factor();
        let snap = |v: Pixels| (f32::from(v) * scale).round();
        let area = |x0: f32, y0: f32, x1: f32, y1: f32| {
            let corner = |x: f32, y: f32| point(px(x / scale), px(y / scale));
            Bounds::from_corners(corner(x0, y0), corner(x1, y1))
        };
        let (left, top) = (snap(bounds.left()), snap(bounds.top()));
        let (right, bottom) = (snap(bounds.right()), snap(bounds.bottom()));
        let (width, height) = (right - left, bottom - top);
        if width < 1.0 || height < 1.0 {
            return;
        }
        let whole = area(left, top, right, bottom);
        let r = snap(corner_radius).min((width.min(height) / 2.0).floor());
        if r < 1.0 {
            window.paint_surface(whole, picture.buffer());
            return;
        }

        for piece in [
            area(left + r, top, right - r, bottom),
            area(left, top + r, left + r, bottom - r),
            area(right - r, top + r, right, bottom - r),
        ] {
            window.with_content_mask(Some(ContentMask { bounds: piece }), |window| {
                window.paint_surface(whole, picture.buffer());
            });
        }

        let shape = Shape { width: width as u32, height: height as u32, radius: r as u32 };
        let mut corners = corners.borrow_mut();
        if corners.as_ref().is_none_or(|tile| tile.shape != shape) {
            let outdated = std::mem::replace(&mut *corners, shape.cut(picture));
            if let Some(tile) = outdated {
                let _ = window.drop_image(tile.image);
            }
        }
        let Some(tile) = corners.as_ref() else {
            return;
        };
        for (x, tile_x) in [(left, left), (right - r, right - 2.0 * r)] {
            for (y, tile_y) in [(top, top), (bottom - r, bottom - 2.0 * r)] {
                let bounds = area(x, y, x + r, y + r);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    let _ = window.paint_image(
                        area(tile_x, tile_y, tile_x + 2.0 * r, tile_y + 2.0 * r),
                        Corners::all(px(r / scale)),
                        Arc::clone(&tile.image),
                        0,
                        false,
                    );
                });
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_tile_shows_the_outermost_pixels_of_every_side() {
            let shape = Shape { width: 1000, height: 500, radius: 32 };
            let columns: Vec<f32> = (0..64).map(|x| shape.place(x, 1000) * 1000.0).collect();
            assert_eq!(columns[0], 0.5);
            assert_eq!(columns[31], 31.5);
            assert_eq!(columns[32], 968.5);
            assert_eq!(columns[63], 999.5);
        }
    }
}
