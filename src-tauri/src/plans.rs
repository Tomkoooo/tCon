//! Plan files: `.tcon/plans/<id>.json` (machine-readable plan: phases → streams → tasks, the
//! source of truth) and `<id>.md` (readable overview). The frontend validates the JSON
//! (src/tasks/plan.ts); this module only reads and writes the files.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanFile {
    pub id: String,
    pub json: String,
}

fn valid_id(id: &str) -> Result<&str, String> {
    if !id.is_empty()
        && id.len() <= 12
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    {
        Ok(id)
    } else {
        Err(format!("invalid plan id: {id}"))
    }
}

fn plans_dir(root: &str) -> PathBuf {
    Path::new(root).join(".tcon").join("plans")
}

/// Every `<id>.json` in `.tcon/plans/` whose name is a valid plan id, sorted by id.
pub fn load(root: &str) -> Vec<PlanFile> {
    let mut out: Vec<PlanFile> = fs::read_dir(plans_dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let id = p.file_stem()?.to_str()?.to_string();
            if p.extension()?.to_str()? != "json" || valid_id(&id).is_err() {
                return None;
            }
            Some(PlanFile {
                id,
                json: fs::read_to_string(&p).ok()?,
            })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Write `<id>.json` (and `<id>.md` when `markdown` is given).
pub fn save(root: &str, id: &str, json: &str, markdown: Option<&str>) -> Result<(), String> {
    let id = valid_id(id)?;
    let dir = plans_dir(root);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join(format!("{id}.json")), json).map_err(|e| e.to_string())?;
    if let Some(md) = markdown {
        fs::write(dir.join(format!("{id}.md")), md).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Remove a plan's files.
pub fn delete(root: &str, id: &str) -> Result<(), String> {
    let id = valid_id(id)?;
    for ext in ["json", "md"] {
        let p = plans_dir(root).join(format!("{id}.{ext}"));
        if p.exists() {
            fs::remove_file(&p).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn plan_delete(root: String, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || delete(&root, &id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn plans_load(root: String) -> Vec<PlanFile> {
    tauri::async_runtime::spawn_blocking(move || load(&root))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn plan_save(
    root: String,
    id: String,
    json: String,
    markdown: Option<String>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || save(&root, &id, &json, markdown.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_plans_with_valid_ids_only() {
        let dir = std::env::temp_dir().join(format!("tcon-plans-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.to_string_lossy().into_owned();
        assert!(load(&root).is_empty());
        save(&root, "p2", "{\"id\":\"p2\"}", Some("# p2")).unwrap();
        save(&root, "p1", "{\"id\":\"p1\"}", None).unwrap();
        assert!(save(&root, "../x", "{}", None).is_err());
        assert!(save(&root, "Bad", "{}", None).is_err());
        fs::write(plans_dir(&root).join("BAD NAME.json"), "{}").unwrap();
        let ids: Vec<String> = load(&root).into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec!["p1", "p2"]);
        assert!(plans_dir(&root).join("p2.md").exists());
        delete(&root, "p2").unwrap();
        assert!(
            !plans_dir(&root).join("p2.md").exists() && !plans_dir(&root).join("p2.json").exists()
        );
        assert!(delete(&root, "../p").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
