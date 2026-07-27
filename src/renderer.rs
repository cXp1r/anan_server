use std::{io::Cursor, sync::Arc};

use freetype::{Bitmap, Face, Library, bitmap::PixelMode, face::LoadFlag};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage, imageops};

use crate::{AppError, assets::AppState};

const WIDTH: u32 = 700;
const CENTER: (i32, i32) = (1201, 1086);
pub(crate) const SMALL_SIZE: u32 = 1300;
pub(crate) const DEFAULT_FONT_PIXEL_HEIGHT: u8 = 80;
pub(crate) const DEFAULT_COLOR: Rgba<u8> = Rgba([0, 0, 0, 255]);
pub(crate) const HIGHLIGHT_COLOR: Rgba<u8> = Rgba([164, 159, 241, 255]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageSize {
    Smaller,
    Original,
}

impl ImageSize {
    pub(crate) fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        match value.unwrap_or("smaller") {
            "smaller" => Ok(Self::Smaller),
            "original" => Ok(Self::Original),
            _ => Err("isize must be smaller or original"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TextSegment {
    pub(crate) text: String,
    pub(crate) color: Rgba<u8>,
}

pub(crate) fn font_size(value: Option<u8>) -> Result<u8, &'static str> {
    match value.unwrap_or(DEFAULT_FONT_PIXEL_HEIGHT) {
        0 => Err("fsize must be greater than zero"),
        value => Ok(value),
    }
}

pub(crate) fn render_image(
    word: &str,
    category: &str,
    size: ImageSize,
    font_size: u8,
    state: &AppState,
) -> Result<Vec<u8>, AppError> {
    let mut image = state.random_source_image(category)?;
    let library = Library::init()?;
    let face = library.new_memory_face2(state.font_data.clone(), 0)?;
    face.set_pixel_sizes(0, font_size as u32)?;
    draw_word(&mut image, word, font_size, &face)?;

    let rendered = match size {
        ImageSize::Smaller => {
            if image.width() < SMALL_SIZE || image.height() < SMALL_SIZE {
                return Err("source image is smaller than the requested crop".into());
            }
            let left = (image.width() - SMALL_SIZE) / 2;
            imageops::crop_imm(&image, left, 0, SMALL_SIZE, SMALL_SIZE).to_image()
        }
        ImageSize::Original => image,
    };

    Ok(encode_png(rendered)?)
}

fn draw_word(
    image: &mut RgbaImage,
    word: &str,
    font_size: u8,
    face: &Face<Arc<[u8]>>,
) -> Result<(), AppError> {
    let lines = wrap_text(word, characters_per_line(font_size));
    let longest_width = lines
        .iter()
        .map(|line| line_width(face, line))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .max()
        .unwrap_or(0);
    let metrics = face.size_metrics().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "font has no size metrics")
    })?;
    let line_height = (metrics.height >> 6) as i32 + 4;
    let text_height = line_height * lines.len() as i32;
    let first_baseline = CENTER.1 - text_height / 2 + (metrics.ascender >> 6) as i32;

    let mut closing = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let width = line_width(face, line)?;
        let x = CENTER.0 - longest_width / 2 + (longest_width - width) / 2;
        let baseline = first_baseline + index as i32 * line_height;
        let mut advance = 0;
        for segment in color_segments_with_closing(line, &mut closing) {
            advance += draw_text_segment(
                image,
                face,
                &segment.text,
                x + advance,
                baseline,
                segment.color,
            )?;
        }
    }

    Ok(())
}

fn line_width(face: &Face<Arc<[u8]>>, text: &str) -> freetype::FtResult<i32> {
    let mut width = 0;
    for character in text.chars() {
        face.load_char(character as usize, LoadFlag::DEFAULT)?;
        width += (face.glyph().advance().x >> 6) as i32;
    }

    Ok(width)
}

fn draw_text_segment(
    image: &mut RgbaImage,
    face: &Face<Arc<[u8]>>,
    text: &str,
    x: i32,
    baseline: i32,
    color: Rgba<u8>,
) -> Result<i32, AppError> {
    let mut advance = 0;
    for character in text.chars() {
        face.load_char(character as usize, LoadFlag::RENDER)?;
        let glyph = face.glyph();
        draw_bitmap(
            image,
            glyph.bitmap(),
            x + advance + glyph.bitmap_left(),
            baseline - glyph.bitmap_top(),
            color,
        )?;
        advance += (glyph.advance().x >> 6) as i32;
    }

    Ok(advance)
}

fn draw_bitmap(
    image: &mut RgbaImage,
    bitmap: Bitmap,
    x: i32,
    y: i32,
    color: Rgba<u8>,
) -> Result<(), AppError> {
    if bitmap.pixel_mode()? != PixelMode::Gray {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "only grayscale FreeType glyphs are supported",
        )
        .into());
    }

    let width = bitmap.width();
    let rows = bitmap.rows();
    let pitch = bitmap.pitch();
    let buffer = bitmap.buffer();

    for row in 0..rows {
        let source_row = if pitch >= 0 { row } else { rows - 1 - row };
        for column in 0..width {
            let destination_x = x + column;
            let destination_y = y + row;
            if destination_x < 0
                || destination_y < 0
                || destination_x >= image.width() as i32
                || destination_y >= image.height() as i32
            {
                continue;
            }

            let coverage = buffer[(source_row * pitch.abs() + column) as usize] as u16;
            let pixel = image.get_pixel_mut(destination_x as u32, destination_y as u32);
            for channel in 0..3 {
                pixel[channel] = ((color[channel] as u16 * coverage
                    + pixel[channel] as u16 * (255 - coverage)
                    + 127)
                    / 255) as u8;
            }
            pixel[3] = 255;
        }
    }

    Ok(())
}

pub(crate) fn characters_per_line(font_size: u8) -> usize {
    (WIDTH / font_size as u32) as usize
}

pub(crate) fn wrap_text(text: &str, characters_per_line: usize) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();

    for line in normalized.split('\n') {
        let mut current = String::new();
        for character in line.chars() {
            current.push(character);
            if current.chars().count() == characters_per_line {
                lines.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() || line.is_empty() {
            lines.push(current);
        }
    }

    lines
}

pub(crate) fn color_segments(text: &str) -> Vec<TextSegment> {
    let mut closing = Vec::new();
    color_segments_with_closing(text, &mut closing)
}

pub(crate) fn color_segments_with_closing(text: &str, closing: &mut Vec<char>) -> Vec<TextSegment> {
    let mut segments = Vec::new();

    for character in text.chars() {
        let color = match character {
            '【' => {
                closing.push('】');
                HIGHLIGHT_COLOR
            }
            '[' => {
                closing.push(']');
                HIGHLIGHT_COLOR
            }
            _ if closing
                .last()
                .is_some_and(|expected| *expected == character) =>
            {
                closing.pop();
                HIGHLIGHT_COLOR
            }
            _ if !closing.is_empty() => HIGHLIGHT_COLOR,
            _ => DEFAULT_COLOR,
        };

        if let Some(segment) = segments
            .last_mut()
            .filter(|segment: &&mut TextSegment| segment.color == color)
        {
            segment.text.push(character);
        } else {
            segments.push(TextSegment {
                text: character.to_string(),
                color,
            });
        }
    }

    segments
}

fn encode_png(image: RgbaImage) -> Result<Vec<u8>, image::ImageError> {
    let mut output = Vec::new();
    DynamicImage::ImageRgba8(image).write_to(&mut Cursor::new(&mut output), ImageFormat::Png)?;
    Ok(output)
}
