use std::{
    collections::HashMap,
    io::Cursor,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use clap::{Parser, ValueEnum};
use fastembed::{EmbeddingModel, TextEmbedding, TextInitOptions};
use freetype::{Bitmap, Face, Library, bitmap::PixelMode, face::LoadFlag};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage, imageops};
use phf::phf_map;
use rand::Rng;
use serde::Deserialize;

const WIDTH: u32 = 700;
//const HEIGHT: u32 = 440;
const CENTER: (i32, i32) = (1201, 1086);
const SMALL_SIZE: u32 = 1300;
const DEFAULT_FONT_PIXEL_HEIGHT: u8 = 80;
const DEFAULT_COLOR: Rgba<u8> = Rgba([0, 0, 0, 255]);
const HIGHLIGHT_COLOR: Rgba<u8> = Rgba([164, 159, 241, 255]);
const FONT_FILE: &str = "SourceHanSerifSC.otf";

static IMAGE_CATEGORY_MAX_INDEX: phf::Map<&'static str, u64> = phf_map! {
    "angry" => 2,
    "cry" => 1,
    "cute" => 2,
    "disgusted" => 2,
    "gloomy" => 3,
    "happy" => 1,
    "pitiful" => 2,
    "shy" => 1,
    "surprised" => 1,
};

const EMOTION_PROTOTYPES: [(&str, &str); 9] = [
    ("angry", "生气 愤怒 恼火 烦躁"),
    ("cry", "伤心 难过 哭泣 悲伤"),
    ("cute", "可爱 卖萌 俏皮 软萌"),
    ("disgusted", "嫌弃 厌恶 反感 不耐烦"),
    ("gloomy", "害怕 恐惧 紧张 阴郁"),
    ("happy", "开心 高兴 快乐 愉快"),
    ("pitiful", "委屈 可怜 无助 难受"),
    ("shy", "害羞 脸红 腼腆 不好意思"),
    ("surprised", "惊讶 惊喜 震惊 意外"),
];

#[derive(Deserialize)]
struct ImageQuery {
    word: Option<String>,
    isize: Option<String>,
    fsize: Option<u8>,
}

#[derive(Parser)]
struct ServerOptions {
    #[arg(long, default_value = "0.0.0.0")]
    host: IpAddr,

    #[arg(long, default_value_t = 8000)]
    port: u16,

    #[arg(long, value_enum, default_value_t = ImageLoadMode::Realtime)]
    image_load_mode: ImageLoadMode,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ImageLoadMode {
    Realtime,
    Preload,
}

#[derive(Clone)]
enum ImageStore {
    Realtime(PathBuf),
    Preloaded(Arc<HashMap<String, RgbaImage>>),
}

#[derive(Clone)]
struct AppState {
    images: ImageStore,
    font_data: Arc<[u8]>,
}

#[derive(Clone)]
struct ServerState {
    assets: AppState,
    emotion_classifier: Arc<EmotionClassifier>,
}

struct EmotionClassifier {
    model: Mutex<TextEmbedding>,
    categories: Vec<&'static str>,
    prototype_embeddings: Vec<Vec<f32>>,
}

impl EmotionClassifier {
    fn load() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let mut model = TextEmbedding::try_new(
            TextInitOptions::new(EmbeddingModel::BGESmallZHV15).with_show_download_progress(true),
        )?;
        let prototype_texts: Vec<&str> = EMOTION_PROTOTYPES
            .iter()
            .map(|(_, prototype)| *prototype)
            .collect();
        let prototype_embeddings = model.embed(prototype_texts, None)?;

        Ok(Self {
            model: Mutex::new(model),
            categories: EMOTION_PROTOTYPES
                .iter()
                .map(|(category, _)| *category)
                .collect(),
            prototype_embeddings,
        })
    }

    fn infer(&self, word: &str) -> Result<&'static str, Box<dyn std::error::Error + Send + Sync>> {
        let mut model = self
            .model
            .lock()
            .map_err(|_| std::io::Error::other("emotion model lock is poisoned"))?;
        let word_embedding = model
            .embed(vec![word], None)?
            .pop()
            .ok_or_else(|| std::io::Error::other("emotion model returned no embedding"))?;

        best_category(
            &word_embedding,
            &self.categories,
            &self.prototype_embeddings,
        )
        .ok_or_else(|| std::io::Error::other("emotion model returned an invalid embedding").into())
    }
}

impl AppState {
    fn load(
        assets_directory: &Path,
        font_path: &Path,
        image_load_mode: ImageLoadMode,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self {
            images: match image_load_mode {
                ImageLoadMode::Realtime => ImageStore::Realtime(assets_directory.to_path_buf()),
                ImageLoadMode::Preload => {
                    ImageStore::Preloaded(Arc::new(preload_images(assets_directory)?))
                }
            },
            font_data: std::fs::read(font_path)?.into(),
        })
    }

    fn random_source_image(
        &self,
        category: &str,
    ) -> Result<RgbaImage, Box<dyn std::error::Error + Send + Sync>> {
        let file_name = random_source_file_name(category)?;
        match &self.images {
            ImageStore::Realtime(assets_directory) => {
                Ok(image::open(assets_directory.join(file_name))?.to_rgba8())
            }
            ImageStore::Preloaded(images) => images.get(&file_name).cloned().ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "preloaded image is missing")
                    .into()
            }),
        }
    }
}

impl ServerState {
    fn load(
        assets_directory: &Path,
        font_path: &Path,
        image_load_mode: ImageLoadMode,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self {
            assets: AppState::load(assets_directory, font_path, image_load_mode)?,
            emotion_classifier: Arc::new(EmotionClassifier::load()?),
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
            _ => Err("isize must be smaller or original"),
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
    println!("Loading emotion model...");
    let state = ServerState::load(
        &assets_directory,
        &assets_directory.join(FONT_FILE),
        options.image_load_mode,
    )
    .expect("failed to load application state");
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
    State(state): State<ServerState>,
    Query(query): Query<ImageQuery>,
) -> Response {
    let Some(word) = query.word else {
        return error_response(StatusCode::BAD_REQUEST, "word is required");
    };
    if word.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "word is required");
    }

    let size = match ImageSize::parse(query.isize.as_deref()) {
        Ok(size) => size,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let font_size = match font_size(query.fsize) {
        Ok(font_size) => font_size,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };

    let category = match state.emotion_classifier.infer(&word) {
        Ok(category) => category,
        Err(error) => {
            eprintln!("failed to infer emotion: {error}");
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to infer emotion");
        }
    };

    match render_image(&word, category, size, font_size, &state.assets) {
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

fn font_size(value: Option<u8>) -> Result<u8, &'static str> {
    match value.unwrap_or(DEFAULT_FONT_PIXEL_HEIGHT) {
        0 => Err("fsize must be greater than zero"),
        value => Ok(value),
    }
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
    category: &str,
    size: ImageSize,
    font_size: u8,
    state: &AppState,
) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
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

fn random_source_file_name(
    category: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let mut random = rand::thread_rng();
    let max_index = IMAGE_CATEGORY_MAX_INDEX.get(category).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "image category is not configured",
        )
    })?;
    let index = random.gen_range(0..=*max_index);

    Ok(format!("{category}{index}.png"))
}

fn best_category(
    word_embedding: &[f32],
    categories: &[&'static str],
    prototype_embeddings: &[Vec<f32>],
) -> Option<&'static str> {
    categories
        .iter()
        .zip(prototype_embeddings)
        .filter_map(|(category, prototype_embedding)| {
            cosine_similarity(word_embedding, prototype_embedding).map(|score| (*category, score))
        })
        .max_by(|(_, left), (_, right)| left.total_cmp(right))
        .map(|(category, _)| category)
}

fn cosine_similarity(left: &[f32], right: &[f32]) -> Option<f32> {
    if left.is_empty() || left.len() != right.len() {
        return None;
    }

    let (mut dot_product, mut left_length, mut right_length) = (0.0, 0.0, 0.0);
    for (&left_value, &right_value) in left.iter().zip(right) {
        dot_product += left_value * right_value;
        left_length += left_value * left_value;
        right_length += right_value * right_value;
    }
    let denominator = left_length.sqrt() * right_length.sqrt();

    (denominator > 0.0).then_some(dot_product / denominator)
}

fn preload_images(
    assets_directory: &Path,
) -> Result<HashMap<String, RgbaImage>, Box<dyn std::error::Error + Send + Sync>> {
    let mut images = HashMap::new();
    for (category, max_index) in IMAGE_CATEGORY_MAX_INDEX.entries() {
        for index in 0..=*max_index {
            let file_name = format!("{category}{index}.png");
            images.insert(
                file_name.clone(),
                image::open(assets_directory.join(file_name))?.to_rgba8(),
            );
        }
    }

    Ok(images)
}

fn draw_word(
    image: &mut RgbaImage,
    word: &str,
    font_size: u8,
    face: &Face<Arc<[u8]>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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

    for (index, line) in lines.iter().enumerate() {
        let width = line_width(face, line)?;
        let x = CENTER.0 - longest_width / 2 + (longest_width - width) / 2;
        let baseline = first_baseline + index as i32 * line_height;
        let mut advance = 0;
        for segment in color_segments(line) {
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
) -> Result<i32, Box<dyn std::error::Error + Send + Sync>> {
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
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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

fn characters_per_line(font_size: u8) -> usize {
    (WIDTH / font_size as u32) as usize
}

fn wrap_text(text: &str, characters_per_line: usize) -> Vec<String> {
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
    use image::GenericImageView;

    fn test_state() -> AppState {
        AppState {
            images: ImageStore::Realtime(source_assets_directory()),
            font_data: std::fs::read(source_asset_path(FONT_FILE))
                .expect("the bundled font should exist")
                .into(),
        }
    }

    fn source_asset_path(file_name: &str) -> PathBuf {
        source_assets_directory().join(file_name)
    }

    fn source_assets_directory() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("assets")
    }

    #[test]
    fn parses_image_sizes() {
        assert_eq!(ImageSize::parse(None), Ok(ImageSize::Smaller));
        assert_eq!(ImageSize::parse(Some("original")), Ok(ImageSize::Original));
        assert_eq!(
            ImageSize::parse(Some("large")),
            Err("isize must be smaller or original")
        );
    }

    #[test]
    fn stores_the_asset_category_max_indices() {
        assert_eq!(IMAGE_CATEGORY_MAX_INDEX.get("angry"), Some(&2));
        assert_eq!(IMAGE_CATEGORY_MAX_INDEX.get("disgusted"), Some(&2));
        assert_eq!(IMAGE_CATEGORY_MAX_INDEX.get("surprised"), Some(&1));
        assert_eq!(IMAGE_CATEGORY_MAX_INDEX.get("unknown"), None);
    }

    #[test]
    fn chooses_an_existing_categorized_image() {
        let file_name = random_source_file_name("disgusted")
            .expect("an image category should produce a file name");
        let path = source_assets_directory().join(&file_name);

        assert!(path.is_file());
        assert!(file_name.starts_with("disgusted"));
        assert_eq!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("png")
        );
    }

    #[test]
    fn selects_the_most_similar_emotion_category() {
        let categories = ["angry", "happy", "surprised"];
        let prototypes = vec![vec![1.0, 0.0], vec![0.0, 1.0], vec![-1.0, 0.0]];

        assert_eq!(
            best_category(&[0.1, 0.9], &categories, &prototypes),
            Some("happy")
        );
    }

    #[test]
    fn rejects_invalid_embedding_vectors() {
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 0.0]), None);
        assert_eq!(cosine_similarity(&[0.0], &[0.0]), None);
    }

    #[test]
    fn preloads_every_categorized_image() {
        let images = preload_images(&source_assets_directory())
            .expect("every categorized image should preload");

        assert_eq!(images.len(), 24);
        assert!(images.contains_key("disgusted2.png"));
    }

    #[test]
    fn parses_font_sizes() {
        assert_eq!(font_size(None), Ok(DEFAULT_FONT_PIXEL_HEIGHT));
        assert_eq!(font_size(Some(64)), Ok(64));
        assert_eq!(font_size(Some(0)), Err("fsize must be greater than zero"));
    }

    #[test]
    fn wraps_text_at_the_width_to_font_size_ratio() {
        assert_eq!(characters_per_line(DEFAULT_FONT_PIXEL_HEIGHT), 8);
        assert_eq!(
            wrap_text("123456789", characters_per_line(80)),
            vec!["12345678", "9"]
        );
    }

    #[test]
    fn uses_an_80_pixel_cjk_glyph_height() {
        let state = test_state();
        let library = Library::init().expect("FreeType should initialize");
        let face = library
            .new_memory_face2(state.font_data, 0)
            .expect("the bundled font should load");
        face.set_pixel_sizes(0, DEFAULT_FONT_PIXEL_HEIGHT as u32)
            .expect("FreeType should accept the pixel size");
        face.load_char('测' as usize, LoadFlag::RENDER)
            .expect("the test glyph should render");

        assert_eq!(
            face.size_metrics().unwrap().y_ppem,
            DEFAULT_FONT_PIXEL_HEIGHT as u16
        );
        assert_eq!(face.glyph().bitmap().pixel_mode().unwrap(), PixelMode::Gray);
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
        let content = render_image(
            "测试",
            "happy",
            ImageSize::Smaller,
            DEFAULT_FONT_PIXEL_HEIGHT,
            &state,
        )
        .expect("the in-memory source and bundled font should render");
        let rendered = image::load_from_memory(&content).expect("the result should be a PNG");

        assert_eq!(rendered.dimensions(), (SMALL_SIZE, SMALL_SIZE));
    }
}
