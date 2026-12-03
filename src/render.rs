use serde::Serialize;

use crate::tokens::{estimate_session_cost, savings_pct};

#[derive(Debug, Clone, Serialize)]
pub struct ServerAuditRow {
    pub server: String,
    pub tools: usize,
    pub raw_tokens: usize,
    pub session_cost_usd: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditReport {
    pub config_path: String,
    pub turns: u64,
    pub price_per_1m: f64,
    pub servers: Vec<ServerAuditRow>,
    pub total_tools: usize,
    pub total_raw_tokens: usize,
    pub compiled_skill_tokens: usize,
    pub savings_percent: f64,
    pub raw_session_cost_usd: f64,
    pub diet_session_cost_usd: f64,
}

impl AuditReport {
    pub fn build(
        config_path: String,
        rows: Vec<ServerAuditRow>,
        compiled_skill_tokens: usize,
        turns: u64,
        price_per_1m: f64,
    ) -> Self {
        let total_tools: usize = rows.iter().map(|r| r.tools).sum();
        let total_raw_tokens: usize = rows.iter().map(|r| r.raw_tokens).sum();
        let raw_session_cost_usd = estimate_session_cost(total_raw_tokens, turns, price_per_1m);
        let diet_session_cost_usd =
            estimate_session_cost(compiled_skill_tokens, turns, price_per_1m);
        let savings_percent = savings_pct(total_raw_tokens, compiled_skill_tokens);

        Self {
            config_path,
            turns,
            price_per_1m,
            servers: rows,
            total_tools,
            total_raw_tokens,
            compiled_skill_tokens,
            savings_percent,
            raw_session_cost_usd,
            diet_session_cost_usd,
        }
    }
}

pub fn format_audit_table(report: &AuditReport) -> String {
    let mut out = String::new();
    out.push_str("mcpdiet audit (o200k_base)\n");
    out.push_str(&format!("Config: {}\n\n", report.config_path));
    out.push_str(&format!(
        "  {:<22} {:>6} {:>14} {:>16}\n",
        "Server",
        "Tools",
        "Schema Tokens",
        format!("{}-Turn Cost", report.turns)
    ));
    out.push_str("  --------------------------------------------------------------\n");

    for row in &report.servers {
        if let Some(err) = &row.error {
            out.push_str(&format!(
                "  {:<22} {:>6}   ERROR: {}\n",
                row.server, "-", err
            ));
        } else {
            out.push_str(&format!(
                "  {:<22} {:>6} {:>14} {:>15}\n",
                row.server,
                row.tools,
                fmt_num(row.raw_tokens),
                format!("${:.2}", row.session_cost_usd)
            ));
        }
    }

    out.push_str("  --------------------------------------------------------------\n");
    out.push_str(&format!(
        "  {:<22} {:>6} {:>14} {:>15}\n",
        "TOTAL (Raw MCP)",
        report.total_tools,
        fmt_num(report.total_raw_tokens),
        format!("${:.2}", report.raw_session_cost_usd)
    ));
    out.push_str(&format!(
        "  {:<22} {:>6} {:>14} {:>15}  (-{:.1}%)\n",
        "After mcpdiet SKILL",
        report.total_tools,
        fmt_num(report.compiled_skill_tokens),
        format!("${:.2}", report.diet_session_cost_usd),
        report.savings_percent
    ));
    out.push_str("\nRun `mcpdiet compile` to write SKILL.md and .mcpdiet-manifest.json.\n");
    out
}

pub fn format_bench_markdown(report: &AuditReport) -> String {
    let mut out = String::new();
    out.push_str("| Metric | Raw MCP (`mcp.json`) | After `mcpdiet` | Reduction |\n");
    out.push_str("|---|---:|---:|---:|\n");
    out.push_str(&format!(
        "| Configured Servers | {} | {} | 0% |\n",
        report.servers.len(),
        report.servers.len()
    ));
    out.push_str(&format!(
        "| Available Tools | {} | {} | 0% |\n",
        report.total_tools, report.total_tools
    ));
    out.push_str(&format!(
        "| Prompt Context Tokens (`o200k_base`) | {} | {} | **-{:.1}%** |\n",
        fmt_num(report.total_raw_tokens),
        fmt_num(report.compiled_skill_tokens),
        report.savings_percent
    ));
    out.push_str(&format!(
        "| Est. {}-Turn Session Input Cost (@${:.2}/1M) | ${:.2} | ${:.2} | **-{:.1}%** |\n",
        report.turns,
        report.price_per_1m,
        report.raw_session_cost_usd,
        report.diet_session_cost_usd,
        report.savings_percent
    ));
    out
}

fn fmt_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}
