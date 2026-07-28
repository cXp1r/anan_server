use std::sync::Mutex;

use anan_render::{ImageForm, is_image_category};
use fastembed::{EmbeddingModel, TextEmbedding, TextInitOptions};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

const PROTOTYPES: [(&str, &str); 11] = [
    ("angry", "生气 愤怒 恼火 烦躁"),
    ("cry", "伤心 难过 哭泣 悲伤"),
    ("cute", "可爱 卖萌 俏皮 软萌"),
    ("disgusted", "嫌弃 厌恶 反感 不耐烦"),
    ("gloomy", "阴郁 低落 忧郁 压抑 沉闷"),
    ("happy", "开心 高兴 快乐 愉快"),
    ("pitiful", "委屈 可怜 无助 难受"),
    ("scared", "害怕 被吓到 惊恐 发抖 不敢"),
    ("shy", "害羞 脸红 腼腆 不好意思"),
    ("speechless", "无语 说不出话 目瞪口呆 沉默"),
    ("surprised", "惊讶 惊喜 震惊 意外"),
];

pub struct LargeZhInferer {
    model: Mutex<TextEmbedding>,
    categories: Vec<&'static str>,
    prototypes: Vec<Vec<f32>>,
}

impl LargeZhInferer {
    pub fn load() -> Result<Self, Error> {
        let mut model = TextEmbedding::try_new(
            TextInitOptions::new(EmbeddingModel::BGELargeZHV15).with_show_download_progress(true),
        )?;
        let texts: Vec<_> = PROTOTYPES.iter().map(|(_, text)| *text).collect();
        let prototypes = model.embed(texts, None)?;
        Ok(Self {
            model: Mutex::new(model),
            categories: PROTOTYPES.iter().map(|(category, _)| *category).collect(),
            prototypes,
        })
    }

    pub fn infer(&self, text: &str, form: ImageForm) -> Result<&'static str, Error> {
        let mut model = self
            .model
            .lock()
            .map_err(|_| std::io::Error::other("model lock is poisoned"))?;
        let embedding = model
            .embed(vec![text], None)?
            .pop()
            .ok_or_else(|| std::io::Error::other("model returned no embedding"))?;
        self.categories
            .iter()
            .zip(&self.prototypes)
            .filter(|(category, _)| is_image_category(form, category))
            .filter_map(|(category, prototype)| {
                cosine(&embedding, prototype).map(|score| (*category, score))
            })
            .max_by(|(_, left), (_, right)| left.total_cmp(right))
            .map(|(category, _)| category)
            .ok_or_else(|| std::io::Error::other("invalid embedding").into())
    }
}

fn cosine(left: &[f32], right: &[f32]) -> Option<f32> {
    (left.len() == right.len() && !left.is_empty())
        .then(|| {
            let (dot, left_norm, right_norm) = left.iter().zip(right).fold(
                (0.0, 0.0, 0.0),
                |(dot, left_norm, right_norm), (&a, &b)| {
                    (dot + a * b, left_norm + a * a, right_norm + b * b)
                },
            );
            dot / (left_norm.sqrt() * right_norm.sqrt())
        })
        .filter(|score| score.is_finite())
}
