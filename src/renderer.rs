use std::{io::Cursor, sync::Arc};

use freetype::{Bitmap, Face, Library, bitmap::PixelMode, face::LoadFlag};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage, imageops};

use crate::{
    AppError,
    assets::{AppState, ImageForm},
};

const WIDTH: u32 = 700;
const CENTER: ((i32, i32), (i32, i32)) = ((1196, 1086), (1392, 1186));
const SMALL_SIZES: (u32, u32) = (1300, 1400);
const SMALL_CROP_CENTER_X: (u32, u32) = (1195, 1464);
const DEFAULT_FONT_PIXEL_HEIGHT: u8 = 80;
const DEFAULT_COLOR: Rgba<u8> = Rgba([0, 0, 0, 255]);
const HIGHLIGHT_COLOR: Rgba<u8> = Rgba([164, 159, 241, 255]);
const ENGLISH_CHARACTER_WIDTH: f32 = 0.5;
const COLOR_MARKER_WIDTH: f32 = 0.375;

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
struct TextSegment {
    text: String,
    color: Rgba<u8>,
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
    form: ImageForm,
    size: ImageSize,
    font_size: u8,
    state: &AppState,
) -> Result<Vec<u8>, AppError> {
    let mut image = state.random_source_image(form, category)?;
    let library = Library::init()?;
    let face = library.new_memory_face2(state.font_data.clone(), 0)?;
    face.set_pixel_sizes(0, font_size as u32)?;
    draw_word(&mut image, word, font_size, &face, anchor(form))?;

    let rendered = match size {
        ImageSize::Smaller => {
            let smaller_size = smaller_size(form);
            let left = smaller_crop_left(form);
            if image.width() < left + smaller_size || image.height() < smaller_size {
                return Err("source image does not contain the requested crop".into());
            }
            imageops::crop_imm(&image, left, 0, smaller_size, smaller_size).to_image()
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
    center: (i32, i32),
) -> Result<(), AppError> {
    let lines = wrap_text(word, WIDTH as f32 / font_size as f32);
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
    let first_baseline = center.1 - text_height / 2 + (metrics.ascender >> 6) as i32;

    let mut closing = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let width = line_width(face, line)?;
        let x = center.0 - longest_width / 2 + (longest_width - width) / 2;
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

fn anchor(form: ImageForm) -> (i32, i32) {
    match form {
        ImageForm::Normal => CENTER.0,
        ImageForm::Super => CENTER.1,
    }
}

fn smaller_size(form: ImageForm) -> u32 {
    match form {
        ImageForm::Normal => SMALL_SIZES.0,
        ImageForm::Super => SMALL_SIZES.1,
    }
}

fn smaller_crop_left(form: ImageForm) -> u32 {
    let center_x = match form {
        ImageForm::Normal => SMALL_CROP_CENTER_X.0,
        ImageForm::Super => SMALL_CROP_CENTER_X.1,
    };

    center_x - smaller_size(form) / 2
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

fn wrap_text(text: &str, line_width: f32) -> Vec<String> {
    // 统一换行符后，分别处理每个显式文本行，避免自动换行跨过用户输入的换行。
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();

    for source_line in normalized.split('\n') {
        wrap_line(source_line, line_width, &mut lines);
    }

    lines
}

fn wrap_line(mut remaining: &str, line_width: f32, lines: &mut Vec<String>) {
    if remaining.is_empty() {
        lines.push(String::new());
        return;
    }

    while !remaining.is_empty() {
        // 从剩余文本开头累计显示宽度，找出本轮触发自动换行的位置。
        let Some(wrap_at) = wrap_index(remaining, line_width) else {
            lines.push(remaining.to_owned());
            return;
        };
        let current_line = &remaining[..wrap_at];

        // 当前行有未闭合标记时，向后预读匹配的结束标记；完整短换色段独占一行。
        if let Some((segment_start, segment_end)) =
            color_segment_to_isolate(current_line, remaining)
        {
            let segment = &remaining[segment_start..segment_end];
            if text_width(segment) < line_width {
                if segment_start > 0 {
                    lines.push(current_line[..segment_start].to_owned());
                }
                lines.push(segment.to_owned());
                remaining = &remaining[segment_end..];
                continue;
            }
        }

        // 没有可独占的完整换色段时，保留普通截断结果并继续处理剩余文本。
        lines.push(current_line.to_owned());
        remaining = &remaining[wrap_at..];
    }
}

fn color_segment_to_isolate(current_line: &str, remaining: &str) -> Option<(usize, usize)> {
    // 优先处理导致本轮换行的未闭合标记，结束标记可能位于当前行之后。
    if let Some(start) = last_unclosed_color_marker(current_line) {
        let end = color_segment_end(&remaining[start..])?;
        return Some((start, start + end));
    }

    // 若当前行没有未闭合标记，则使用行内最靠近行尾的完整换色段。
    last_complete_color_segment(current_line)
}

fn wrap_index(text: &str, line_width: f32) -> Option<usize> {
    let mut width = 0.0;

    for (offset, character) in text.char_indices() {
        let next_width = width + character_width(character);
        // 宽度达到上限即请求换行；首个字符过宽时仍写入该字符，保证循环前进。
        if next_width >= line_width {
            return Some(if offset == 0 {
                character.len_utf8()
            } else {
                offset
            });
        }
        width = next_width;
    }

    None
}

fn last_complete_color_segment(text: &str) -> Option<(usize, usize)> {
    if text.find('[').is_none() && text.find('【').is_none() {
        return None;
    }

    let mut closing = Vec::new();
    let mut last_segment = None;

    for (offset, character) in text.char_indices() {
        match character {
            '【' => closing.push((offset, '】')),
            '[' => closing.push((offset, ']')),
            _ if closing
                .last()
                .is_some_and(|(_, expected)| *expected == character) =>
            {
                let (start, _) = closing.pop().expect("closing marker is present");
                last_segment = Some((start, offset + character.len_utf8()));
            }
            _ => {}
        }
    }

    last_segment
}

fn last_unclosed_color_marker(text: &str) -> Option<usize> {
    let mut closing = Vec::new();

    for (offset, character) in text.char_indices() {
        match character {
            '【' => closing.push((offset, '】')),
            '[' => closing.push((offset, ']')),
            _ if closing
                .last()
                .is_some_and(|(_, expected)| *expected == character) =>
            {
                closing.pop();
            }
            _ => {}
        }
    }

    closing.last().map(|(start, _)| *start)
}

fn color_segment_end(text: &str) -> Option<usize> {
    let mut closing = match text.chars().next()? {
        '【' => vec!['】'],
        '[' => vec![']'],
        _ => return None,
    };

    for (offset, character) in text.char_indices().skip(1) {
        match character {
            '【' => closing.push('】'),
            '[' => closing.push(']'),
            _ if closing
                .last()
                .is_some_and(|expected| *expected == character) =>
            {
                closing.pop();
                if closing.is_empty() {
                    return Some(offset + character.len_utf8());
                }
            }
            _ => {}
        }
    }

    None
}

fn text_width(text: &str) -> f32 {
    text.chars().map(character_width).sum()
}

fn character_width(character: char) -> f32 {
    match character {
        '【' | '】' | '[' | ']' => COLOR_MARKER_WIDTH,
        character if character.is_ascii_alphabetic() => ENGLISH_CHARACTER_WIDTH,
        _ => 1.0,
    }
}

fn color_segments_with_closing(text: &str, closing: &mut Vec<char>) -> Vec<TextSegment> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_size_depends_on_form() {
        assert_eq!(smaller_size(ImageForm::Normal), 1300);
        assert_eq!(smaller_size(ImageForm::Super), 1400);
    }

    #[test]
    fn smaller_crop_left_depends_on_form() {
        assert_eq!(smaller_crop_left(ImageForm::Normal), 545);
        assert_eq!(smaller_crop_left(ImageForm::Super), 764);
    }
}
