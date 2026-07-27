use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use clap::ValueEnum;
use image::RgbaImage;
use phf::phf_map;
use rand::Rng;
use serde::Deserialize;

use crate::AppError;

pub(crate) const FONT_FILE: &str = "SourceHanSerifSC.otf";

static IMAGE_CATEGORY_COUNTS: phf::Map<&'static str, (u8, u8)> = phf_map! {
    "angry" => (3, 3),
    "cry" => (2, 1),
    "cute" => (3, 0),
    "disgusted" => (3, 2),
    "gloomy" => (4, 0),
    "happy" => (2, 1),
    "pitiful" => (3, 0),
    "scared" => (1, 0),
    "shy" => (2, 0),
    "speechless" => (0, 2),
    "surprised" => (1, 0),
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ImageForm {
    #[default]
    Normal,
    Super,
}

impl ImageForm {
    fn directory(self) -> &'static str {
        match self {
            Self::Normal => "normal_anan",
            Self::Super => "super_anan",
        }
    }

    fn image_count(self, counts: (u8, u8)) -> u8 {
        match self {
            Self::Normal => counts.0,
            Self::Super => counts.1,
        }
    }
}

pub(crate) fn is_image_category(form: ImageForm, category: &str) -> bool {
    image_count(form, category).is_some_and(|count| count > 0)
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum ImageLoadMode {
    Realtime,
    Preload,
}

#[derive(Clone)]
enum ImageStore {
    Realtime(PathBuf),
    Preloaded(Arc<HashMap<(ImageForm, &'static str, u8), RgbaImage>>),
}

#[derive(Clone)]
pub(crate) struct AppState {
    images: ImageStore,
    pub(crate) font_data: Arc<[u8]>,
}

impl AppState {
    pub(crate) fn load(
        assets_directory: &Path,
        font_path: &Path,
        image_load_mode: ImageLoadMode,
    ) -> Result<Self, AppError> {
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

    pub(crate) fn random_source_image(
        &self,
        form: ImageForm,
        category: &str,
    ) -> Result<RgbaImage, AppError> {
        let image_index = random_source_image_index(form, category)?;
        match &self.images {
            ImageStore::Realtime(assets_directory) => {
                Ok(
                    image::open(image_path(assets_directory, form, category, image_index))?
                        .to_rgba8(),
                )
            }
            ImageStore::Preloaded(images) => images
                .get(&(form, category, image_index))
                .cloned()
                .ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::NotFound, "preloaded image is missing")
                        .into()
                }),
        }
    }
}

pub(crate) fn executable_directory() -> std::io::Result<PathBuf> {
    let executable = std::env::current_exe()?;
    executable.parent().map(Path::to_path_buf).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the executable has no parent directory",
        )
    })
}

fn image_count(form: ImageForm, category: &str) -> Option<u8> {
    IMAGE_CATEGORY_COUNTS
        .get(category)
        .map(|&counts| form.image_count(counts))
}

fn random_source_image_index(form: ImageForm, category: &str) -> Result<u8, AppError> {
    let count = image_count(form, category)
        .filter(|&count| count > 0)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "image category is not configured for the selected form",
            )
        })?;

    Ok(rand::thread_rng().gen_range(0..count))
}

fn image_path(assets_directory: &Path, form: ImageForm, category: &str, index: u8) -> PathBuf {
    assets_directory
        .join(form.directory())
        .join(format!("{category}{index}.png"))
}

fn preload_images(
    assets_directory: &Path,
) -> Result<HashMap<(ImageForm, &'static str, u8), RgbaImage>, AppError> {
    let mut images = HashMap::new();
    for (&category, &counts) in IMAGE_CATEGORY_COUNTS.entries() {
        for form in [ImageForm::Normal, ImageForm::Super] {
            for index in 0..form.image_count(counts) {
                images.insert(
                    (form, category, index),
                    image::open(image_path(assets_directory, form, category, index))?.to_rgba8(),
                );
            }
        }
    }

    Ok(images)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_images_exist_in_source_assets() {
        let assets_directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/assets");

        for (&category, &counts) in IMAGE_CATEGORY_COUNTS.entries() {
            for form in [ImageForm::Normal, ImageForm::Super] {
                for index in 0..form.image_count(counts) {
                    let path = image_path(&assets_directory, form, category, index);
                    assert!(
                        path.is_file(),
                        "configured image does not exist: {}",
                        path.display()
                    );
                }
            }
        }
    }
}
