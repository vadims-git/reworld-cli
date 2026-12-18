//! Synthetic markers only. Tests never inspect the user's real games.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::tempdir;
const EXE: &str = "game_scarlett_master.exe";
const DATA: &str = "data/ttdb/graphics/ttdb_graphics.ttpf";

fn cli(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rw"));
    cmd.env("RW_HOME", home)
        .env("RW_ORIGIN", "invalid-offline-origin");
    cmd
}
fn detect(home: &Path, dir: Option<&Path>, flags: &[&str], expected: i32) -> Value {
    let mut cmd = cli(home);
    cmd.arg("detect");
    if let Some(dir) = dir {
        cmd.arg(dir);
    }
    let out = cmd.args(flags).arg("--json").output().unwrap();
    assert_eq!(out.status.code(), Some(expected), "{out:?}");
    assert!(out.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!reply.to_string().contains("PrivateGame"));
    reply[if expected == 0 { "data" } else { "error" }].clone()
}
fn fixture(dir: &Path) {
    fs::create_dir_all(dir.join("data/ttdb/graphics")).unwrap();
    let mut header = [0; 64];
    header[..2].copy_from_slice(b"MZ");
    fs::write(dir.join(EXE), header).unwrap();
    fs::write(dir.join("appdata0.rpf"), b"fixture").unwrap();
    fs::write(dir.join(DATA), b"fixture").unwrap();
}
#[test]
fn explicit_detection_is_offline_and_private_by_default() {
    let t = tempdir().unwrap();
    let dir = t.path().join("PrivateGame Folder");
    let home = t.path().join("client");
    fixture(&dir);
    let r = detect(&home, Some(&dir), &[], 0);
    assert_eq!(r["layout_detected"], true);
    assert_eq!(r["play_verified"], false);
    assert!(r["game_build"].is_null());
    assert_eq!(r["saved_now"], false);
    assert!(!home.exists());
    assert_eq!(detect(&home, None, &[], 4)["code"], "GAME_DIR_REQUIRED");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
}
#[test]
fn remembered_selection_is_rechecked_and_removable() {
    let t = tempdir().unwrap();
    let dir = t.path().join("PrivateGame");
    let home = t.path().join("client");
    fixture(&dir);
    assert_eq!(
        detect(&home, Some(&dir), &["--remember"], 0)["saved_now"],
        true
    );
    assert_eq!(
        detect(&home, Some(t.path()), &["--remember"], 3)["code"],
        "GAME_NOT_FOUND"
    );
    assert_eq!(detect(&home, None, &[], 0)["selection"], "remembered");
    fs::remove_file(dir.join(DATA)).unwrap();
    assert_eq!(detect(&home, None, &[], 3)["code"], "INCOMPLETE_GAME");
    assert_eq!(detect(&home, None, &["--forget"], 0)["forgotten"], true);
    assert_eq!(detect(&home, None, &[], 4)["code"], "GAME_DIR_REQUIRED");
    assert!(dir.join(EXE).exists());
}
#[test]
fn launcher_only_empty_and_malformed_inputs_are_rejected() {
    let t = tempdir().unwrap();
    let dir = t.path().join("PrivateGame");
    let home = t.path().join("client");
    assert_eq!(
        detect(&home, Some(&dir), &[], 4)["code"],
        "GAME_DIR_UNAVAILABLE"
    );
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("vodka.exe"), b"launcher").unwrap();
    assert_eq!(detect(&home, Some(&dir), &[], 3)["code"], "GAME_NOT_FOUND");
    fixture(&dir);
    fs::write(dir.join("appdata0.rpf"), b"").unwrap();
    assert_eq!(detect(&home, Some(&dir), &[], 3)["code"], "INCOMPLETE_GAME");
    fs::write(dir.join(EXE), b"MZ").unwrap();
    assert_eq!(
        detect(&home, Some(&dir), &[], 3)["code"],
        "INVALID_GAME_HEADER"
    );
    assert!(!home.exists());
}
#[test]
fn keep_staging_and_records_out_of_the_game_folder() {
    let t = tempdir().unwrap();
    let dir = t.path().join("PrivateGame");
    fixture(&dir);
    let home = dir.join("client");
    assert_eq!(
        detect(&home, Some(&dir), &["--remember"], 4)["code"],
        "GAME_DIR_PROTECTED"
    );
    let out = cli(&home)
        .args(["stage", "reworld/homestead@0.2.0-rc.18", "--root"])
        .arg(&dir)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["error"]["code"],
        "GAME_DIR_PROTECTED"
    );
    assert!(!dir.join("mods").exists());
    assert!(!home.exists());
}
#[cfg(unix)]
#[test]
fn detection_rejects_directory_and_file_links() {
    use std::os::unix::fs::symlink;
    let t = tempdir().unwrap();
    let dir = t.path().join("PrivateGame");
    let home = t.path().join("client");
    fixture(&dir);
    let alias = t.path().join("linked");
    symlink(&dir, &alias).unwrap();
    assert_eq!(detect(&home, Some(&alias), &[], 4)["code"], "LINK_BOUNDARY");
    fs::rename(dir.join("data"), t.path().join("outside")).unwrap();
    symlink(t.path().join("outside"), dir.join("data")).unwrap();
    assert_eq!(detect(&home, Some(&dir), &[], 4)["code"], "LINK_BOUNDARY");
    fs::remove_file(dir.join(EXE)).unwrap();
    symlink(t.path().join("absent"), dir.join(EXE)).unwrap();
    assert_eq!(detect(&home, Some(&dir), &[], 4)["code"], "LINK_BOUNDARY");
}
#[test]
fn mcp_detection_requires_startup_consent_and_cannot_be_redirected() {
    let t = tempdir().unwrap();
    let dir = t.path().join("PrivateGame");
    let home = t.path().join("client");
    fixture(&dir);
    detect(&home, Some(&dir), &["--remember"], 0);
    for allow in [false, true] {
        let mut cmd = cli(&home);
        cmd.arg("mcp");
        if allow {
            cmd.arg("--game-dir").arg(&dir);
        }
        let mut proc = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = proc.stdin.take().unwrap();
        for r in [
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"detect","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"detect","arguments":{"path":dir}}}),
        ] {
            writeln!(input, "{r}").unwrap();
        }
        drop(input);
        let out = proc.wait_with_output().unwrap();
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!text.contains("PrivateGame"));
        let replies: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let tools = replies[0]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.iter().any(|t| t["name"] == "detect"), allow);
        assert!(!tools.iter().any(|t| t["name"] == "scan"));
        if allow {
            assert_eq!(
                replies[1]["result"]["structuredContent"]["layout_detected"],
                true
            );
        } else {
            assert_eq!(replies[1]["result"]["isError"], true);
        }
        assert_eq!(replies[2]["result"]["isError"], true);
    }
}
