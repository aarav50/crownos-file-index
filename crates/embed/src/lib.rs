//! Vectors of meaning for text, from `bge-small-en-v1.5` (a 33M-parameter BERT model) on the CPU.
//! Texts with a near meaning give vectors with a large dot product, whatever their words.
//!
//! The model is three files in one folder: `config.json`, `tokenizer.json` and
//! `model.safetensors`, as Hugging Face gives them.

use std::path::{Path, PathBuf};

use candle_core::{D, Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config, DTYPE};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

/// The length of each vector.
pub const DIMENSIONS: usize = 384;
/// Tokens of a text that the model reads; the rest is cut off.
const MAX_TOKENS: usize = 256;
/// What `bge` models put before a search, so that a short question lands near the passages
/// that answer it.
const QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
const MODEL_FOLDER: &str = ".local/share/crownos/models/bge-small-en-v1.5";

#[derive(Debug, thiserror::Error)]
pub enum EmbedError {
    #[error("cannot read the model file {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("the model configuration is not valid: {0}")]
    Config(#[from] serde_json::Error),
    #[error("the tokenizer failed: {0}")]
    Tokenizer(String),
    #[error("the model failed: {0}")]
    Model(#[from] candle_core::Error),
}

/// The model folder in the home folder.
pub fn default_model_folder() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(MODEL_FOLDER))
}

pub struct Embedder {
    model: BertModel,
    tokenizer: Tokenizer,
    device: Device,
}

impl Embedder {
    pub fn load(folder: &Path) -> Result<Self, EmbedError> {
        let read = |name: &str| {
            let path = folder.join(name);
            std::fs::read_to_string(&path).map_err(|source| EmbedError::Read { path, source })
        };
        let config: Config = serde_json::from_str(&read("config.json")?)?;
        let mut tokenizer = Tokenizer::from_file(folder.join("tokenizer.json"))
            .map_err(|error| EmbedError::Tokenizer(error.to_string()))?;
        tokenizer.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::BatchLongest,
            ..PaddingParams::default()
        }));
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: MAX_TOKENS,
                ..TruncationParams::default()
            }))
            .map_err(|error| EmbedError::Tokenizer(error.to_string()))?;
        let device = Device::Cpu;
        let weights = folder.join("model.safetensors");
        // The weights file is only read, and nothing else writes it while the model is loaded.
        let variables = unsafe { VarBuilder::from_mmaped_safetensors(&[weights], DTYPE, &device)? };
        let model = BertModel::load(variables, &config)?;
        Ok(Self {
            model,
            tokenizer,
            device,
        })
    }

    /// One unit-length vector for each passage.
    pub fn passages(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.embed(texts.iter().map(|text| (*text).to_owned()).collect())
    }

    /// The unit-length vector of a search.
    pub fn query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let mut vectors = self.embed(vec![format!("{QUERY_PREFIX}{text}")])?;
        Ok(vectors.pop().unwrap_or_default())
    }

    /// `bge` takes the first token's output as the meaning of the whole text, then makes it
    /// unit length so that a dot product is the cosine.
    fn embed(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, EmbedError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let encodings = self
            .tokenizer
            .encode_batch(texts, true)
            .map_err(|error| EmbedError::Tokenizer(error.to_string()))?;
        let rows = |pick: fn(&tokenizers::Encoding) -> &[u32]| -> Result<Tensor, EmbedError> {
            let rows = encodings
                .iter()
                .map(|encoding| Tensor::new(pick(encoding), &self.device))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Tensor::stack(&rows, 0)?)
        };
        let ids = rows(tokenizers::Encoding::get_ids)?;
        let mask = rows(tokenizers::Encoding::get_attention_mask)?;
        let types = ids.zeros_like()?;
        let output = self.model.forward(&ids, &types, Some(&mask))?;
        let first = output.i((.., 0))?;
        let length = first.sqr()?.sum_keepdim(D::Minus1)?.sqrt()?;
        Ok(first.broadcast_div(&length)?.to_vec2::<f32>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(left: &[f32], right: &[f32]) -> f32 {
        left.iter().zip(right).map(|(a, b)| a * b).sum()
    }

    /// Runs only where the model is downloaded.
    #[test]
    fn near_meanings_score_higher() -> Result<(), EmbedError> {
        let Some(folder) = default_model_folder().filter(|folder| folder.exists()) else {
            return Ok(());
        };
        let embedder = Embedder::load(&folder)?;
        let passages = embedder.passages(&[
            "Invoice from the dental clinic: cleaning and check-up, amount due 120 euros",
            "fn main() { println!(\"hello world\"); }",
        ])?;
        let query = embedder.query("dentist bill")?;
        assert_eq!(query.len(), DIMENSIONS);
        assert!(dot(&query, &passages[0]) > dot(&query, &passages[1]));
        Ok(())
    }
}
