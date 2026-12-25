//! Pictures, icons and animations.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    rc::Rc,
    time::Duration,
};

use image::{AnimationDecoder, ImageFormat, ImageReader, codecs::{gif::GifDecoder, ico::IcoDecoder}};
use windows::Win32::{
    Graphics::{
        Direct2D::{
            Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
            D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1, ID2D1DeviceContext,
        },
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject},
    },
    UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO},
};

use crate::error::{Error, Result};

pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Blue, green, red and alpha, with the alpha already applied to the colours
    pub pixels: Vec<u8>,
    pub delay: Duration,
}

pub struct Picture {
    /// Sizes of an icon, frames of an animation, or just one
    pub frames: Vec<Frame>,
    pub animated: bool,
    /// Pixels per inch, which decide how large the picture is by default
    pub dpi: (f32, f32),
    /// Bitmaps per graphics device and frame
    bitmaps: RefCell<HashMap<(u32, usize), ID2D1Bitmap1>>,
}

pub type Image = Rc<Picture>;

fn frame(image: image::RgbaImage, delay: Duration) -> Frame {
    let (width, height) = image.dimensions();
    let mut pixels = image.into_raw();
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        let premultiply = |v: u8| ((u32::from(v) * alpha + 127) / 255) as u8;
        let [r, g, b, _] = [pixel[0], pixel[1], pixel[2], pixel[3]];
        pixel[0] = premultiply(b);
        pixel[1] = premultiply(g);
        pixel[2] = premultiply(r);
    }
    Frame { width, height, pixels, delay }
}

fn error(e: impl std::error::Error) -> Error {
    Error::other(e.to_string())
}

impl Picture {
    fn new(frames: Vec<Frame>, animated: bool, dpi: (f32, f32)) -> Image {
        Rc::new(Self { frames, animated, dpi, bitmaps: RefCell::default() })
    }

    pub fn load(data: &[u8]) -> Result<Image> {
        let reader = ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().map_err(error)?;
        if reader.format() == Some(ImageFormat::Ico) {
            return Self::load_icon(data);
        }

        let image = reader.decode().map_err(error)?;
        Ok(Self::new(vec![frame(image.into_rgba8(), Duration::ZERO)], false, dpi(data)))
    }

    pub fn load_file(path: &Path) -> Result<Image> {
        Self::load(&std::fs::read(path)?)
    }

    /// Every frame of a GIF
    pub fn load_animation(data: &[u8]) -> Result<Image> {
        let decoder = GifDecoder::new(std::io::Cursor::new(data)).map_err(error)?;
        let mut frames = Vec::new();
        for decoded in decoder.into_frames() {
            let decoded = decoded.map_err(error)?;
            let mut delay = Duration::from(decoded.delay());
            if delay.is_zero() {
                delay = Duration::from_millis(100);
            }
            frames.push(frame(decoded.into_buffer(), delay));
        }
        if frames.is_empty() {
            return Err(Error::other("The image has no frames."));
        }
        Ok(Self::new(frames, true, (96.0, 96.0)))
    }

    /// Every size in an icon
    fn load_icon(data: &[u8]) -> Result<Image> {
        let count = usize::from(u16::from_le_bytes([
            *data.get(4).ok_or_else(|| Error::other("The icon is empty."))?,
            *data.get(5).ok_or_else(|| Error::other("The icon is empty."))?,
        ]));

        let mut frames = Vec::new();
        for i in 0..count {
            let Some(entry) = data.get(6 + i * 16..22 + i * 16) else {
                break;
            };
            let length = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            let Some(content) = offset.checked_add(length).and_then(|end| data.get(offset..end)) else {
                continue;
            };

            // an icon with only this picture
            let mut single = vec![0, 0, 1, 0, 1, 0];
            single.extend_from_slice(&entry[..12]);
            single.extend_from_slice(&22u32.to_le_bytes());
            single.extend_from_slice(content);

            let decoded = IcoDecoder::new(std::io::Cursor::new(&single)).and_then(image::DynamicImage::from_decoder);
            if let Ok(image) = decoded {
                frames.push(frame(image.into_rgba8(), Duration::ZERO));
            }
        }

        if frames.is_empty() {
            return Err(Error::other("The icon contains no usable image."));
        }
        frames.sort_by_key(|f| f.width);
        Ok(Self::new(frames, false, (96.0, 96.0)))
    }

    /// The size it has if nothing else decides that
    pub fn natural_size(&self) -> super::geometry::Size {
        let frame = &self.frames[self.largest()];
        super::geometry::size(frame.width as f32 * 96.0 / self.dpi.0, frame.height as f32 * 96.0 / self.dpi.1)
    }

    fn largest(&self) -> usize {
        if self.animated { 0 } else { self.frames.len() - 1 }
    }

    /// The best size of an icon to be drawn with this many pixels
    pub fn best_frame(&self, width: f32) -> usize {
        if self.animated {
            return 0;
        }
        self.frames.iter().position(|f| f.width as f32 >= width - 0.5).unwrap_or(self.frames.len() - 1)
    }

    pub fn bitmap(&self, context: &ID2D1DeviceContext, device: u32, index: usize) -> Option<ID2D1Bitmap1> {
        let mut bitmaps = self.bitmaps.borrow_mut();
        if let Some(bitmap) = bitmaps.get(&(device, index)) {
            return Some(bitmap.clone());
        }

        let frame = &self.frames[index];
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            ..Default::default()
        };
        let bitmap = unsafe {
            context
                .CreateBitmap(
                    D2D_SIZE_U { width: frame.width, height: frame.height },
                    Some(frame.pixels.as_ptr().cast()),
                    frame.width * 4,
                    &properties,
                )
                .ok()?
        };
        // bitmaps of devices that are gone would never be used again
        bitmaps.retain(|(d, _), _| *d == device);
        bitmaps.insert((device, index), bitmap.clone());
        Some(bitmap)
    }

    /// An icon for windows and the tray. It lives as long as the process.
    pub fn to_icon(&self, size: u32) -> Option<HICON> {
        let source = &self.frames[self.best_frame(size as f32)];
        let straight: Vec<u8> = source
            .pixels
            .chunks_exact(4)
            .flat_map(|p| {
                let alpha = u32::from(p[3]);
                let undo = |v: u8| if alpha == 0 { 0 } else { (u32::from(v) * 255 / alpha).min(255) as u8 };
                [undo(p[2]), undo(p[1]), undo(p[0]), p[3]]
            })
            .collect();
        let mut image = image::RgbaImage::from_raw(source.width, source.height, straight)?;
        if source.width != size || source.height != size {
            image = image::imageops::resize(&image, size, size, image::imageops::FilterType::Lanczos3);
        }

        unsafe {
            let header = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size as i32,
                    biHeight: -(size as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let colour = CreateDIBSection(None, &header, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let target = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (size * size * 4) as usize);
            for (to, from) in target.chunks_exact_mut(4).zip(image.pixels()) {
                to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
            }

            let mask = CreateBitmap(size as i32, size as i32, 1, 1, None);
            let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colour };
            let icon = CreateIconIndirect(&info).ok();
            let _ = DeleteObject(colour.into());
            let _ = DeleteObject(mask.into());
            icon
        }
    }
}

/// The resolution stored in PNG, JPEG and BMP files
fn dpi(data: &[u8]) -> (f32, f32) {
    let found = if data.starts_with(b"\x89PNG") {
        png_dpi(data)
    } else if data.starts_with(&[0xFF, 0xD8]) {
        jpeg_dpi(data)
    } else if data.starts_with(b"BM") && data.len() >= 46 {
        let per_metre = |at: usize| i32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as f32 * 0.0254;
        Some((per_metre(38), per_metre(42)))
    } else {
        None
    };
    found.filter(|(x, y)| *x > 1.0 && *y > 1.0).unwrap_or((96.0, 96.0))
}

fn png_dpi(data: &[u8]) -> Option<(f32, f32)> {
    let mut at = 8;
    loop {
        let length = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind = data.get(at + 4..at + 8)?;
        if kind == b"pHYs" {
            let content = data.get(at + 8..at + 17)?;
            let value = |i: usize| u32::from_be_bytes(content[i..i + 4].try_into().unwrap()) as f32 * 0.0254;
            return (content[8] == 1).then(|| (value(0), value(4)));
        }
        if kind == b"IDAT" {
            return None;
        }
        at = at.checked_add(length)?.checked_add(12)?;
    }
}

fn jpeg_dpi(data: &[u8]) -> Option<(f32, f32)> {
    let header = data.get(2..18)?;
    if header[..2] != [0xFF, 0xE0] || &header[4..9] != b"JFIF\0" {
        return None;
    }
    let value = |i: usize| f32::from(u16::from_be_bytes([header[i], header[i + 1]]));
    match header[11] {
        1 => Some((value(12), value(14))),
        2 => Some((value(12) * 2.54, value(14) * 2.54)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets;

    #[test]
    fn built_in_pictures_load() {
        for (name, data) in assets::ICONS {
            let icon = Picture::load(data).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(icon.frames.iter().any(|f| f.width >= 32), "{name}");
        }
        for data in [
            assets::BYFRON_LOGO_DARK,
            assets::BYFRON_LOGO_LIGHT,
            assets::MATT,
            assets::CANCEL_BUTTON,
            assets::CANCEL_BUTTON_HOVER,
            assets::DARK_CANCEL_BUTTON,
            assets::DARK_CANCEL_BUTTON_HOVER,
            assets::MESSAGE_BOX_ERROR,
            assets::MESSAGE_BOX_INFORMATION,
            assets::MESSAGE_BOX_QUESTION,
            assets::MESSAGE_BOX_WARNING,
            assets::ROBLOX_PLAYER,
            assets::ROBLOX_STUDIO,
        ] {
            assert!(Picture::load(data).is_ok());
        }
        assert!(Picture::load(b"not a picture").is_err());
        assert!(Picture::load(&[]).is_err());
    }

    #[test]
    fn colours_are_premultiplied() {
        let image = image::RgbaImage::from_raw(1, 1, vec![255, 100, 0, 128]).unwrap();
        assert_eq!(frame(image, Duration::ZERO).pixels, [0, 50, 128, 128]);
    }
}
