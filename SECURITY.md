# Security Policy

## Supported Versions

| Version | Supported |
|---|---|
| `0.2.x` | Yes |
| `< 0.2.0` | No |

## Security Invariants

1. **Zero secret copying:** `mcpdiet compile` never writes `env` variables or HTTP `headers` from your MCP config into `SKILL.md` or `.mcpdiet-manifest.json`.
2. **Private vault permissions:** `mcpdiet apply` stores moved server configs in `~/.config/mcpdiet/servers.json` with `0600` permissions on Unix.
3. **Untrusted project protection:** Project-local `./.mcp.json` and `./mcp.json` files are never executed automatically without `--trust-project` or an explicit `--config` path.
4. **Prompt & YAML injection hardening:** All server names, tool names, and descriptions written to `SKILL.md` are sanitized and YAML-escaped.
5. **Safe HTTP defaults:** Redirects are disabled (`redirect::Policy::none()`), URL credentials and query strings are stripped from logs/errors, and stdio/HTTP response sizes are bounded.

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories at:
https://github.com/F0Rextasy/mcpdiet/security/advisories/new

Include reproduction steps, affected version, and OS details. We aim to acknowledge reports within 48 hours.
