//! The local topic model: a small sentence-embedding model of the BERT
//! family, run on this computer with candle. It turns a card's text, and
//! each topic's name and description, into vectors whose closeness says how
//! well a topic fits a card (topic_scoring.rs). Nothing is sent anywhere,
//! and the model only ever produces vectors: a card's text is never written
//! by it.
//!
//! A model folder holds `config.json` (the BERT configuration),
//! `tokenizer.json`, the weights, and `topic-model.json` (how the model
//! pools and what it expects before a text; see [`ModelSpec`]). The weights
//! are `model.safetensors` at full precision, or `model.q8.safetensors`,
//! where every matrix is stored in 8 bits a row ([`quantize_8bit`]) and
//! restored to full precision when the model loads.

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use tokenizers::{Tokenizer, TruncationParams};

/// How a model turns its token vectors into one vector for the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pooling {
    /// The average of the text's token vectors.
    Mean,
    /// The vector of the first token.
    Cls,
}

/// What a model expects: its pooling, the longest text it reads (in
/// tokens; the rest of a longer text is cut), and the words it was trained
/// to see before a query (a card) and before a passage (a topic).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct ModelSpec {
    pub pooling: Pooling,
    pub max_tokens: usize,
    #[serde(default)]
    pub query_prefix: String,
    #[serde(default)]
    pub passage_prefix: String,
}

/// How a model's scores become topics (topic_scoring.rs), calibrated for the
/// model on the labelled cards (examples/topic_eval.rs).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct Calibration {
    /// Temperature of the softmax over a card's similarities to the topics.
    pub temperature: f32,
    /// The probability at which the most probable topic is assigned.
    pub threshold: f32,
    /// Tagged cards consulted, nearest first.
    pub neighbours: usize,
    /// Taken from a tagged card's similarity before it is weighed against
    /// the topics' own (topic_scoring.rs).
    pub neighbour_offset: f32,
    /// Added to a topic's similarity when the card names it.
    #[serde(default)]
    pub name_bonus: f32,
    /// Whether a card is compared with its subject's topics or only with its
    /// module's.
    #[serde(default)]
    pub scope: Scope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    Subject,
    Module,
}

/// A model folder's `topic-model.json`: the model's name (it identifies the
/// vectors computed with it), how it reads a text, and its calibration.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModelFile {
    pub name: String,
    #[serde(flatten)]
    pub spec: ModelSpec,
    pub calibration: Calibration,
}

impl ModelFile {
    pub fn read(dir: &Path) -> Result<Self, String> {
        let path = dir.join(SPEC_FILE);
        serde_json::from_slice(&std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?).map_err(|e| format!("{}: {e}", path.display()))
    }
}

pub const SPEC_FILE: &str = "topic-model.json";
pub const WEIGHTS: &str = "model.safetensors";
pub const WEIGHTS_8BIT: &str = "model.q8.safetensors";

/// Texts embedded at once.
const BATCH: usize = 16;

pub struct TopicModel {
    bert: BertModel,
    tokenizer: Tokenizer,
    spec: ModelSpec,
    pad_id: u32,
    device: Device,
}

impl TopicModel {
    /// Loads the model in `dir` as its `topic-model.json` describes it,
    /// preferring the 8-bit weights when both are there.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let spec_path = dir.join(SPEC_FILE);
        let spec: ModelSpec = serde_json::from_slice(&std::fs::read(&spec_path).map_err(|e| format!("{}: {e}", spec_path.display()))?)
            .map_err(|e| format!("{}: {e}", spec_path.display()))?;
        let weights = if dir.join(WEIGHTS_8BIT).exists() { dir.join(WEIGHTS_8BIT) } else { dir.join(WEIGHTS) };
        Self::load_with(dir, &weights, spec)
    }

    /// Loads the model in `dir` with the weights in `weights` (full
    /// precision or 8-bit, by name) and the given spec.
    pub fn load_with(dir: &Path, weights: &Path, spec: ModelSpec) -> Result<Self, String> {
        let device = Device::Cpu;
        let config_path = dir.join("config.json");
        let config: Config = serde_json::from_slice(&std::fs::read(&config_path).map_err(|e| format!("{}: {e}", config_path.display()))?)
            .map_err(|e| format!("{}: {e}", config_path.display()))?;
        let mut tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| format!("tokenizer.json: {e}"))?;
        tokenizer
            .with_truncation(Some(TruncationParams { max_length: spec.max_tokens, ..Default::default() }))
            .map_err(|e| format!("tokenizer truncation: {e}"))?;
        tokenizer.with_padding(None);
        let pad_id = ["[PAD]", "<pad>"].iter().find_map(|t| tokenizer.token_to_id(t)).unwrap_or(0);

        let tensors = load_weights(weights, &device)?;
        let vb = VarBuilder::from_tensors(tensors, DType::F32, &device);
        let bert = BertModel::load(vb, &config).map_err(|e| format!("{}: {e}", weights.display()))?;
        Ok(Self { bert, tokenizer, spec, pad_id, device })
    }

    pub fn spec(&self) -> &ModelSpec {
        &self.spec
    }

    /// Vectors for cards: each text read after the model's query prefix.
    pub fn embed_queries(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.embed(texts.iter().map(|t| format!("{}{t}", self.spec.query_prefix)).collect())
    }

    /// Vectors for topics: each text read after the model's passage prefix.
    pub fn embed_passages(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.embed(texts.iter().map(|t| format!("{}{t}", self.spec.passage_prefix)).collect())
    }

    /// One unit vector a text, in the order given. Texts of similar length
    /// are run together, so little of a batch is padding.
    fn embed(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, String> {
        let encodings = self.tokenizer.encode_batch(texts, true).map_err(|e| format!("tokenizing: {e}"))?;
        let mut order: Vec<usize> = (0..encodings.len()).collect();
        order.sort_by_key(|&i| encodings[i].get_ids().len());
        let mut vectors = vec![Vec::new(); encodings.len()];
        for batch in order.chunks(BATCH) {
            let longest = batch.iter().map(|&i| encodings[i].get_ids().len()).max().unwrap_or(0).max(1);
            let mut ids = Vec::with_capacity(batch.len() * longest);
            let mut mask = Vec::with_capacity(batch.len() * longest);
            for &i in batch {
                let own = encodings[i].get_ids();
                ids.extend_from_slice(own);
                ids.extend(std::iter::repeat_n(self.pad_id, longest - own.len()));
                mask.extend(std::iter::repeat_n(1u32, own.len()));
                mask.extend(std::iter::repeat_n(0u32, longest - own.len()));
            }
            let shape = (batch.len(), longest);
            let ids = Tensor::from_vec(ids, shape, &self.device).map_err(|e| e.to_string())?;
            let mask = Tensor::from_vec(mask, shape, &self.device).map_err(|e| e.to_string())?;
            let types = ids.zeros_like().map_err(|e| e.to_string())?;
            let hidden = self.bert.forward(&ids, &types, Some(&mask)).map_err(|e| e.to_string())?;
            let pooled = pool(&hidden, &mask, self.spec.pooling).map_err(|e| e.to_string())?;
            for (row, &i) in pooled.into_iter().zip(batch) {
                vectors[i] = normalised(row);
            }
        }
        Ok(vectors)
    }
}

/// One vector a text from the token vectors `hidden` [batch, tokens, dims].
fn pool(hidden: &Tensor, mask: &Tensor, pooling: Pooling) -> candle_core::Result<Vec<Vec<f32>>> {
    let pooled = match pooling {
        Pooling::Cls => hidden.narrow(1, 0, 1)?.squeeze(1)?,
        Pooling::Mean => {
            let mask = mask.to_dtype(DType::F32)?.unsqueeze(2)?;
            let summed = hidden.broadcast_mul(&mask)?.sum(1)?;
            let counts = mask.sum(1)?.clamp(1.0, f64::MAX)?;
            summed.broadcast_div(&counts)?
        }
    };
    pooled.to_vec2::<f32>()
}

fn normalised(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

/// Suffix of the tensor holding a row's scale in 8-bit weights.
const SCALE: &str = ".q8scale";

/// The weights in `path` at full precision: an 8-bit file's matrices are
/// restored row by row (each byte less 128, times its row's scale).
fn load_weights(path: &Path, device: &Device) -> Result<HashMap<String, Tensor>, String> {
    let tensors = candle_core::safetensors::load(path, device).map_err(|e| format!("{}: {e}", path.display()))?;
    let restore = || -> candle_core::Result<HashMap<String, Tensor>> {
        let mut out = HashMap::new();
        for (name, tensor) in &tensors {
            if name.ends_with(SCALE) {
                continue;
            }
            let restored = match (tensor.dtype(), tensors.get(&format!("{name}{SCALE}"))) {
                (DType::U8, Some(scale)) => (tensor.to_dtype(DType::F32)? - 128.0)?.broadcast_mul(&scale.unsqueeze(1)?)?,
                (DType::F32, _) => tensor.clone(),
                _ => tensor.to_dtype(DType::F32)?,
            };
            out.insert(name.clone(), restored);
        }
        Ok(out)
    };
    restore().map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes `src`'s weights to `dst` with every matrix in 8 bits a row: each
/// row is scaled so its largest magnitude is 127, rounded, and stored plus
/// 128 as bytes, with the row's scale beside it. Vectors (biases, layer
/// norms) stay at full precision. The same input always gives the same file.
pub fn quantize_8bit(src: &Path, dst: &Path) -> Result<(), String> {
    let device = Device::Cpu;
    let tensors = candle_core::safetensors::load(src, &device).map_err(|e| format!("{}: {e}", src.display()))?;
    let quantize = || -> candle_core::Result<HashMap<String, Tensor>> {
        let mut out = HashMap::new();
        for (name, tensor) in tensors {
            let tensor = tensor.to_dtype(DType::F32)?;
            if tensor.rank() != 2 {
                out.insert(name, tensor);
                continue;
            }
            let (rows, cols) = tensor.dims2()?;
            let data = tensor.to_vec2::<f32>()?;
            let mut bytes = Vec::with_capacity(rows * cols);
            let mut scales = Vec::with_capacity(rows);
            for row in &data {
                let max = row.iter().fold(0f32, |m, x| m.max(x.abs()));
                let scale = if max > 0.0 { max / 127.0 } else { 1.0 };
                scales.push(scale);
                bytes.extend(row.iter().map(|x| ((x / scale).round().clamp(-127.0, 127.0) + 128.0) as u8));
            }
            out.insert(format!("{name}{SCALE}"), Tensor::from_vec(scales, rows, &device)?);
            out.insert(name, Tensor::from_vec(bytes, (rows, cols), &device)?);
        }
        Ok(out)
    };
    let out = quantize().map_err(|e| format!("{}: {e}", src.display()))?;
    candle_core::safetensors::save(&out, dst).map_err(|e| format!("{}: {e}", dst.display()))
}

/// The cosine of two unit vectors.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
