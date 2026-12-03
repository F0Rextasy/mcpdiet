use std::env;
use std::io::IsTerminal;

use serde::Serialize;

use crate::tokens::{estimate_cached_session_cost, estimate_session_cost, savings_pct};

pub const DEFAULT_CONTEXT_WINDOW: usize = 200_000;

pub fn context_window_pct(tokens: usize, window: usize) -> f64 {
    if window == 0 {
        return 0.0;
    }
    (tokens as f64 / window as f64) * 100.0
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerAuditRow {
    pub server: String,
    pub tools: usize,
    pub raw_tokens: usize,
    pub context_window_percent: f64,
    pub session_cost_usd: f64,
    pub cached_session_cost_usd: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditReport {
    pub config_path: String,
    pub turns: u64,
    pub price_per_1m: f64,
    pub cache_hit: f64,
    pub context_window_tokens: usize,
    pub servers: Vec<ServerAuditRow>,
    pub total_tools: usize,
    pub total_raw_tokens: usize,
    pub raw_context_window_percent: f64,
    pub compiled_skill_tokens: usize,
    pub diet_context_window_percent: f64,
    pub savings_percent: f64,
    pub raw_session_cost_usd: f64,
    pub diet_session_cost_usd: f64,
    pub raw_cached_session_cost_usd: f64,
    pub diet_cached_session_cost_usd: f64,
}

impl AuditReport {
    pub fn build(
        config_path: String,
        rows: Vec<ServerAuditRow>,
        compiled_skill_tokens: usize,
        turns: u64,
        price_per_1m: f64,
        cache_hit: f64,
    ) -> Self {
        let context_window_tokens = DEFAULT_CONTEXT_WINDOW;
        let total_tools: usize = rows.iter().map(|r| r.tools).sum();
        let total_raw_tokens: usize = rows.iter().map(|r| r.raw_tokens).sum();
        let raw_context_window_percent =
            context_window_pct(total_raw_tokens, context_window_tokens);
        let diet_context_window_percent =
            context_window_pct(compiled_skill_tokens, context_window_tokens);
        let raw_session_cost_usd = estimate_session_cost(total_raw_tokens, turns, price_per_1m);
        let diet_session_cost_usd =
            estimate_session_cost(compiled_skill_tokens, turns, price_per_1m);
        let effective_cache = if cache_hit > 0.0 { cache_hit } else { 0.9 };
        let raw_cached_session_cost_usd =
            estimate_cached_session_cost(total_raw_tokens, turns, price_per_1m, effective_cache);
        let diet_cached_session_cost_usd = estimate_cached_session_cost(
            compiled_skill_tokens,
            turns,
            price_per_1m,
            effective_cache,
        );
        let savings_percent = savings_pct(total_raw_tokens, compiled_skill_tokens);

        Self {
            config_path,
            turns,
            price_per_1m,
            cache_hit,
            context_window_tokens,
            servers: rows,
            total_tools,
            total_raw_tokens,
            raw_context_window_percent,
            compiled_skill_tokens,
            diet_context_window_percent,
            savings_percent,
            raw_session_cost_usd,
            diet_session_cost_usd,
            raw_cached_session_cost_usd,
            diet_cached_session_cost_usd,
        }
    }
}

fn use_ansi_color() -> bool {
    env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
}

struct Palette {
    bold: &'static str,
    dim: &'static str,
    vermilion: &'static str,
    emerald: &'static str,
    reset: &'static str,
}

impl Palette {
    fn detect() -> Self {
        if use_ansi_color() {
            Self {
                bold: "\x1b[1m",
                dim: "\x1b[2m",
                vermilion: "\x1b[38;2;217;56;30m",
                emerald: "\x1b[38;2;15;123;69m",
                reset: "\x1b[0m",
            }
        } else {
            Self {
                bold: "",
                dim: "",
                vermilion: "",
                emerald: "",
                reset: "",
            }
        }
    }
}

pub fn format_delta_pct(savings_percent: f64) -> String {
    if savings_percent >= 0.0 {
        format!("-{:.1}%", savings_percent)
    } else {
        format!("+{:.1}%", -savings_percent)
    }
}

pub fn format_audit_table(report: &AuditReport) -> String {
    let p = Palette::detect();
    let mut out = String::new();
    let cost_label = if report.cache_hit > 0.0 {
        format!(
            "{}-Turn ({:.0}% cache)",
            report.turns,
            report.cache_hit * 100.0
        )
    } else {
        format!("{}-Turn Cost", report.turns)
    };

    out.push_str(&format!(
        "{}mcpdiet audit{} (o200k_base)\n",
        p.bold, p.reset
    ));
    out.push_str(&format!("Config: {}\n\n", report.config_path));
    out.push_str(&format!(
        "  {}{:<22} {:>6} {:>14} {:>10} {:>16}{}\n",
        p.bold, "Server", "Tools", "Schema Tokens", "% 200k Ctx", cost_label, p.reset
    ));
    out.push_str(&format!(
        "  {}------------------------------------------------------------------------{}\n",
        p.dim, p.reset
    ));

    for row in &report.servers {
        if let Some(err) = &row.error {
            out.push_str(&format!(
                "  {:<22} {:>6}   {}ERROR: {}{}\n",
                row.server, "-", p.vermilion, err, p.reset
            ));
        } else {
            let cost = if report.cache_hit > 0.0 {
                row.cached_session_cost_usd
            } else {
                row.session_cost_usd
            };
            out.push_str(&format!(
                "  {:<22} {:>6} {:>14} {:>10} {:>16}\n",
                row.server,
                row.tools,
                fmt_num(row.raw_tokens),
                format!("{:.2}%", row.context_window_percent),
                format!("${:.2}", cost)
            ));
        }
    }

    let (raw_cost, diet_cost) = if report.cache_hit > 0.0 {
        (
            report.raw_cached_session_cost_usd,
            report.diet_cached_session_cost_usd,
        )
    } else {
        (report.raw_session_cost_usd, report.diet_session_cost_usd)
    };
    let delta_str = format_delta_pct(report.savings_percent);
    let delta_color = if report.savings_percent >= 0.0 {
        p.emerald
    } else {
        p.vermilion
    };

    out.push_str(&format!(
        "  {}------------------------------------------------------------------------{}\n",
        p.dim, p.reset
    ));
    out.push_str(&format!(
        "  {}{:<22}{} {:>6} {}{:>14}{} {:>10} {:>16}\n",
        p.bold,
        "TOTAL (Raw MCP)",
        p.reset,
        report.total_tools,
        p.vermilion,
        fmt_num(report.total_raw_tokens),
        p.reset,
        format!("{:.2}%", report.raw_context_window_percent),
        format!("${:.2}", raw_cost)
    ));
    out.push_str(&format!(
        "  {}{:<22}{} {:>6} {}{:>14}{} {:>10} {:>16}  {}({}){}\n",
        p.bold,
        "After mcpdiet SKILL",
        p.reset,
        report.total_tools,
        p.emerald,
        fmt_num(report.compiled_skill_tokens),
        p.reset,
        format!("{:.2}%", report.diet_context_window_percent),
        format!("${:.2}", diet_cost),
        delta_color,
        delta_str,
        p.reset
    ));

    let note_hit = if report.cache_hit > 0.0 {
        report.cache_hit * 100.0
    } else {
        90.0
    };
    out.push_str(&format!(
        "\n  {}Cost note: uncached ${:.2} -> ${:.2} | with {:.0}% prompt cache (0.1x reads): ${:.2} -> ${:.2}{}\n",
        p.dim,
        report.raw_session_cost_usd,
        report.diet_session_cost_usd,
        note_hit,
        report.raw_cached_session_cost_usd,
        report.diet_cached_session_cost_usd,
        p.reset
    ));
    out.push_str("Run `mcpdiet apply` to move heavy servers to ~/.config/mcpdiet/servers.json + write SKILL.md.\n");
    out
}

pub fn format_bench_markdown(report: &AuditReport) -> String {
    let delta_str = format_delta_pct(report.savings_percent);
    let cache_pct = if report.cache_hit > 0.0 {
        report.cache_hit * 100.0
    } else {
        90.0
    };
    let mut out = String::new();

    if report.servers.len() > 1 {
        out.push_str(&format!(
            "| Server | Tools | Schema Tokens (`o200k_base`) | % of 200k Context | {}-Turn Uncached | {}-Turn ({:.0}% Cache) |\n",
            report.turns, report.turns, cache_pct
        ));
        out.push_str("|---|---:|---:|---:|---:|---:|\n");
        for row in &report.servers {
            if let Some(err) = &row.error {
                out.push_str(&format!(
                    "| `{}` | - | ERROR: {} | - | - | - |\n",
                    row.server, err
                ));
            } else {
                out.push_str(&format!(
                    "| `{}` | {} | {} | {:.2}% | ${:.2} | ${:.2} |\n",
                    row.server,
                    row.tools,
                    fmt_num(row.raw_tokens),
                    row.context_window_percent,
                    row.session_cost_usd,
                    row.cached_session_cost_usd
                ));
            }
        }
        out.push('\n');
    }

    out.push_str("| Metric | Raw MCP (`mcp.json`) | After `mcpdiet` | Delta |\n");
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
        "| Prompt Context Tokens (`o200k_base`) | {} | {} | **{}** |\n",
        fmt_num(report.total_raw_tokens),
        fmt_num(report.compiled_skill_tokens),
        delta_str
    ));
    out.push_str(&format!(
        "| 200k Context Consumed Before Turn 1 | {:.2}% | {:.2}% | **{}** |\n",
        report.raw_context_window_percent, report.diet_context_window_percent, delta_str
    ));
    out.push_str(&format!(
        "| Est. {}-Turn Uncached Cost (@${:.2}/1M) | ${:.2} | ${:.2} | **{}** |\n",
        report.turns,
        report.price_per_1m,
        report.raw_session_cost_usd,
        report.diet_session_cost_usd,
        delta_str
    ));
    out.push_str(&format!(
        "| Est. {}-Turn Cost ({:.0}% Prompt Cache, 0.1x reads) | ${:.2} | ${:.2} | **{}** |\n",
        report.turns,
        cache_pct,
        report.raw_cached_session_cost_usd,
        report.diet_cached_session_cost_usd,
        delta_str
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_delta_pct_renders_signed_deltas() {
        assert_eq!(format_delta_pct(85.2), "-85.2%");
        assert_eq!(format_delta_pct(-12.5), "+12.5%");
        assert_eq!(format_delta_pct(0.0), "-0.0%");
    }

    #[test]
    fn audit_table_aligns_cost_column_and_includes_cache_note() {
        let report = AuditReport::build(
            "mcp.json".to_string(),
            vec![ServerAuditRow {
                server: "github".to_string(),
                tools: 30,
                raw_tokens: 4973,
                context_window_percent: context_window_pct(4973, DEFAULT_CONTEXT_WINDOW),
                session_cost_usd: 0.75,
                cached_session_cost_usd: 0.15,
                error: None,
            }],
            737,
            50,
            3.0,
            0.0,
        );
        let table = format_audit_table(&report);
        assert!(table.contains("Cost note: uncached"));
        assert!(table.contains("prompt cache"));
        // Verify header and data cost columns end at the exact same column index (ignoring ANSI)
        let lines: Vec<&str> = table.lines().collect();
        let hdr = lines.iter().find(|l| l.contains("50-Turn Cost")).unwrap();
        let row = lines.iter().find(|l| l.contains("github")).unwrap();
        assert_eq!(hdr.len(), row.len());
    }

    #[test]
    fn bench_markdown_includes_multi_server_table_and_context_pct() {
        let report = AuditReport::build(
            "realistic".to_string(),
            vec![
                ServerAuditRow {
                    server: "github".to_string(),
                    tools: 26,
                    raw_tokens: 3687,
                    context_window_percent: context_window_pct(3687, DEFAULT_CONTEXT_WINDOW),
                    session_cost_usd: 0.55,
                    cached_session_cost_usd: 0.11,
                    error: None,
                },
                ServerAuditRow {
                    server: "postgres".to_string(),
                    tools: 9,
                    raw_tokens: 861,
                    context_window_percent: context_window_pct(861, DEFAULT_CONTEXT_WINDOW),
                    session_cost_usd: 0.13,
                    cached_session_cost_usd: 0.03,
                    error: None,
                },
            ],
            1200,
            50,
            3.0,
            0.0,
        );
        let md = format_bench_markdown(&report);
        assert!(md.contains("| `github` | 26 | 3,687 | 1.84% |"));
        assert!(md.contains("| `postgres` | 9 | 861 | 0.43% |"));
        assert!(md.contains("200k Context Consumed Before Turn 1"));
    }
}
