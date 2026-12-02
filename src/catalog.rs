use serde_json::{Value, json};
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::{Duration, timeout},
};

const FIVE: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const FOUR: &[&str] = &["low", "medium", "high", "max"];
const CLAUDE: &[(&str, &str, &[&str])] = &[
    ("opus", "Opus (alias)", &[]),
    ("sonnet", "Sonnet (alias)", &[]),
    ("haiku", "Haiku (alias)", &[]),
    ("fable", "Fable (alias)", &[]),
    ("best", "Best (alias)", &[]),
    ("opusplan", "Opus Plan (alias)", &[]),
    ("claude-opus-5-5", "Opus 5.5", FIVE),
    ("claude-sonnet-5-5", "Sonnet 5.5", FIVE),
    ("claude-haiku-5-5", "Haiku 5.5", FIVE),
    ("claude-fable-5-2", "Fable 5.2", FIVE),
    ("claude-fable-5-1", "Fable 5.1", FIVE),
    ("claude-fable-5", "Fable 5", FIVE),
    ("claude-opus-5", "Opus 5", FIVE),
    ("claude-sonnet-5", "Sonnet 5", FIVE),
    ("claude-opus-4-8", "Opus 4.8", FIVE),
    ("claude-opus-4-7", "Opus 4.7", FIVE),
    ("claude-opus-4-6", "Opus 4.6", FOUR),
    ("claude-sonnet-4-6", "Sonnet 4.6", FOUR),
    ("claude-sonnet-4-5-20250929", "Sonnet 4.5", &[]),
    ("claude-haiku-4-5", "Haiku 4.5", &[]),
];

pub async fn models(engine: &str) -> Value {
    let (source, result) = match engine {
        "agy" => (
            "cli",
            super::agy::models().await.map(|raw| agy_entries(&raw)),
        ),
        "codex" => ("cli", codex_models().await),
        "cli" | "claude" => (
            "documented",
            Ok(json!(
                CLAUDE
                    .iter()
                    .map(|(id, name, levels)| json!({"id":id,"name":name,"effort_levels":levels}))
                    .collect::<Vec<_>>()
            )),
        ),
        _ => ("documented", Ok(json!([]))),
    };
    match result {
        Ok(models) => json!({"models":models,"source":source,"error":null}),
        Err(error) => json!({"models":[],"source":source,"error":error}),
    }
}

pub async fn validate_effort(
    engine: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), String> {
    let Some(effort) = effort else {
        return Ok(());
    };
    let accepted = if matches!(engine, "codex" | "agy") {
        let entries = if engine == "agy" {
            agy_entries(&super::agy::models().await?)
        } else {
            codex_models().await?
        };
        entries.as_array().is_some_and(|models| {
            models.iter().any(|entry| {
                model == entry["id"].as_str()
                    && entry["effort_levels"]
                        .as_array()
                        .is_some_and(|levels| levels.iter().any(|level| level == effort))
            })
        })
    } else {
        matches!(engine, "cli" | "claude")
            && CLAUDE
                .iter()
                .any(|(id, _, levels)| Some(*id) == model && levels.contains(&effort))
    };
    accepted.then_some(()).ok_or_else(|| {
        "Effort is not advertised for this engine and model; use the model default".into()
    })
}

fn agy_entries(raw: &Value) -> Value {
    let mut groups = serde_json::Map::new();
    for entry in raw.as_array().into_iter().flatten() {
        let Some(id) = entry["id"].as_str() else {
            continue;
        };
        let name = entry["name"].as_str().unwrap_or(id);
        if let Some((base, level)) = id.rsplit_once('-')
            && matches!(level, "low" | "medium" | "high" | "xhigh" | "max")
            && let Some((label, suffix)) = name.rsplit_once(" (")
            && suffix
                .strip_suffix(')')
                .is_some_and(|value| value.eq_ignore_ascii_case(level))
        {
            let group = groups.entry(base.to_owned()).or_insert_with(
                || json!({"id":base,"name":label,"effort_levels":[],"variant_effort":true}),
            );
            if let Some(levels) = group["effort_levels"].as_array_mut() {
                levels.push(json!(level));
            }
        }
    }
    let mut entries = raw.as_array().cloned().unwrap_or_default();
    entries.extend(groups.into_values());
    json!(entries)
}

async fn codex_models() -> Result<Value, String> {
    let generic = "Could not discover Codex models; verify your CLI version and login";
    let mut child = Command::new(super::codex::discover()?)
        .args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| generic)?;
    let mut input = child.stdin.take().ok_or(generic)?;
    let mut output = BufReader::new(child.stdout.take().ok_or(generic)?);
    let result = timeout(Duration::from_secs(8), async {
        rpc(&mut input, &mut output, 1, "initialize", json!({"clientInfo":{"name":"agent-desk","title":"Agent Desk","version":env!("CARGO_PKG_VERSION")}})).await?;
        input.write_all(b"{\"method\":\"initialized\"}\n").await.ok()?;
        let mut cursor = Value::Null;
        let mut models = Vec::new();
        for id in 2..12 {
            let page = rpc(&mut input, &mut output, id, "model/list", json!({"includeHidden":false,"cursor":cursor})).await?;
            models.extend(page["data"].as_array()?.iter().filter_map(codex_entry));
            cursor = page["nextCursor"].clone();
            if cursor.is_null() { return Some(json!(models)); }
        }
        None
    }).await;
    let _ = child.kill().await;
    result.ok().flatten().ok_or_else(|| generic.into())
}

async fn rpc(
    input: &mut tokio::process::ChildStdin,
    output: &mut BufReader<tokio::process::ChildStdout>,
    id: u64,
    method: &str,
    params: Value,
) -> Option<Value> {
    input
        .write_all(format!("{}\n", json!({"id":id,"method":method,"params":params})).as_bytes())
        .await
        .ok()?;
    for _ in 0..128 {
        let mut bytes = Vec::new();
        let n = (&mut *output)
            .take(1_000_001)
            .read_until(b'\n', &mut bytes)
            .await
            .ok()?;
        if n == 0 || n > 1_000_000 {
            return None;
        }
        let mut message: Value = serde_json::from_slice(&bytes).ok()?;
        if message["id"] == id && message.get("method").is_none() {
            return message.get_mut("result").map(Value::take);
        }
    }
    None
}

fn codex_entry(entry: &Value) -> Option<Value> {
    if entry["hidden"] == true {
        return None;
    }
    let id = entry["model"].as_str()?;
    if id.is_empty() || id.len() > 128 || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let levels: Vec<_> = entry["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|level| level["reasoningEffort"].as_str())
        .filter(|s| {
            matches!(
                *s,
                "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
            )
        })
        .collect();
    Some(
        json!({"id":id,"name":entry["displayName"].as_str().unwrap_or(id),"effort_levels":levels,"default_effort":entry["defaultReasoningEffort"]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn respects_model_capabilities() {
        assert!(
            validate_effort("cli", Some("claude-opus-5-5"), Some("xhigh"))
                .await
                .is_ok()
        );
        assert!(
            validate_effort("cli", Some("claude-opus-4-6"), Some("xhigh"))
                .await
                .is_err()
        );
        let variants = agy_entries(&json!([
            {"id":"gemini-example-low", "name":"Gemini Example (Low)"},
            {"id":"gemini-example-high", "name":"Gemini Example (High)"},
            {"id":"unrelated-high", "name":"Unrelated"}
        ]));
        let group = variants
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "gemini-example")
            .unwrap();
        assert_eq!(group["effort_levels"], json!(["low", "high"]));
        assert!(
            variants
                .as_array()
                .unwrap()
                .iter()
                .all(|entry| entry["id"] != "unrelated")
        );
        assert_eq!(codex_entry(&json!({"model":"sample","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"invalid"}]})).unwrap()["effort_levels"],json!(["low"]));
    }
}
