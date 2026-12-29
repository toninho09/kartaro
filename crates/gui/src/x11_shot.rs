//! A PNG of the window on Linux (T-18). GPUI 0.3 cannot save an image there, so the X server gives the
//! pixels. A Wayland compositor does not permit this: the board must use X11 (`make shot` does it).
//! Doc: docs/gui/system/platforms.md

use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder};

pub fn save(window: &Window, path: &Path) -> Result<()> {
    // `Window` has a method of GPUI with the same name.
    let id = match HasWindowHandle::window_handle(window)?.as_raw() {
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => bail!("a screenshot needs X11; start with `env -u WAYLAND_DISPLAY` (make shot)"),
    };
    let (x, _) = x11rb::connect(None).context("cannot connect to the X server")?;
    let size = x.get_geometry(id)?.reply()?;
    let image = x.get_image(ImageFormat::Z_PIXMAP, id, 0, 0, size.width, size.height, u32::MAX)?.reply()?;
    let (width, height) = (u32::from(size.width), u32::from(size.height));
    let little = x.setup().image_byte_order == ImageOrder::LSB_FIRST;
    ensure!(little && image.data.len() == (width * height * 4) as usize, "the X server gave an unknown image format");
    // The X server gives blue, green, red and an unused byte.
    let pixels = image.data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let image: image::RgbImage = image::ImageBuffer::from_raw(width, height, pixels).context("no image")?;
    Ok(image.save(path)?)
}
