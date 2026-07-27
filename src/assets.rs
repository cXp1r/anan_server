use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use clap::ValueEnum;
use image::RgbaImage;
use phf::phf_map;
use rand::Rng;

use crate::AppError;

pub(crate) const FONT_FILE: &str = "SourceHanSerifSC.otf";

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

pub(crate) fn is_image_category(category: &str) -> bool {
    IMAGE_CATEGORY_MAX_INDEX.contains_key(category)
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum ImageLoadMode {
    Realtime,
    Preload,
}

#[derive(Clone)]
enum ImageStore {
    Realtime(PathBuf),
    Preloaded(Arc<HashMap<String, RgbaImage>>),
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

    pub(crate) fn random_source_image(&self, category: &str) -> Result<RgbaImage, AppError> {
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

pub(crate) fn executable_directory() -> std::io::Result<PathBuf> {
    let executable = std::env::current_exe()?;
    executable.parent().map(Path::to_path_buf).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the executable has no parent directory",
        )
    })
}

fn random_source_file_name(category: &str) -> Result<String, AppError> {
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

fn preload_images(assets_directory: &Path) -> Result<HashMap<String, RgbaImage>, AppError> {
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
