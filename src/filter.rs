use anyhow::{anyhow, Result};
use serde_json::{Map, Value};

/// Parse a `key=value` CLI argument into `(key, typed JSON value)`.
/// Preserves leading-zero strings (e.g. `001234`), parses `i64`/`u64` before `f64`
/// to avoid Snowflake ID precision loss, and only parses floats when `.` or `e`/`E` is present.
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
            let has_leading_zero =
                (val.len() > 1 && val.starts_with('0') && !val.starts_with("0."))
                    || (val.len() > 2 && val.starts_with("-0") && !val.starts_with("-0."));

            if has_leading_zero {
                Value::String(val.to_string())
            } else if let Ok(n) = val.parse::<i64>() {
                Value::Number(n.into())
            } else if let Ok(u) = val.parse::<u64>() {
                Value::Number(u.into())
            } else if (val.contains('.') || val.contains('e') || val.contains('E'))
                && val.parse::<f64>().is_ok()
            {
                val.parse::<f64>()
                    .ok()
                    .and_then(serde_json::Number::from_f64)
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

/// Parse a `key=value` CLI argument strictly as a JSON string (`--str-arg`).
pub fn parse_str_kv_arg(raw: &str) -> Result<(String, Value)> {
    let (key, val) = raw
        .split_once('=')
        .ok_or_else(|| anyhow!("Invalid --str-arg '{}': expected key=value", raw))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(anyhow!("Invalid --str-arg '{}': empty key", raw));
    }
    Ok((key.to_string(), Value::String(val.to_string())))
}

/// Extract selected dot/array paths from a JSON value.
/// Supports:
/// - Top-level arrays: `id,user.login`
/// - Explicit array traversal: `items[].id,items[].user.login`
/// - Auto-mapping over wrapper objects (e.g. `{"items":[...]}` with `id,user.login`)
pub fn extract_fields(value: &Value, fields: &[String]) -> Value {
    // Handle common explicit `prefix[].subpath` projection when all fields share one array prefix
    if let Some((prefix, sub_fields)) = common_array_prefix(fields) {
        if let Some(arr_val) = lookup_path(value, &prefix) {
            if arr_val.is_array() {
                return extract_fields(arr_val, &sub_fields);
            }
        }
    }

    match value {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| extract_fields(item, fields))
                .collect(),
        ),
        Value::Object(obj) => {
            let mut out = Map::new();
            for path in fields {
                if let Some(found) = lookup_path_value(value, path) {
                    out.insert(path.clone(), found);
                }
            }
            // Auto-map over primary array-of-objects wrapper (e.g. GitHub `{"items": [...]}`)
            if out.is_empty() && !fields.iter().any(|f| f.contains("[]")) {
                if let Some(arr) = find_primary_array(obj) {
                    return extract_fields(arr, fields);
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn common_array_prefix(fields: &[String]) -> Option<(String, Vec<String>)> {
    if fields.is_empty() {
        return None;
    }
    let mut prefix: Option<String> = None;
    let mut subs = Vec::with_capacity(fields.len());
    for f in fields {
        let (p, rest) = f.split_once("[].")?;
        if p.is_empty() || rest.is_empty() {
            return None;
        }
        match &prefix {
            None => prefix = Some(p.to_string()),
            Some(existing) if existing == p => {}
            Some(_) => return None,
        }
        subs.push(rest.to_string());
    }
    prefix.map(|p| (p, subs))
}

fn find_primary_array(obj: &Map<String, Value>) -> Option<&Value> {
    const COMMON_KEYS: &[&str] = &[
        "items", "results", "data", "issues", "nodes", "records", "entries", "rows",
    ];
    for key in COMMON_KEYS {
        if let Some(val @ Value::Array(arr)) = obj.get(*key) {
            if arr.iter().any(Value::is_object) {
                return Some(val);
            }
        }
    }
    let mut candidates = obj
        .values()
        .filter(|v| matches!(v, Value::Array(arr) if arr.iter().any(Value::is_object)));
    let first = candidates.next()?;
    if candidates.next().is_none() {
        Some(first)
    } else {
        None
    }
}

fn lookup_path<'a>(value: &'a Value, dot_path: &str) -> Option<&'a Value> {
    let mut cur = value;
    for segment in dot_path.split('.') {
        cur = cur.get(segment)?;
    }
    Some(cur)
}

/// Lookup a path that may include `[]` segments (e.g. `items[].user.login`).
fn lookup_path_value(value: &Value, path: &str) -> Option<Value> {
    let segments: Vec<&str> = path.split('.').collect();
    lookup_segments(value, &segments)
}

fn lookup_segments(value: &Value, segments: &[&str]) -> Option<Value> {
    let Some((&first, rest)) = segments.split_first() else {
        return Some(value.clone());
    };

    if let Some(key) = first.strip_suffix("[]") {
        let target = if key.is_empty() {
            value
        } else {
            value.get(key)?
        };
        let arr = target.as_array()?;
        let projected: Vec<Value> = arr
            .iter()
            .filter_map(|elem| lookup_segments(elem, rest))
            .collect();
        return Some(Value::Array(projected));
    }

    let next = value.get(first)?;
    lookup_segments(next, rest)
}

/// Truncate UTF-8 text cleanly at a character boundary so the returned string
/// is strictly `<= max_bytes` (when `max_bytes > 0`).
pub fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if max_bytes == 0 || text.len() <= max_bytes {
        return text.to_string();
    }

    // Estimate suffix with upper-bound dropped bytes, then refine once so result.len() <= max_bytes
    let make_suffix = |dropped: usize| {
        format!(
            "\n... [truncated {} bytes (~{} tokens saved; pass --max-bytes 0 for full)]",
            dropped,
            dropped / 4
        )
    };

    let worst_suffix_len = make_suffix(text.len()).len();
    if max_bytes > worst_suffix_len {
        let mut cut = max_bytes - worst_suffix_len;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        let dropped = text.len() - cut;
        let suffix = make_suffix(dropped);
        let out = format!("{}{}", &text[..cut], suffix);
        if out.len() <= max_bytes {
            return out;
        }
    }

    let compact_suffix = "\n...[truncated]";
    if max_bytes > compact_suffix.len() {
        let mut cut = max_bytes - compact_suffix.len();
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        return format!("{}{}", &text[..cut], compact_suffix);
    }

    // Tiny budget: just slice cleanly within max_bytes
    let mut cut = max_bytes;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text[..cut].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_typed_kv_args_and_preserves_precision() {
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
        // Leading-zero string stays string
        assert_eq!(
            parse_kv_arg("sha=001234").unwrap(),
            ("sha".into(), json!("001234"))
        );
        // 64-bit unsigned Snowflake ID stays exact u64, not lossy f64
        assert_eq!(
            parse_kv_arg("snowflake=18446744073709551615").unwrap(),
            ("snowflake".into(), json!(u64::MAX))
        );
        // Floats still parse
        assert_eq!(
            parse_kv_arg("temp=0.75").unwrap(),
            ("temp".into(), json!(0.75))
        );
        // --str-arg always keeps string
        assert_eq!(
            parse_str_kv_arg("count=42").unwrap(),
            ("count".into(), json!("42"))
        );
    }

    #[test]
    fn extracts_nested_fields_from_arrays_and_wrappers() {
        let wrapped = json!({
            "total_count": 2,
            "items": [
                {"id": 1, "title": "Fix bug", "user": {"login": "alice", "avatar": "huge"}, "body": "long"},
                {"id": 2, "title": "Add CLI", "user": {"login": "bob", "avatar": "huge"}, "body": "long"}
            ]
        });

        // Explicit items[] notation
        let explicit = extract_fields(
            &wrapped,
            &["items[].id".into(), "items[].user.login".into()],
        );
        assert_eq!(
            explicit,
            json!([
                {"id": 1, "user.login": "alice"},
                {"id": 2, "user.login": "bob"}
            ])
        );

        // Auto-map on wrapped object
        let auto = extract_fields(&wrapped, &["id".into(), "user.login".into()]);
        assert_eq!(auto, explicit);
    }

    #[test]
    fn truncates_utf8_strictly_within_max_bytes() {
        let turkish = "İstanbul şğüöçı 🚀 test metni ".repeat(20);
        for budget in [10, 24, 64, 128, 256] {
            let truncated = truncate_utf8(&turkish, budget);
            assert!(
                truncated.len() <= budget,
                "budget {} exceeded: got {} bytes",
                budget,
                truncated.len()
            );
        }
    }
}
