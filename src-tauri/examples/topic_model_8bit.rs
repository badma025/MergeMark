//! Stores a topic model's matrices in 8 bits a row
//! (`topic_model::quantize_8bit`), as the build does for the model it
//! bundles (`scripts/fetch-topic-model.sh`). The same input always gives the
//! same file.
//!
//! ```text
//! cargo run --example topic_model_8bit -- <model.safetensors> <model.q8.safetensors>
//! ```

use mergemark_lib::topic_model::quantize_8bit;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [src, dst] = args.as_slice() else {
        eprintln!("usage: topic_model_8bit <model.safetensors> <model.q8.safetensors>");
        std::process::exit(2);
    };
    if let Err(e) = quantize_8bit(Path::new(src), Path::new(dst)) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
