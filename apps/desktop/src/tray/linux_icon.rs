//! Tray icon pixmaps for the StatusNotifierItem: the embedded PNGs as `ARGB32` in network byte
//! order (the format of the `IconPixmap` property). The host picks the size it needs. Pure, so
//! the tests run on every host.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// One size of the icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixmap {
    pub width: i32,
    pub height: i32,
    /// `A, R, G, B` per pixel, row by row.
    pub argb: Vec<u8>,
}

/// Straight-alpha `RGBA` bytes to `ARGB` bytes (a trailing partial pixel is dropped).
pub fn argb_from_rgba(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|p| [p[3], p[0], p[1], p[2]])
        .collect()
}

/// Decodes `png` into a pixmap; `None` if it is not a PNG, or empty.
pub fn pixmap(png: &[u8]) -> Option<Pixmap> {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    Some(Pixmap {
        width: i32::try_from(width).ok()?,
        height: i32::try_from(height).ok()?,
        argb: argb_from_rgba(image.as_raw()),
    })
}

/// All sizes that decode, in the order given; broken entries are skipped (an icon-less tray
/// entry beats none).
pub fn pixmaps(pngs: &[(u32, &[u8])]) -> Vec<Pixmap> {
    pngs.iter()
        .filter_map(|(px, png)| {
            let pixmap = pixmap(png);
            if pixmap.is_none() {
                log::warn!("Tray-Icon {px} px nicht lesbar");
            }
            pixmap
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::TRAY_ICON_PNGS;

    #[test]
    fn rgba_becomes_argb_in_network_byte_order() {
        assert_eq!(
            argb_from_rgba(&[1, 2, 3, 4, 10, 20, 30, 40]),
            [4, 1, 2, 3, 40, 10, 20, 30]
        );
        assert_eq!(argb_from_rgba(&[]), Vec::<u8>::new());
        assert_eq!(
            argb_from_rgba(&[1, 2, 3]),
            Vec::<u8>::new(),
            "partial pixel"
        );
    }

    #[test]
    fn every_shipped_size_becomes_a_square_pixmap_of_that_size() {
        let all = pixmaps(&TRAY_ICON_PNGS);
        assert_eq!(all.len(), TRAY_ICON_PNGS.len());
        for (pixmap, (px, _)) in all.iter().zip(TRAY_ICON_PNGS) {
            assert_eq!((pixmap.width, pixmap.height), (px as i32, px as i32));
            assert_eq!(pixmap.argb.len(), (px * px * 4) as usize);
        }
    }

    #[test]
    fn the_icon_is_not_blank() {
        let pixmap = pixmap(TRAY_ICON_PNGS[3].1).unwrap();
        assert!(
            pixmap.argb.chunks_exact(4).any(|p| p[0] == 255),
            "has opaque pixels"
        );
    }

    #[test]
    fn broken_png_data_is_skipped_not_fatal() {
        assert_eq!(pixmap(b"not a png"), None);
        assert_eq!(pixmap(&[]), None);
        let mixed: [(u32, &[u8]); 2] = [(16, b"junk"), TRAY_ICON_PNGS[0]];
        assert_eq!(pixmaps(&mixed).len(), 1);
    }
}
