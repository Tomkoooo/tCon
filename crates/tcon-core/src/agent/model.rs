//! Which Claude model host agents start with. The desktop keeps this per project in its own
//! store (`projectModel` in `src/claudeModel.ts`); the host reads `~/.tcon/settings.json`:
//! `claude.model` (global default) and `claude.projectModels` (`{"<project root>": "opus"}`).
//! `""` and `"default"` mean no `--model` flag; anything else is passed to `claude --model`.
use std::path::Path;

/// Model for `root`: its entry in `claude.projectModels`, else `claude.model`. `None` = the
/// Claude Code default. Values with characters outside `[A-Za-z0-9._:/@\[\]-]` are ignored.
pub fn project_model(home: &Path, root: &str) -> Option<String> {
    let text = std::fs::read_to_string(home.join(".tcon").join("settings.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let root = root.trim_end_matches('/');
    let own = v
        .get("claude.projectModels")
        .and_then(|m| m.as_object())
        .and_then(|m| {
            m.iter()
                .find(|(k, _)| k.trim_end_matches('/') == root)
                .and_then(|(_, x)| x.as_str())
        });
    normalize(own.or_else(|| v.get("claude.model").and_then(|x| x.as_str())))
}

fn normalize(m: Option<&str>) -> Option<String> {
    let m = m?.trim();
    let ok = !m.is_empty()
        && m != "default"
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/@[]-".contains(c));
    ok.then(|| m.to_string())
}

/// ` --model <x>` for a `claude` command line, or "".
pub fn model_flag(model: Option<&str>) -> String {
    model.map(|m| format!(" --model {m}")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_entry_beats_the_global_model() {
        let h = std::env::temp_dir().join(format!("tcon-model-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(h.join(".tcon")).unwrap();
        std::fs::write(
            h.join(".tcon/settings.json"),
            r#"{"claude.model":"sonnet","claude.projectModels":{"/w/a":"opus","/w/b":"default","/w/c":"x; rm -rf /"}}"#,
        )
        .unwrap();
        assert_eq!(project_model(&h, "/w/a/").as_deref(), Some("opus"));
        assert_eq!(project_model(&h, "/w/b"), None);
        assert_eq!(project_model(&h, "/w/c"), None);
        assert_eq!(project_model(&h, "/w/other").as_deref(), Some("sonnet"));
        assert_eq!(model_flag(Some("opus")), " --model opus");
        assert_eq!(project_model(Path::new("/nonexistent"), "/w/a"), None);
        let _ = std::fs::remove_dir_all(&h);
    }
}
