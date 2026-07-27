use std::sync::Mutex;

use fastembed::{EmbeddingModel, TextEmbedding, TextInitOptions};

use crate::AppError;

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

pub struct EmotionClassifier {
    model: Mutex<TextEmbedding>,
    categories: Vec<&'static str>,
    prototype_embeddings: Vec<Vec<f32>>,
}

impl EmotionClassifier {
    pub fn load() -> Result<Self, AppError> {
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

    pub fn infer(&self, word: &str) -> Result<&'static str, AppError> {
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

pub(crate) fn best_category(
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

pub(crate) fn cosine_similarity(left: &[f32], right: &[f32]) -> Option<f32> {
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
