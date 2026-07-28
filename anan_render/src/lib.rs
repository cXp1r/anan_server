mod assets;
mod ffi;
mod renderer;

use std::path::Path;

pub use assets::{ImageForm, ImageLoadMode, is_image_category};
pub use renderer::{ImageSize, font_size};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone)]
pub struct Renderer {
    assets: assets::AppState,
}

impl Renderer {
    pub fn load(assets_directory: &Path, image_load_mode: ImageLoadMode) -> Result<Self, Error> {
        Ok(Self {
            assets: assets::AppState::load(assets_directory, image_load_mode)?,
        })
    }

    pub fn render_png(
        &self,
        word: &str,
        emotion: &str,
        form: ImageForm,
        size: ImageSize,
        font_size: u8,
    ) -> Result<Vec<u8>, Error> {
        renderer::render_image(word, emotion, form, size, font_size, &self.assets)
    }
}
