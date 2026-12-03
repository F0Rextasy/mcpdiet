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

/// Uncached session input token cost (all turns billed at full input rate).
pub fn estimate_session_cost(tokens_per_turn: usize, turns: u64, price_per_1m: f64) -> f64 {
    let total_tokens = (tokens_per_turn as f64) * (turns as f64);
    (total_tokens / 1_000_000.0) * price_per_1m
}

/// Session input cost accounting for prompt caching:
/// Turn 1 is billed at 1.0x; turns 2..=turns bill `cache_hit` at 0.1x and `(1 - cache_hit)` at 1.0x.
pub fn estimate_cached_session_cost(
    tokens_per_turn: usize,
    turns: u64,
    price_per_1m: f64,
    cache_hit: f64,
) -> f64 {
    if turns == 0 {
        return 0.0;
    }
    let hit = cache_hit.clamp(0.0, 1.0);
    let effective_turns = 1.0 + (turns.saturating_sub(1) as f64) * ((1.0 - hit) + hit * 0.1);
    ((tokens_per_turn as f64) * effective_turns / 1_000_000.0) * price_per_1m
}

/// Signed token savings percentage: positive means reduction (e.g. +85.2 -> -85.2% tokens),
/// negative means the compiled output is larger than raw schemas.
pub fn savings_pct(before: usize, after: usize) -> f64 {
    if before == 0 {
        return 0.0;
    }
    ((before as f64 - after as f64) / before as f64) * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_savings_pct_handles_increase_and_reduction() {
        assert!((savings_pct(1000, 150) - 85.0).abs() < 1e-6);
        assert!((savings_pct(100, 150) - (-50.0)).abs() < 1e-6);
        assert_eq!(savings_pct(0, 100), 0.0);
    }

    #[test]
    fn cached_cost_is_lower_than_uncached_when_cache_hit_positive() {
        let uncached = estimate_session_cost(10_000, 50, 3.0);
        let cached = estimate_cached_session_cost(10_000, 50, 3.0, 0.9);
        assert!(cached < uncached);
        assert!((uncached - 1.50).abs() < 1e-6);
        // 1 + 49 * (0.1 + 0.09) = 10.31 effective turns => ~0.3093 USD
        assert!((cached - 0.3093).abs() < 1e-4);
    }
}
