use std::path::{Path, PathBuf};

use freetype::{Library, bitmap::PixelMode, face::LoadFlag};
use image::GenericImageView;

use super::*;
use crate::{
    assets::{IMAGE_CATEGORY_MAX_INDEX, preload_images, random_source_file_name},
    emotion::{best_category, cosine_similarity},
    renderer::{
        DEFAULT_COLOR, DEFAULT_FONT_PIXEL_HEIGHT, HIGHLIGHT_COLOR, SMALL_SIZE, characters_per_line,
        color_segments, color_segments_with_closing, wrap_text,
    },
};

fn test_state() -> AppState {
    AppState::load(
        &source_assets_directory(),
        &source_asset_path(FONT_FILE),
        ImageLoadMode::Realtime,
    )
    .expect("the bundled assets should load")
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
    let file_name =
        random_source_file_name("disgusted").expect("an image category should produce a file name");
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
    let images =
        preload_images(&source_assets_directory()).expect("every categorized image should preload");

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
fn highlights_text_when_a_bracket_spans_lines() {
    let mut closing = Vec::new();
    let first_line = color_segments_with_closing("前【", &mut closing);
    let second_line = color_segments_with_closing("中】后", &mut closing);

    assert_eq!(first_line[0].color, DEFAULT_COLOR);
    assert_eq!(first_line[1].color, HIGHLIGHT_COLOR);
    assert_eq!(second_line[0].text, "中】");
    assert_eq!(second_line[0].color, HIGHLIGHT_COLOR);
    assert_eq!(second_line[1].text, "后");
    assert_eq!(second_line[1].color, DEFAULT_COLOR);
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
