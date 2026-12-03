use anyhow::{anyhow, bail, Result};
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

/// Parse a `key=value` CLI argument using the tool's JSON Schema `inputSchema` when available.
/// - `string` stays a JSON string even for `"001234"`, `"123"`, `"true"`, `"false"`, `"null"`.
/// - `integer`, `number`, `boolean`, `array`, `object`, `null` are parsed strictly according to the schema.
/// - Properties absent from the schema or with ambiguous union types fall back to `parse_kv_arg`.
pub fn parse_kv_arg_with_schema(
    raw: &str,
    input_schema: Option<&Value>,
) -> Result<(String, Value)> {
    let (key, val) = raw
        .split_once('=')
        .ok_or_else(|| anyhow!("Invalid --arg '{}': expected key=value", raw))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(anyhow!("Invalid --arg '{}': empty key", raw));
    }

    let Some(prop_schema) = input_schema
        .and_then(|s| s.get("properties"))
        .and_then(Value::as_object)
        .and_then(|props| props.get(key))
    else {
        return parse_kv_arg(raw);
    };

    let types = collect_schema_types(prop_schema);
    if types.is_empty() {
        return parse_kv_arg(raw);
    }

    let allows_null = types.iter().any(|t| t == "null");
    let non_null: Vec<&str> = types
        .iter()
        .map(String::as_str)
        .filter(|t| *t != "null")
        .collect();

    if allows_null && val == "null" {
        return Ok((key.to_string(), Value::Null));
    }

    if non_null.is_empty() {
        // Pure "null" schema
        bail!(
            "Invalid value for null argument '{}': '{}' (expected null)",
            key,
            val
        );
    }

    if non_null.len() == 1 {
        let coerced = coerce_value_for_type(key, val, non_null[0])?;
        return Ok((key.to_string(), coerced));
    }

    // Multiple non-null types (e.g. ["integer", "string"]): fall back to heuristic parsing
    parse_kv_arg(raw)
}

fn collect_schema_types(prop_schema: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(t) = prop_schema.get("type") {
        match t {
            Value::String(s) => out.push(s.clone()),
            Value::Array(arr) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        if !out.iter().any(|existing| existing == s) {
                            out.push(s.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        for union_key in ["anyOf", "oneOf"] {
            if let Some(variants) = prop_schema.get(union_key).and_then(Value::as_array) {
                for variant in variants {
                    for t in collect_schema_types(variant) {
                        if !out.iter().any(|existing| existing == &t) {
                            out.push(t);
                        }
                    }
                }
            }
        }
    }
    out
}

fn coerce_value_for_type(key: &str, val: &str, schema_type: &str) -> Result<Value> {
    match schema_type {
        "string" => Ok(Value::String(val.to_string())),
        "integer" => {
            if let Ok(n) = val.parse::<i64>() {
                Ok(Value::Number(n.into()))
            } else if let Ok(u) = val.parse::<u64>() {
                Ok(Value::Number(u.into()))
            } else {
                bail!(
                    "Invalid value for integer argument '{}': '{}' (expected an integer)",
                    key,
                    val
                );
            }
        }
        "number" => {
            if let Ok(n) = val.parse::<i64>() {
                Ok(Value::Number(n.into()))
            } else if let Ok(u) = val.parse::<u64>() {
                Ok(Value::Number(u.into()))
            } else if let Ok(f) = val.parse::<f64>() {
                if let Some(num) = serde_json::Number::from_f64(f) {
                    Ok(Value::Number(num))
                } else {
                    bail!(
                        "Invalid value for number argument '{}': '{}' (expected a finite number)",
                        key,
                        val
                    );
                }
            } else {
                bail!(
                    "Invalid value for number argument '{}': '{}' (expected a number)",
                    key,
                    val
                );
            }
        }
        "boolean" => match val {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => bail!(
                "Invalid value for boolean argument '{}': '{}' (expected true or false)",
                key,
                val
            ),
        },
        "array" => {
            let parsed: Value = serde_json::from_str(val).map_err(|e| {
                anyhow!(
                    "Invalid JSON for array argument '{}': '{}' ({})",
                    key,
                    val,
                    e
                )
            })?;
            if parsed.is_array() {
                Ok(parsed)
            } else {
                bail!(
                    "Invalid value for array argument '{}': expected a JSON array",
                    key
                );
            }
        }
        "object" => {
            let parsed: Value = serde_json::from_str(val).map_err(|e| {
                anyhow!(
                    "Invalid JSON for object argument '{}': '{}' ({})",
                    key,
                    val,
                    e
                )
            })?;
            if parsed.is_object() {
                Ok(parsed)
            } else {
                bail!(
                    "Invalid value for object argument '{}': expected a JSON object",
                    key
                );
            }
        }
        _ => Ok(Value::String(val.to_string())),
    }
}

/// Pre-validate required properties from `inputSchema.required` before paying server boot latency.
pub fn validate_required_args(
    server: &str,
    tool: &str,
    input_schema: &Value,
    arg_map: &Map<String, Value>,
) -> Result<()> {
    let Some(required) = input_schema.get("required").and_then(Value::as_array) else {
        return Ok(());
    };
    let missing: Vec<&str> = required
        .iter()
        .filter_map(Value::as_str)
        .filter(|name| !arg_map.contains_key(*name))
        .collect();
    if !missing.is_empty() {
        bail!(
            "Missing required argument(s) for '{}.{}': {} (inspect schema with `mcpdiet describe {} {}`)",
            server,
            tool,
            missing.join(", "),
            server,
            tool
        );
    }
    Ok(())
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

    #[test]
    fn schema_guided_coercion_respects_declared_types() {
        let schema = json!({
            "type": "object",
            "properties": {
                "ref_sha": { "type": "string" },
                "flag_label": { "type": "string" },
                "page": { "type": "integer" },
                "ratio": { "type": "number" },
                "draft": { "type": "boolean" },
                "labels": { "type": "array" },
                "meta": { "type": "object" },
                "nullable_tag": { "type": ["string", "null"] }
            },
            "required": ["ref_sha", "page"]
        });

        // Strings stay strings even when looking like numbers/booleans/null
        assert_eq!(
            parse_kv_arg_with_schema("ref_sha=001234", Some(&schema)).unwrap(),
            ("ref_sha".into(), json!("001234"))
        );
        assert_eq!(
            parse_kv_arg_with_schema("ref_sha=42", Some(&schema)).unwrap(),
            ("ref_sha".into(), json!("42"))
        );
        assert_eq!(
            parse_kv_arg_with_schema("flag_label=true", Some(&schema)).unwrap(),
            ("flag_label".into(), json!("true"))
        );
        assert_eq!(
            parse_kv_arg_with_schema("flag_label=null", Some(&schema)).unwrap(),
            ("flag_label".into(), json!("null"))
        );

        // Strict integer / number / boolean / array / object
        assert_eq!(
            parse_kv_arg_with_schema("page=7", Some(&schema)).unwrap(),
            ("page".into(), json!(7))
        );
        assert!(parse_kv_arg_with_schema("page=3.14", Some(&schema)).is_err());
        assert!(parse_kv_arg_with_schema("page=abc", Some(&schema)).is_err());

        assert_eq!(
            parse_kv_arg_with_schema("ratio=0.75", Some(&schema)).unwrap(),
            ("ratio".into(), json!(0.75))
        );
        assert_eq!(
            parse_kv_arg_with_schema("ratio=2", Some(&schema)).unwrap(),
            ("ratio".into(), json!(2))
        );
        assert!(parse_kv_arg_with_schema("ratio=NaN", Some(&schema)).is_err());
        assert!(parse_kv_arg_with_schema("ratio=nope", Some(&schema)).is_err());

        assert_eq!(
            parse_kv_arg_with_schema("draft=false", Some(&schema)).unwrap(),
            ("draft".into(), json!(false))
        );
        assert!(parse_kv_arg_with_schema("draft=yes", Some(&schema)).is_err());

        assert_eq!(
            parse_kv_arg_with_schema("labels=[\"bug\",\"p0\"]", Some(&schema)).unwrap(),
            ("labels".into(), json!(["bug", "p0"]))
        );
        assert!(parse_kv_arg_with_schema("labels={\"a\":1}", Some(&schema)).is_err());

        assert_eq!(
            parse_kv_arg_with_schema("meta={\"k\":1}", Some(&schema)).unwrap(),
            ("meta".into(), json!({"k": 1}))
        );
        assert!(parse_kv_arg_with_schema("meta=[1,2]", Some(&schema)).is_err());

        // Nullable string union
        assert_eq!(
            parse_kv_arg_with_schema("nullable_tag=null", Some(&schema)).unwrap(),
            ("nullable_tag".into(), json!(null))
        );
        assert_eq!(
            parse_kv_arg_with_schema("nullable_tag=true", Some(&schema)).unwrap(),
            ("nullable_tag".into(), json!("true"))
        );

        // Unknown property falls back to heuristic parse_kv_arg
        assert_eq!(
            parse_kv_arg_with_schema("extra_num=99", Some(&schema)).unwrap(),
            ("extra_num".into(), json!(99))
        );
    }

    #[test]
    fn validate_required_args_reports_all_missing_keys() {
        let schema = json!({
            "type": "object",
            "properties": {
                "owner": { "type": "string" },
                "repo": { "type": "string" },
                "title": { "type": "string" }
            },
            "required": ["owner", "repo", "title"]
        });

        let mut args = Map::new();
        args.insert("owner".into(), json!("F0Rextasy"));
        let err = validate_required_args("github", "create_issue", &schema, &args).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("github.create_issue"));
        assert!(msg.contains("repo"));
        assert!(msg.contains("title"));
        assert!(!msg.contains("owner,"));

        args.insert("repo".into(), json!("mcpdiet"));
        args.insert("title".into(), json!("Hello"));
        assert!(validate_required_args("github", "create_issue", &schema, &args).is_ok());
    }
}
