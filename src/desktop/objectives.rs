//! Direction data is local to the native profile. Electron files are read
//! only on an explicit, project-specific import and never used for storage.
use super::edit::displayable;
use crate::{goal_path, read_document, save_document, sha256_hex, ProjectGoal};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const INVALID: &str = "Invalid project direction or focus. Nothing was saved.";
const CHANGED: &str = "The direction changed. Reopen the project before continuing.";
const LIMIT: usize = 512 * 1024;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Direction {
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    objectives: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    completed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus: Option<usize>,
}

impl Direction {
    fn parse(raw: &str) -> Result<Self, String> {
        if raw.len() > LIMIT || !raw.trim_start().starts_with('{') {
            return Err(INVALID.into());
        }
        let mut draft: Self = serde_json::from_str(raw).map_err(|_| INVALID)?;
        if !displayable(&draft.text) || draft.focus.is_some_and(|i| i >= draft.objectives.len()) {
            return Err(INVALID.into());
        }
        for item in draft.objectives.iter_mut().chain(&mut draft.completed) {
            if item.trim().is_empty() || !displayable(item) {
                return Err(INVALID.into());
            }
            *item = item.trim().to_owned();
        }
        Ok(draft)
    }

    fn context(&self) -> String {
        let mut text = self.text.trim().to_owned();
        if !self.objectives.is_empty() {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            if let Some(index) = self.focus {
                text.push_str("Current focus: ");
                text.push_str(&self.objectives[index]);
            } else {
                text.push_str("Choose one objective:\n- ");
                text.push_str(&self.objectives.join("\n- "));
            }
        }
        text
    }
}

pub(super) struct Board {
    path: PathBuf,
    current: Direction,
    previous: Option<Direction>,
    revision: String,
}

impl Board {
    pub fn open(profile: &Path, root: &Path) -> Result<Self, String> {
        let path = goal_path(profile, root).map_err(|e| e.to_string())?;
        let (goal, mut data) = read_document(&path).map_err(|e| e.to_string())?;
        let previous = data
            .as_object_mut()
            .and_then(|map| map.remove("beforeImport"))
            .map(|raw| Direction::parse(&raw.to_string()))
            .transpose()?;
        let current = Direction::parse(&data.to_string())?;
        Ok(Self {
            path,
            current,
            previous,
            revision: goal.revision,
        })
    }

    pub fn context(&self) -> ProjectGoal {
        ProjectGoal {
            text: self.current.context(),
            revision: self.revision.clone(),
        }
    }

    pub fn fields(&self) -> Value {
        let mut fields = json!({"text":self.current.text,"revision":self.revision,
            "direction":json!(self.current).to_string(),"context":self.current.context()});
        if let Some(previous) = &self.previous {
            fields["beforeImport"] = json!(json!(previous).to_string());
        }
        fields
    }

    // Resolve just the active project's hashed record. Never enumerate a
    // selected profile or migrate sessions, tokens, checks or permissions.
    fn external(&self, input: &Value) -> Result<(Direction, String), String> {
        let missing = "Choose the Electron profile containing this project's direction.";
        let dir = Path::new(input["profile"].as_str().ok_or(missing)?);
        if !dir.is_absolute() || dir.canonicalize().as_deref().ok() != Some(dir) {
            return Err(missing.into());
        }
        let source = dir
            .join("project-directions")
            .join(self.path.file_name().ok_or(missing)?);
        if self.path == source {
            return Err(missing.into());
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
            .open(source)
            .map_err(|_| missing)?;
        let meta = file.metadata().map_err(|_| missing)?;
        if !meta.is_file() || meta.nlink() != 1 || meta.len() > LIMIT as u64 {
            return Err(missing.into());
        }
        let mut raw = String::new();
        file.take(LIMIT as u64 + 1)
            .read_to_string(&mut raw)
            .map_err(|_| INVALID)?;
        let imported = Direction::parse(&raw)?;
        Ok((imported, sha256_hex(raw.as_bytes())))
    }

    pub fn change(mut self, profile: &Path, input: &Value) -> Result<Value, String> {
        if input["revision"] != self.revision {
            return Err(CHANGED.into());
        }
        match input["op"].as_str() {
            Some("preview_import" | "import_direction") => {
                let (imported, source) = self.external(input)?;
                let preview = json!(imported).to_string();
                if input["op"] == "preview_import" {
                    return Ok(json!({"sourceRevision":source, "direction":preview}));
                }
                if input["sourceRevision"] != source || input["direction"] != preview {
                    return Err("The import changed. Review it again.".into());
                }
                if self.previous.is_some() || self.current == imported {
                    return Err(
                        "There is already an import to undo, or these directions match.".into(),
                    );
                }
                self.previous = Some(std::mem::replace(&mut self.current, imported));
            }
            Some("undo_import") => {
                let before = self.previous.take().ok_or(CHANGED)?;
                let preview = json!(before).to_string();
                if input["beforeImport"] != preview {
                    return Err(CHANGED.into());
                }
                self.current = before;
            }
            Some("save_objectives") => {
                self.current = Direction::parse(input["direction"].as_str().ok_or(INVALID)?)?;
                self.previous = None;
            }
            Some("save") => {
                self.current.text = input["text"].as_str().ok_or(INVALID)?.trim().to_owned();
                self.previous = None;
            }
            _ => return Err(INVALID.into()),
        }
        let mut data = json!(self.current);
        Direction::parse(&data.to_string())?;
        if let Some(previous) = &self.previous {
            data["beforeImport"] = json!(previous);
        }
        let saved = save_document(self.path.clone(), profile, &self.revision, data)
            .map_err(|e| e.to_string())?;
        self.revision = saved.revision;
        Ok(self.fields())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn migrating_one_existing_project_preserves_focus_and_can_be_undone_after_restart() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let root = base.join("already-here");
        let native = base.join("native");
        let source = base.join("old");
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(source.join("project-directions")).unwrap();
        fs::write(root.join("notes.md"), "untouched").unwrap();
        let path = goal_path(&source, &root).unwrap();
        let external = json!({"text":"Find notes", "objectives":["sharing","filters"],"focus":1,"completed":["private archive"]}).to_string();
        fs::write(&path, &external).unwrap();
        let open = || Board::open(&native, &root).unwrap();
        let before = open()
            .change(
                &native,
                &json!({"op":"save","revision":open().revision,"text":"Existing native goal"}),
            )
            .unwrap();
        let mut input =
            json!({"op":"preview_import","profile":source,"revision":before["revision"]});
        let preview = open().change(&native, &input).unwrap();
        assert_eq!(open().fields(), before);
        input["op"] = json!("import_direction");
        assert!(open().change(&native, &input).is_err());
        for key in ["sourceRevision", "direction"] {
            input[key] = preview[key].clone();
        }
        fs::write(&path, format!("{external}\n")).unwrap();
        assert!(open().change(&native, &input).is_err());
        fs::write(&path, &external).unwrap();
        let imported = open().change(&native, &input).unwrap();
        assert_eq!(
            open().context().text,
            "Find notes\n\nCurrent focus: filters"
        );
        assert!(open().change(&native, &input).is_err());
        let mut undo = json!({"op":"undo_import","beforeImport":imported["beforeImport"],"revision":before["revision"]});
        assert!(open().change(&native, &undo).is_err());
        undo["revision"] = imported["revision"].clone();
        assert_eq!(open().change(&native, &undo).unwrap(), before);
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
        assert_eq!(
            fs::read_to_string(root.join("notes.md")).unwrap(),
            "untouched"
        );
        let imported = open().change(&native, &input).unwrap();
        crate::save_project_goal(
            &native,
            &root,
            "Revised",
            imported["revision"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(open().context().text, "Revised\n\nCurrent focus: filters");
        assert!(open().previous.is_none());
        input["revision"] = json!(open().revision);
        fs::rename(&path, base.join("copy")).unwrap();
        std::os::unix::fs::symlink(base.join("copy"), path).unwrap();
        input["op"] = json!("preview_import");
        assert!(open().change(&native, &input).is_err());
    }

    #[test]
    fn open_objectives_only_and_no_implicit_context_from_completed_work() {
        let draft =
            Direction::parse(r#"{"text":"","objectives":["a","b"],"completed":["c"]}"#).unwrap();
        assert_eq!(draft.context(), "Choose one objective:\n- a\n- b");
        for bad in [
            r#"{"text":"goal","focus":0}"#,
            r#"{"text":"a","objectives":[" "]}"#,
            r#"{"text":"x","grants":["*"]}"#,
            r#"{"text":"one","text":"two"}"#,
        ] {
            assert!(Direction::parse(bad).is_err());
        }
    }
}
