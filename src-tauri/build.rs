use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn parse_env_file(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = fs::read_to_string(path) else {
        return map;
    };
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        let mut val = v.trim();
        if val.len() >= 2
            && ((val.starts_with('"') && val.ends_with('"'))
                || (val.starts_with('\'') && val.ends_with('\'')))
        {
            val = &val[1..val.len() - 1];
        }
        map.insert(key.to_string(), val.to_string());
    }
    map
}

fn resolve_default_providers_json() -> String {
    println!("cargo:rerun-if-env-changed=WINSTREAM_DEFAULT_PROVIDERS_JSON");
    println!("cargo:rerun-if-env-changed=WINSTREAM_DEFAULT_PROVIDERS_FILE");
    println!("cargo:rerun-if-changed=../.env.local");

    let env_local = parse_env_file(Path::new("../.env.local"));

    let raw_json = env::var("WINSTREAM_DEFAULT_PROVIDERS_JSON")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            env_local
                .get("WINSTREAM_DEFAULT_PROVIDERS_JSON")
                .filter(|s| !s.trim().is_empty())
                .cloned()
        });
    if let Some(json) = raw_json {
        return json;
    }

    let file_path = env::var("WINSTREAM_DEFAULT_PROVIDERS_FILE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            env_local
                .get("WINSTREAM_DEFAULT_PROVIDERS_FILE")
                .filter(|s| !s.trim().is_empty())
                .cloned()
        });
    if let Some(path_str) = file_path {
        let p = PathBuf::from(path_str.trim());
        println!("cargo:rerun-if-changed={}", p.display());
        if let Ok(content) = fs::read_to_string(&p) {
            if !content.trim().is_empty() {
                return content;
            }
        }
    }

    String::new()
}

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo"));
    let target = out_dir.join("default_providers.json");
    let bundled = resolve_default_providers_json();
    fs::write(&target, bundled).expect("failed to write default_providers.json to OUT_DIR");

    tauri_build::build()
}
