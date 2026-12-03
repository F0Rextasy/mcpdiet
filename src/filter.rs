use anyhow::{anyhow, Result};
use serde_json::{Map, Value};

/// Parse a `key=value` CLI argument into `(key, typed JSON value)`.
pub fn parse_kv_arg(raw: &str) -> Result<(String, Value)> {
    let (key, val) = raw
        .split_once('=')
        .ok_or_else(|| anyhow!("Invalid --arg '{}': expected key=value", raw))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(anyhow!("Invalid --arg '{}': empty key", raw));
    }
    let parsed = match val {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" => Value::Null,
        _ => {
            if let Ok(n) = val.parse::<i64>() {
                Value::Number(n.into())
            } else if let Ok(f) = val.parse::<f64>() {
                serde_json::Number::from_f64(f)
                    .map(Value::Number)
                    .unwrap_or_else(|| Value::String(val.to_string()))
            } else if (val.starts_with('{') && val.ends_with('}'))
                || (val.starts_with('[') && val.ends_with(']'))
            {
                serde_json::from_str(val).unwrap_or_else(|_| Value::String(val.to_string()))
            } else {
                Value::String(val.to_string())
            }
        }
    };
    Ok((key.to_string(), parsed))
}

/// Extract selected dot-separated paths from a JSON object or array of objects.
pub fn extract_fields(value: &Value, fields: &[String]) -> Value {
    match value {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| extract_fields(item, fields))
                .collect(),
        ),
        Value::Object(_) => {
            let mut out = Map::new();
            for path in fields {
                if let Some(found) = lookup_path(value, path) {
                    out.insert(path.clone(), found.clone());
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn lookup_path<'a>(value: &'a Value, dot_path: &str) -> Option<&'a Value> {
    let mut cur = value;
    for segment in dot_path.split('.') {
        cur = cur.get(segment)?;
    }
    Some(cur)
}

/// Truncate UTF-8 text cleanly at a character boundary so it stays within `max_bytes`.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if max_bytes == 0 || text.len() <= max_bytes {
        return text.to_string();
    }
    let mut cut = max_bytes;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let dropped_bytes = text.len() - cut;
    let est_saved_tokens = dropped_bytes / 4;
    format!(
        "{}\n... [truncated {} bytes (~{} tokens saved by mcpdiet; pass --max-bytes 0 for full output)]",
        &text[..cut],
        dropped_bytes,
        est_saved_tokens
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_typed_kv_args() {
        assert_eq!(
            parse_kv_arg("limit=25").unwrap(),
            ("limit".into(), json!(25))
        );
        assert_eq!(
            parse_kv_arg("draft=true").unwrap(),
            ("draft".into(), json!(true))
        );
        assert_eq!(
            parse_kv_arg("tags=[\"a\",\"b\"]").unwrap(),
            ("tags".into(), json!(["a", "b"]))
        );
        assert_eq!(
            parse_kv_arg("query=is:open").unwrap(),
            ("query".into(), json!("is:open"))
        );
    }

    #[test]
    fn extracts_nested_fields_from_arrays() {
        let data = json!([
            {"id": 1, "title": "Fix bug", "user": {"login": "alice", "avatar": "huge"}, "body": "long"},
            {"id": 2, "title": "Add CLI", "user": {"login": "bob", "avatar": "huge"}, "body": "long"}
        ]);
        let filtered = extract_fields(&data, &["id".into(), "user.login".into()]);
        assert_eq!(
            filtered,
            json!([
                {"id": 1, "user.login": "alice"},
                {"id": 2, "user.login": "bob"}
            ])
        );
    }

    #[test]
    fn truncates_utf8_safely_on_multibyte_chars() {
        let turkish = "İstanbul şğüöçı 🚀 test metni";
        let truncated = truncate_utf8(turkish, 11);
        assert!(truncated.contains("[truncated"));
        assert!(truncated.starts_with("İstanbul"));
    }
}
