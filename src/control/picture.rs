//! A frame as the PNG a client is sent.

use cadence_scene::Image;
use cadence_wire::fault::Fault;
use cadence_wire::reply::{Screenshot, Size};
use cadence_wire::MAX_SCREENSHOT_BYTES;

/// A frame drawn in `points` as a screenshot, or why it cannot be sent: it is not a
/// picture a PNG can hold, or its PNG is larger than a reply carries.
pub fn screenshot(image: &Image, points: Size) -> Result<Screenshot, Fault> {
    let png = png(image).ok_or(Fault::Unencoded)?;
    if png.len() > MAX_SCREENSHOT_BYTES {
        let (bytes, limit) = (png.len(), MAX_SCREENSHOT_BYTES);
        return Err(Fault::ScreenshotTooLarge { bytes, limit });
    }
    Ok(Screenshot {
        width: image.width,
        height: image.height,
        points,
        png,
    })
}

/// An image as a PNG of eight bits to each of red, green, blue and alpha, compressed
/// quickly: a screenshot is made while a client waits.
fn png(image: &Image) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&image.rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    const POINTS: Size = Size {
        width: 2.0,
        height: 1.0,
    };

    #[test]
    fn a_frame_is_sent_as_a_png_of_its_pixels() {
        let rgba = vec![255, 0, 0, 255, 0, 0, 255, 128];
        let image = Image {
            width: 2,
            height: 1,
            rgba: rgba.clone(),
        };
        let Ok(screenshot) = screenshot(&image, POINTS) else {
            panic!("two pixels are a picture");
        };
        assert_eq!((screenshot.width, screenshot.height), (2, 1));
        let decoder = png::Decoder::new(std::io::Cursor::new(screenshot.png));
        let mut reader = decoder.read_info().expect("a PNG");
        let mut pixels = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let info = reader.next_frame(&mut pixels).expect("a frame");
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(pixels, rgba);
    }

    #[test]
    fn what_is_not_a_picture_is_not_sent() {
        let empty = Image {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        };
        assert_eq!(screenshot(&empty, POINTS), Err(Fault::Unencoded));
        let short = Image {
            width: 2,
            height: 2,
            rgba: vec![0; 4],
        };
        assert_eq!(screenshot(&short, POINTS), Err(Fault::Unencoded));
    }

    #[test]
    fn a_picture_larger_than_the_reply_cap_is_refused() {
        let (width, height) = (3000u32, 3000u32);
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        let mut state: u32 = 0x1234_5678;
        for chunk in rgba.as_chunks_mut::<4>().0 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *chunk = state.to_le_bytes();
        }
        let huge = Image {
            width,
            height,
            rgba,
        };
        assert!(matches!(
            screenshot(&huge, POINTS),
            Err(Fault::ScreenshotTooLarge {
                bytes,
                limit: MAX_SCREENSHOT_BYTES,
            }) if bytes > MAX_SCREENSHOT_BYTES
        ));
    }
}
