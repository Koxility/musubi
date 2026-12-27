//! The Musubi logo. There is one source, `packaging/musubi.svg`, which the launcher entry
//! installs as well; the bar at the top, the About line and the window icon all draw it.

use std::sync::LazyLock;

use iced::Element;
use iced::widget::svg;
use iced::window;
use musubi_core::TrayIcon;
use resvg::{tiny_skia, usvg};

const SVG: &[u8] = include_bytes!("../../../packaging/musubi.svg");
/// Edge of the window icon in pixels, large enough for task switchers.
const ICON_SIZE: u32 = 256;

/// The logo as a square of `size` pixels.
pub fn mark<'a, M: 'a>(size: f32) -> Element<'a, M> {
    static HANDLE: LazyLock<svg::Handle> = LazyLock::new(|| svg::Handle::from_memory(SVG));
    svg(HANDLE.clone()).width(size).height(size).into()
}

/// Pictures of the logo being tied, the last one complete.
const FRAMES: usize = 40;

/// The logo while its two cords are pulled into the knot. `share` runs from 0 to 1.
pub fn tying<'a, M: 'a>(size: f32, share: f32) -> Element<'a, M> {
    static HANDLES: LazyLock<Vec<svg::Handle>> = LazyLock::new(|| {
        (0..FRAMES)
            .map(|frame| {
                let share = frame as f32 / (FRAMES - 1) as f32;
                svg::Handle::from_memory(tied(share).into_bytes())
            })
            .collect()
    });
    if share >= 1.0 {
        return mark(size);
    }
    let frame = (share.max(0.0) * (FRAMES - 1) as f32) as usize;
    svg(HANDLES[frame].clone()).width(size).height(size).into()
}

/// The logo with its cords drawn up to `share` of their length. The geometry is the one of
/// the logo file; the crossings close last.
fn tied(share: f32) -> String {
    // Length of a cord: the straight end and the full circle.
    const CORD: f32 = 176.0;
    let drawn = CORD * share;
    let crossings = f32::from(u8::from(share > 0.9));
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128"><rect width="128" height="128" rx="28" fill="#141414"/><rect x="1" y="1" width="126" height="126" rx="27" fill="none" stroke="#262626" stroke-width="2"/><g fill="none" stroke-width="12"><path stroke="#38c6d0" stroke-linecap="round" stroke-dasharray="{drawn} 400" d="M112 42H75A22 22 0 1 0 75 86A22 22 0 1 0 75 42"/><path stroke="#141414" stroke-width="17" opacity="{crossings}" d="M54.15 42.03A22 22 0 0 1 71.45 52.02"/><path stroke="#f25f7a" stroke-linecap="round" stroke-dasharray="{drawn} 400" d="M16 86H53A22 22 0 1 0 53 42A22 22 0 1 0 53 86"/><path stroke="#141414" stroke-width="17" opacity="{crossings}" d="M73.85 85.97A22 22 0 0 1 56.55 75.98"/><path stroke="#38c6d0" opacity="{crossings}" d="M75.0 86.0A22 22 0 0 1 55.95 75.0"/></g></svg>"##
    )
}

/// The logo as RGBA pixels with straight alpha.
fn rasterize(size: u32) -> Option<Vec<u8>> {
    let tree = usvg::Tree::from_data(SVG, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied colour, window icons expect straight alpha.
    Some(
        pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let colour = pixel.demultiply();
                [colour.red(), colour.green(), colour.blue(), colour.alpha()]
            })
            .collect(),
    )
}

/// The same picture for the tray.
pub fn tray_icon() -> Option<TrayIcon> {
    Some(TrayIcon {
        size: ICON_SIZE,
        rgba: rasterize(ICON_SIZE)?,
    })
}

/// The window icon. Without one the app starts all the same.
pub fn window_icon() -> Option<window::Icon> {
    window::icon::from_rgba(rasterize(ICON_SIZE)?, ICON_SIZE, ICON_SIZE).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stage_of_the_knot_is_a_valid_picture() {
        for share in [0.0, 0.3, 0.95, 1.0] {
            let tree = usvg::Tree::from_str(&tied(share), &usvg::Options::default())
                .expect("the generated SVG is valid");
            assert!(tree.root().has_children());
        }
    }

    #[test]
    fn logo_renders_to_an_opaque_centre_and_round_corners() {
        let pixels = rasterize(64).expect("the bundled logo is a valid SVG");
        assert_eq!(pixels.len(), 64 * 64 * 4);
        let alpha = |x: usize, y: usize| pixels[(y * 64 + x) * 4 + 3];
        assert_eq!(alpha(32, 32), 255);
        // The field has rounded corners, so the very corner stays transparent.
        assert_eq!(alpha(0, 0), 0);
    }
}
