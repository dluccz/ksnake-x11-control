use image::ImageFormat;

pub const SITE_FAVICON_ICO: &[u8] = include_bytes!("../icons/site_favicon.ico");
pub const MOUSE_RENDER_PNG: &[u8] = include_bytes!("../../public/mouse.png");

pub struct DecodedIcon {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Decodes the official website favicon (`https://x1a11.yjx2012.com/favicon.ico`)
/// into RGBA pixels suitable for the Windows System Tray and Slint Window icon.
/// Falls back cleanly to `mouse.png` if ICO decoding ever fails.
pub fn load_app_icon_rgba() -> DecodedIcon {
    if let Ok(img) = image::load_from_memory_with_format(SITE_FAVICON_ICO, ImageFormat::Ico) {
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        if width > 0 && height > 0 {
            return DecodedIcon {
                rgba: rgba.into_raw(),
                width,
                height,
            };
        }
    }

    if let Ok(img) = image::load_from_memory_with_format(MOUSE_RENDER_PNG, ImageFormat::Png) {
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        if width > 0 && height > 0 {
            return DecodedIcon {
                rgba: rgba.into_raw(),
                width,
                height,
            };
        }
    }

    DecodedIcon {
        rgba: vec![34, 197, 94, 255],
        width: 1,
        height: 1,
    }
}

pub fn load_tray_icon() -> Option<tray_icon::Icon> {
    let icon = load_app_icon_rgba();
    tray_icon::Icon::from_rgba(icon.rgba, icon.width, icon.height).ok()
}

pub fn load_slint_window_icon() -> slint::Image {
    let icon = load_app_icon_rgba();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &icon.rgba,
        icon.width,
        icon.height,
    );
    slint::Image::from_rgba8(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_site_favicon_decodes_valid_rgba() {
        let decoded = load_app_icon_rgba();
        let opaque = decoded.rgba.chunks_exact(4).filter(|p| p[3] > 16).count();
        println!(
            "SITE_FAVICON: {}x{} opaque_px={} total_px={}",
            decoded.width,
            decoded.height,
            opaque,
            decoded.width * decoded.height
        );
        assert!(decoded.width >= 16, "icon width was {}", decoded.width);
        assert!(decoded.height >= 16, "icon height was {}", decoded.height);
        assert_eq!(
            decoded.rgba.len(),
            (decoded.width * decoded.height * 4) as usize
        );
    }
}
