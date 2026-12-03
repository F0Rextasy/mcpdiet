use anyhow::Result;
use tiktoken_rs::{o200k_base, CoreBPE};

use crate::mcp::ToolInfo;

pub struct TokenCounter {
    bpe: CoreBPE,
}

impl TokenCounter {
    pub fn new() -> Result<Self> {
        Ok(Self { bpe: o200k_base()? })
    }

    pub fn count_str(&self, text: &str) -> usize {
        self.bpe.encode_ordinary(text).len()
    }

    pub fn count_tools(&self, tools: &[ToolInfo]) -> Result<usize> {
        let serialized = serde_json::to_string(tools)?;
        Ok(self.count_str(&serialized))
    }
}

pub fn estimate_session_cost(tokens_per_turn: usize, turns: u64, price_per_1m: f64) -> f64 {
    let total_tokens = (tokens_per_turn as f64) * (turns as f64);
    (total_tokens / 1_000_000.0) * price_per_1m
}

pub fn savings_pct(before: usize, after: usize) -> f64 {
    if before == 0 {
        return 0.0;
    }
    let saved = before.saturating_sub(after) as f64;
    (saved / before as f64) * 100.0
}
