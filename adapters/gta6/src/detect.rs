//! Offline evidence for a player-selected directory. Inspect known paths only.
use super::{check_path, selected};
use reworld_core::{Error, Result};
use serde_json::{Value, json};
use std::{
    fs,
    io::{ErrorKind, Read},
    path::Path,
};

// VODKA v0.7.7 launcher/src-tauri/src/{config,pcsetup}.rs.
pub(crate) const EXE: &str = "game_scarlett_master.exe";
const DATA: [&str; 2] = ["appdata0.rpf", "data/ttdb/graphics/ttdb_graphics.ttpf"];

fn present(root: &Path, relative: &str) -> Result<bool> {
    let mut path = root.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        check_path(&path)?;
        match path.symlink_metadata() {
            Ok(meta) if parts.peek().is_none() => return Ok(meta.is_file() && meta.len() > 0),
            Ok(meta) if !meta.is_dir() => return Ok(false),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(false)
}

pub fn detect(dir: &Path) -> Result<Value> {
    let root = selected(dir)?;
    check_path(&root)?;
    if !root.is_dir() {
        return Err(Error::new(
            "GAME_DIR_UNAVAILABLE",
            "Select an existing game directory or reconnect the drive.",
            4,
        ));
    }
    if !present(&root, EXE)? {
        return Err(Error::new(
            "GAME_NOT_FOUND",
            format!(
                "Select the game directory containing {EXE}. A launcher by itself is insufficient."
            ),
            3,
        ));
    }
    let mut header = [0; 64];
    let mut exe = fs::File::open(root.join(EXE))?;
    if exe.read_exact(&mut header).is_err() || !header.starts_with(b"MZ") {
        return Err(Error::new(
            "INVALID_GAME_HEADER",
            "The game executable has a missing or invalid header.",
            3,
        ));
    }
    let mut missing = Vec::new();
    for name in DATA {
        if !present(&root, name)? {
            missing.push(name)
        }
    }
    if !missing.is_empty() {
        return Err(Error::new(
            "INCOMPLETE_GAME",
            format!("Missing or empty game files — {}.", missing.join(", ")),
            3,
        ));
    }
    Ok(
        json!({"game":"gta6","layout":"xbox-series","layout_detected":true,
        "game_build":null,"play_verified":false,"read_only":true,
        "checks":["executable_header","appdata","graphics_data"]}),
    )
}
