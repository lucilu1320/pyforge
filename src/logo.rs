//! The app icon, drawn inside the window: beside the name on the start screen
//! and in the title bar on macOS.

use egui::{
    Color32, ColorImage, Context, IconData, Painter, Rect, TextureFilter, TextureHandle,
    TextureOptions, pos2, vec2,
};

/// Side of the square icon image, in pixels.
const SIZE: f32 = 256.0;

/// The rounded tile inside the image starts this far in from every edge. The
/// rest is transparent room for its shadow. A test checks this against the
/// file, because `scripts/icon.py` can redraw the icon.
const INSET: f32 = 25.0;

pub struct Logo {
    texture: TextureHandle,
}

impl Logo {
    pub fn new(ctx: &Context, icon: &IconData) -> Self {
        let image = ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        // The icon is drawn far smaller than the file. Mipmaps keep it smooth
        // at those sizes instead of sparkling.
        let options = TextureOptions {
            mipmap_mode: Some(TextureFilter::Linear),
            ..TextureOptions::LINEAR
        };
        Self {
            texture: ctx.load_texture("logo", image, options),
        }
    }

    /// Draws the icon so that its tile covers `tile`. The shadow falls outside.
    pub fn paint(&self, painter: &Painter, tile: Rect, opacity: f32) {
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(
            self.texture.id(),
            image_rect(tile),
            whole,
            Color32::WHITE.gamma_multiply(opacity),
        );
    }
}

/// Where the whole image goes so that the tile inside it covers `tile`.
fn image_rect(tile: Rect) -> Rect {
    let scale = tile.width() / (SIZE - 2.0 * INSET);
    Rect::from_min_size(
        tile.min - vec2(INSET, INSET) * scale,
        vec2(SIZE, SIZE) * scale,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box around the fully opaque pixels: (left, top, right, bottom).
    fn opaque_box(icon: &IconData) -> (u32, u32, u32, u32) {
        let (mut l, mut t, mut r, mut b) = (u32::MAX, u32::MAX, 0, 0);
        for (i, px) in icon.rgba.as_chunks::<4>().0.iter().enumerate() {
            if px[3] == 255 {
                let (x, y) = (i as u32 % icon.width, i as u32 / icon.width);
                (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
            }
        }
        (l, t, r, b)
    }

    #[test]
    fn the_inset_matches_the_icon_file() {
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png"))
            .expect("the bundled icon is a valid PNG");
        assert_eq!((icon.width as f32, icon.height as f32), (SIZE, SIZE));
        let far = (SIZE - INSET) as u32;
        assert_eq!(opaque_box(&icon), (INSET as u32, INSET as u32, far, far));
    }

    #[test]
    fn the_tile_lands_on_the_rect_asked_for() {
        let tile = Rect::from_min_size(pos2(100.0, 40.0), vec2(20.6, 20.6));

        let image = image_rect(tile);

        // In the file the tile runs from pixel 25 to pixel 231 of 256.
        let left_top = image.min + image.size() * (25.0 / 256.0);
        let right_bottom = image.min + image.size() * (231.0 / 256.0);
        assert!((left_top - tile.min).length() < 0.001, "{left_top:?}");
        assert!(
            (right_bottom - tile.max).length() < 0.001,
            "{right_bottom:?}"
        );
    }
}
