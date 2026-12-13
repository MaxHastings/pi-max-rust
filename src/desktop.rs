//! Single-window Mac bridge. Only Send consumes the immutable preview.
//! The endpoint and model are pinned at packaging time. No token in the bundle.
use crate::{chat, inspect_project, proposal, read_project_goal, save_project_goal, Intent};
use serde_json::{json, Value};
use std::{
    ffi::{c_char, CStr, CString},
    fs,
    path::PathBuf,
    sync::Mutex,
};

static PREVIEW: Mutex<Option<String>> = Mutex::new(None);
const URL: &str = match option_env!("PI_MAX_CHAT_URL") {
    Some(s) => s,
    None => "",
};
const MODEL: &str = match option_env!("PI_MAX_CHAT_MODEL") {
    Some(s) => s,
    None => "",
};

// Read the existing personal Strata setting as data. Never evaluate the launcher.
fn key(contents: &str) -> Option<&str> {
    let mut keys = contents.lines().filter_map(|line| {
        let line = line.trim();
        let (name, value) = line
            .strip_prefix("export ")
            .unwrap_or(line)
            .split_once('=')?;
        if name.trim() != "STRATA_API_KEY" {
            return None;
        }
        let v = value.trim();
        let v = ['\'', '"']
            .into_iter()
            .find_map(|q| v.strip_prefix(q)?.strip_suffix(q))
            .unwrap_or(v);
        (!v.is_empty()
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~+/-=".contains(&b)))
        .then_some(v)
    });
    let first = keys.next()?;
    keys.next().is_none().then_some(first)
}

fn dispatch(input: &Value) -> Result<Value, String> {
    let field = |name: &str| {
        input[name]
            .as_str()
            .ok_or_else(|| format!("Missing {name}"))
    };
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("No home folder")?);
    let profile = home.join("Library/Application Support/Pi-Max Rust Alpha");
    let op = field("op")?;
    let preview = PREVIEW.lock().map_err(|_| "Reopen Pi-Max")?.take();
    if op == "cancel" {
        return Ok(json!({}));
    }
    if op == "send" {
        let prompt = preview
            .filter(|p| Some(p.as_str()) == input["prompt"].as_str())
            .ok_or("Review a new request first.")?;
        let config = fs::read_to_string(home.join(".config/opencode/strata-remote/serve-web.sh"))
            .map_err(|_| "Cannot open local Strata configuration.")?;
        let token = key(&config).ok_or("No unique Strata key found.")?;
        let reply = chat::complete(URL, MODEL, token, &prompt).map_err(|e| e.to_string())?;
        return Ok(json!({"reply":reply}));
    }
    let root = PathBuf::from(field("root")?);
    if !root.is_absolute() || !root.is_dir() {
        return Err("Open an available project folder.".into());
    }
    let goal = match op {
        "save" => save_project_goal(&profile, &root, field("text")?, field("revision")?),
        "load" | "build" | "maintain" => read_project_goal(&profile, &root),
        _ => return Err("Unknown action".into()),
    }
    .map_err(|e| e.to_string())?;
    if matches!(op, "load" | "save") {
        return Ok(json!({"text":goal.text,"revision":goal.revision}));
    }
    if URL.is_empty() || MODEL.is_empty() {
        return Err("This build has no model configured.".into());
    }
    if goal.text.is_empty() || goal.revision != field("revision")? {
        return Err("Reopen the project and save your direction first.".into());
    }
    let entries = inspect_project(&root).map_err(|e| e.to_string())?;
    let intent = if op == "build" {
        Intent::Build
    } else {
        Intent::Maintain
    };
    let prompt = proposal::prompt(&goal, &entries, intent, None, None);
    if prompt.encode_utf16().count() > crate::MAX_EXCERPT_LENGTH {
        return Err(
            "Request exceeds 16,000 characters. Choose a smaller project or shorten Direction."
                .into(),
        );
    }
    let result = json!({"prompt":prompt,"url":URL,"model":MODEL});
    *PREVIEW.lock().map_err(|_| "Reopen Pi-Max")? = Some(prompt);
    Ok(result)
}

// SAFETY: the linked Swift shell passes a live UTF-8 C string for the duration
// of this call and releases the returned allocation exactly once via pm_free.
#[no_mangle]
unsafe extern "C" fn pm_call(ptr: *const c_char) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        let data = unsafe { CStr::from_ptr(ptr) }.to_bytes();
        serde_json::from_slice(data)
            .map_err(|e| e.to_string())
            .and_then(|request| dispatch(&request))
    })
    .unwrap_or_else(|_| Err("Reopen Pi-Max.".into()))
    .unwrap_or_else(|error| json!({"error":error}));
    CString::new(result.to_string()).unwrap().into_raw()
}
#[no_mangle]
unsafe extern "C" fn pm_free(ptr: *mut c_char) {
    drop(unsafe { CString::from_raw(ptr) });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_is_data() {
        assert_eq!(key("export STRATA_API_KEY='abc-x='"), Some("abc-x="));
        assert_eq!(key("STRATA_API_KEY=$(anything)"), None);
        assert_eq!(key("STRATA_API_KEY=a\nSTRATA_API_KEY=b"), None);
    }
    #[test]
    fn cancelled_or_different_request_cannot_send() {
        *PREVIEW.lock().unwrap() = Some("old".into());
        assert!(dispatch(&json!({"op":"send","prompt":"new"})).is_err());
        assert!(PREVIEW.lock().unwrap().is_none());
        *PREVIEW.lock().unwrap() = Some("old".into());
        dispatch(&json!({"op":"cancel"})).unwrap();
        assert!(dispatch(&json!({"op":"send","prompt":"old"})).is_err());
    }
}
