use tauri::image::Image;

/// The pictogram in white, drawn for the tray at 100, 125, 150 and 200 %.
const SIZES: [(f64, &[u8]); 4] = [
    (16.0, include_bytes!("../icons/tray/16.png")),
    (20.0, include_bytes!("../icons/tray/20.png")),
    (24.0, include_bytes!("../icons/tray/24.png")),
    (32.0, include_bytes!("../icons/tray/32.png")),
];

/// Returns the pictogram for a screen scale, in black if the taskbar is light.
pub fn tray_icon(scale: f64, is_taskbar_light: bool) -> tauri::Result<Image<'static>> {
    let [.., (_, largest)] = SIZES;
    let fitting = SIZES.iter().find(|(size, _)| *size >= 16.0 * scale);
    let image = Image::from_bytes(fitting.map_or(largest, |(_, bytes)| bytes))?;
    let mut pixels = image.rgba().to_vec();
    if is_taskbar_light {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[..3].fill(0);
        }
    }
    Ok(Image::new_owned(pixels, image.width(), image.height()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::tray_icon;

    #[test]
    fn the_pictogram_fits_the_scale_and_contrasts_with_the_taskbar() {
        for (scale, size) in [(1.0, 16), (1.25, 20), (1.5, 24), (1.75, 32), (3.0, 32)] {
            for (is_light, color) in [(false, 255), (true, 0)] {
                let icon = tray_icon(scale, is_light).unwrap();
                assert_eq!((icon.width(), icon.height()), (size, size));
                let solid = icon
                    .rgba()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|pixel| pixel[3] == 255);
                assert!(solid.clone().count() > 0);
                assert!(solid.flat_map(|pixel| &pixel[..3]).all(|&c| c == color));
            }
        }
    }
}
