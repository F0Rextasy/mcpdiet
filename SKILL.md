---
name: mcpdiet
description: Put bloated MCP servers on a diet with the mcpdiet Rust CLI. Use when auditing MCP context token waste, compiling mcp.json into a compact SKILL.md + offline manifest, inspecting a single tool schema offline, or executing MCP tools with JSON field filtering and byte-budget truncation.
license: MIT
---

# mcpdiet Skill

Use `mcpdiet` to stop raw MCP server tool schemas and unfiltered JSON responses from consuming your context window.

## Install

```bash
cargo install mcpdiet
```

Or download a prebuilt binary from https://github.com/F0Rextasy/mcpdiet/releases.

## Core Commands

```bash
# 1. Measure exact o200k_base token waste and 50-turn cost across configured MCP servers
mcpdiet audit

# 2. Compile mcp.json into a compact SKILL.md + offline .mcpdiet-manifest.json
#    (env secrets and HTTP auth headers are NEVER copied out of mcp.json)
mcpdiet compile --out ./.agents/skills/mcpdiet

# 3. Inspect a single tool's full JSON schema offline (0ms server boot)
mcpdiet describe <server> <tool>

# 4. Run a tool on demand with typed args, nested JSON field selection, and byte-budget cap
mcpdiet run <server> <tool> --arg query="is:open" --fields id,title,user.login --max-bytes 4096

# 5. Export a Markdown Before/After benchmark table
mcpdiet bench --format markdown
```

## Workflow for Coding Agents

1. When a user reports high context usage, slow prompts, or too many MCP servers, run `mcpdiet audit` first to show exact `o200k_base` token counts.
2. Run `mcpdiet compile --out ./.agents/skills/mcpdiet` to generate a lightweight progressive-disclosure skill file for the user's servers.
3. When calling a compiled tool, run `mcpdiet describe <server> <tool>` first if you are unsure of parameter names, then call `mcpdiet run <server> <tool>` with `--fields` and `--max-bytes` so large responses do not flood context.
4. Never copy or print secrets from `mcp.json`; `mcpdiet` reads them directly from the original config at execution time.

## License

MIT.
