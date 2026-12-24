use std::env;
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;

static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-([^}]*))?\}")
        .expect("the constant interpolation pattern is valid")
});

pub(super) fn interpolate_table(
    table: &mut toml::Table,
    lookup: &impl Fn(&str) -> Result<String, env::VarError>,
    parent: &str,
) -> Result<()> {
    for (key, value) in table {
        let path = if parent.is_empty() {
            key.clone()
        } else {
            format!("{parent}.{key}")
        };
        interpolate_value(value, lookup, &path)?;
    }
    Ok(())
}

fn interpolate_value(
    value: &mut toml::Value,
    lookup: &impl Fn(&str) -> Result<String, env::VarError>,
    path: &str,
) -> Result<()> {
    match value {
        toml::Value::String(text) => {
            let mut output = String::with_capacity(text.len());
            let mut end = 0;
            for captures in PATTERN.captures_iter(text) {
                let whole = captures.get_match();
                let name = &captures[1];
                let replacement = match (lookup(name), captures.get(2)) {
                    (Ok(replacement), Some(default)) if replacement.is_empty() => {
                        default.as_str().to_owned()
                    }
                    (Ok(replacement), _) => replacement,
                    (Err(_), default) => default.map_or_else(
                        || {
                            Err(anyhow::anyhow!(
                                "environment variable {name} referenced by config key {path} is not set"
                            ))
                        },
                        |value| Ok(value.as_str().to_owned()),
                    )?,
                };
                output.push_str(&text[end..whole.start()]);
                output.push_str(&replacement);
                end = whole.end();
            }
            output.push_str(&text[end..]);
            *text = output;
        }
        toml::Value::Array(values) => {
            for (index, value) in values.iter_mut().enumerate() {
                interpolate_value(value, lookup, &format!("{path}[{index}]"))?;
            }
        }
        toml::Value::Table(table) => interpolate_table(table, lookup, path)?,
        _ => {}
    }
    Ok(())
}
