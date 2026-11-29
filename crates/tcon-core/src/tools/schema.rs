//! A small JSON-schema check for tool arguments: object with known properties, required keys,
//! basic types and enums. Anything else is rejected, so no tool takes undeclared input.
use serde_json::Value;

pub fn validate(schema: &Value, args: &Value) -> Result<(), String> {
    let Some(obj) = args.as_object() else {
        return Err("arguments must be an object".into());
    };
    let props = schema["properties"].as_object();
    for (k, v) in obj {
        let Some(p) = props.and_then(|p| p.get(k)) else {
            return Err(format!("unknown argument `{k}`"));
        };
        check(k, p, v)?;
    }
    for r in schema["required"].as_array().into_iter().flatten() {
        let r = r.as_str().unwrap_or("");
        if !obj.contains_key(r) {
            return Err(format!("missing argument `{r}`"));
        }
    }
    Ok(())
}

fn check(name: &str, schema: &Value, v: &Value) -> Result<(), String> {
    let ok = match schema["type"].as_str() {
        Some("string") => v.is_string(),
        Some("integer") => v.is_u64() || v.is_i64(),
        Some("boolean") => v.is_boolean(),
        Some("object") => v.is_object(),
        Some("array") => v.is_array(),
        _ => true,
    };
    if !ok {
        return Err(format!(
            "`{name}` must be a {}",
            schema["type"].as_str().unwrap_or("value")
        ));
    }
    if let Some(items) = schema.get("items")
        && let Some(arr) = v.as_array()
    {
        for x in arr {
            check(name, items, x)?;
        }
    }
    if let Some(e) = schema["enum"].as_array()
        && !e.contains(v)
    {
        let all: Vec<&str> = e.iter().filter_map(Value::as_str).collect();
        return Err(format!("`{name}` must be one of: {}", all.join(", ")));
    }
    if let Some(s) = v.as_str()
        && s.len() > 200_000
    {
        return Err(format!("`{name}` is too long"));
    }
    Ok(())
}
