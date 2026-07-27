use std::{
    io::Cursor,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
};

use ab_glyph::{FontArc, PxScale};
use axum::{
    extract::{Query, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use clap::Parser;
use image::{imageops, DynamicImage, ImageFormat, Rgba, RgbaImage};
use imageproc::drawing::{draw_text_mut, text_size};
use serde::Deserialize;

const WIDTH: u32 = 720;
const HEIGHT: u32 = 440;
const CENTER: (i32, i32) = (1201, 1086);
const SMALL_SIZE: u32 = 1300;
const FONT_SIZE: f32 = 80.0;
const DEFAULT_COLOR: Rgba<u8> = Rgba([0, 0, 0, 255]);
const HIGHLIGHT_COLOR: Rgba<u8> = Rgba([164, 159, 241, 255]);
const SOURCE_FILE: &str = "Anan11.png";
const FONT_FILE: &str = "SourceHanSerifSC.otf";

#[derive(Deserialize)]
struct ImageQuery {
    word: Option<String>,
    size: Option<String>,
}

#[derive(Parser)]
struct ServerOptions {
    #[arg(long, default_value = "0.0.0.0")]
    host: IpAddr,

    #[arg(long, default_value_t = 8000)]
    port: u16,
}

#[derive(Clone)]
struct AppState {
    source: RgbaImage,
    font: FontArc,
}

impl AppState {
    fn load(
        source_path: &Path,
        font_path: &Path,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self {
            source: image::open(source_path)?.to_rgba8(),
            font: FontArc::try_from_vec(std::fs::read(font_path)?)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImageSize {
    Smaller,
    Original,
}

impl ImageSize {
    fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        match value.unwrap_or("smaller") {
            "smaller" => Ok(Self::Smaller),
            "original" => Ok(Self::Original),
            _ => Err("size must be smaller or original"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct TextSegment {
    text: String,
    color: Rgba<u8>,
}

#[tokio::main]
async fn main() {
    let options = ServerOptions::parse();
    let assets_directory = executable_directory()
        .expect("failed to determine the executable directory")
        .join("assets");
    let state = AppState::load(
        &assets_directory.join(SOURCE_FILE),
        &assets_directory.join(FONT_FILE),
    )
    .expect("failed to load the source image or font");
    let app = Router::new()
        .route("/", get(create_image_response))
        .with_state(state);
    let address = SocketAddr::new(options.host, options.port);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("failed to bind HTTP listener");

    println!("Listening on http://{address}");
    axum::serve(listener, app)
        .await
        .expect("HTTP server stopped unexpectedly");
}

async fn create_image_response(
    State(state): State<AppState>,
    Query(query): Query<ImageQuery>,
) -> Response {
    let Some(word) = query.word else {
        return error_response(StatusCode::BAD_REQUEST, "word is required");
    };
    if word.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "word is required");
    }

    let size = match ImageSize::parse(query.size.as_deref()) {
        Ok(size) => size,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };

    match render_image(&word, size, &state) {
        Ok(content) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))],
            content,
        )
            .into_response(),
        Err(error) => {
            eprintln!("failed to render image: {error}");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to render image")
        }
    }
}

fn error_response(status: StatusCode, message: &'static str) -> Response {
    (status, message).into_response()
}

fn executable_directory() -> std::io::Result<PathBuf> {
    let executable = std::env::current_exe()?;
    executable.parent().map(Path::to_path_buf).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the executable has no parent directory",
        )
    })
}

fn render_image(
    word: &str,
    size: ImageSize,
    state: &AppState,
) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    let mut image = state.source.clone();
    draw_word(&mut image, word, &state.font);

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

fn draw_word(image: &mut RgbaImage, word: &str, font: &FontArc) {
    let scale = PxScale::from(FONT_SIZE);
    let lines = wrap_text(word, font, scale);
    let longest_width = lines
        .iter()
        .map(|line| text_width(font, scale, line))
        .max()
        .unwrap_or(0);
    let line_height = text_size(scale, font, "A").1 as i32 + 4;
    let text_height = line_height * lines.len() as i32;
    let start_y = CENTER.1 - text_height / 2;

    for (index, line) in lines.iter().enumerate() {
        let line_width = text_width(font, scale, line);
        let x = CENTER.0 - longest_width as i32 / 2 + (longest_width - line_width) as i32 / 2;
        let y = start_y + index as i32 * line_height;
        draw_text_mut(image, DEFAULT_COLOR, x, y, scale, font, line);
        let mut width_before = 0;
        for segment in color_segments(line) {
            if segment.color == HIGHLIGHT_COLOR {
                draw_text_mut(
                    image,
                    segment.color,
                    x + width_before as i32,
                    y,
                    scale,
                    font,
                    &segment.text,
                );
            }
            width_before += text_width(font, scale, &segment.text);
        }
    }
}

fn wrap_text(text: &str, font: &FontArc, scale: PxScale) -> Vec<String> {
    let maximum_width = text_width(font, scale, "安安安安安安安安");
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(|line| {
            let mut wrapped = Vec::new();
            let mut current = String::new();
            for character in line.chars() {
                let mut candidate = current.clone();
                candidate.push(character);
                if !current.is_empty() && text_width(font, scale, &candidate) > maximum_width {
                    wrapped.push(current);
                    current = character.to_string();
                } else {
                    current = candidate;
                }
            }
            wrapped.push(current);
            wrapped.join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .split('\n')
        .map(str::to_owned)
        .collect()
}

fn color_segments(text: &str) -> Vec<TextSegment> {
    let mut closing = Vec::new();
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
            '<' => {
                closing.push('>');
                HIGHLIGHT_COLOR
            }
            '（' => {
                closing.push('）');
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

fn text_width(font: &FontArc, scale: PxScale, text: &str) -> u32 {
    text_size(scale, font, text).0
}

fn encode_png(image: RgbaImage) -> Result<Vec<u8>, image::ImageError> {
    let mut output = Vec::new();
    DynamicImage::ImageRgba8(image).write_to(&mut Cursor::new(&mut output), ImageFormat::Png)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    fn test_state() -> AppState {
        AppState {
            source: RgbaImage::new(SMALL_SIZE, SMALL_SIZE),
            font: FontArc::try_from_vec(
                std::fs::read(source_asset_path(FONT_FILE)).expect("the bundled font should exist"),
            )
            .expect("the bundled font should be valid"),
        }
    }

    fn source_asset_path(file_name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("assets")
            .join(file_name)
    }

    #[test]
    fn parses_image_sizes() {
        assert_eq!(ImageSize::parse(None), Ok(ImageSize::Smaller));
        assert_eq!(ImageSize::parse(Some("original")), Ok(ImageSize::Original));
        assert_eq!(
            ImageSize::parse(Some("large")),
            Err("size must be smaller or original")
        );
    }

    #[test]
    fn highlights_bracketed_text() {
        let segments = color_segments("前【中（内）】后");
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].text, "前");
        assert_eq!(segments[0].color, DEFAULT_COLOR);
        assert_eq!(segments[1].text, "【中（内）】");
        assert_eq!(segments[1].color, HIGHLIGHT_COLOR);
        assert_eq!(segments[2].text, "后");
    }

    #[test]
    fn smaller_image_is_a_1300_pixel_square() {
        let state = test_state();
        let content = render_image("测试", ImageSize::Smaller, &state)
            .expect("the in-memory source and bundled font should render");
        let rendered = image::load_from_memory(&content).expect("the result should be a PNG");

        assert_eq!(rendered.dimensions(), (SMALL_SIZE, SMALL_SIZE));
    }
}
