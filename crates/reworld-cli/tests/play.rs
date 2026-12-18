use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_rw");
const BUILTIN: &str = "reworld/gta6-homestead";
const RECIPE: &[u8] = include_bytes!("../../../examples/homestead-vodka.json");

fn call(dir: &Path, args: &[&str], exit: i32) -> Value {
    let output = Command::new(BIN)
        .current_dir(dir)
        .env("RW_HOME", dir.join("home"))
        .env("RW_ORIGIN", "invalid origin - offline only")
        .stdin(Stdio::null())
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["ok"], exit == 0);
    assert!(!result.to_string().contains(dir.to_str().unwrap()));
    result[if exit == 0 { "data" } else { "error" }].clone()
}

#[test]
fn offline_plan_and_dry_run_never_claim_play_or_write() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let plan = call(dir, &["plan", BUILTIN], 0);
    assert_eq!(plan["play_verified"], false);
    assert_eq!(plan["sha256"], reworld_core::sha256(RECIPE));
    assert_eq!(
        plan["components"][0]["ref"],
        reworld_gta6::native::HOMESTEAD.reference
    );
    fs::write(dir.join("setup.json"), RECIPE).unwrap();
    for target in [BUILTIN, "setup.json"] {
        assert_eq!(
            call(dir, &["play", target, "--dry-run"], 4)["code"],
            "GAME_DIR_REQUIRED"
        );
    }
    assert_eq!(
        call(dir, &["play", BUILTIN, "--dry-run", "--remember"], 2)["code"],
        "INVALID_ARGUMENT"
    );
    assert!(!dir.join("home").exists());
}

#[test]
fn unreviewed_instructions_and_drift_are_blocked_before_local_selection() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let clean: Value = serde_json::from_slice(RECIPE).unwrap();
    for (field, value, code, exit) in [
        ("command", json!("touch unexpected"), "INVALID_MANIFEST", 2),
        ("runtime", json!("custom"), "UNSUPPORTED_SETUP", 3),
        ("game", json!("other"), "UNSUPPORTED_SETUP", 3),
        (
            "components",
            json!([clean["components"][0], clean["components"][0]]),
            "UNSUPPORTED_SETUP",
            3,
        ),
        (
            "components",
            json!([{"ref":reworld_gta6::native::HOMESTEAD.reference,"sha256":"tampered"}]),
            "HASH_MISMATCH",
            5,
        ),
    ] {
        let mut v = clean.clone();
        v[field] = value;
        fs::write(dir.join("setup.json"), v.to_string()).unwrap();
        assert_eq!(
            call(dir, &["play", "setup.json", "--dry-run"], exit)["code"],
            code
        );
    }
    assert!(!dir.join("unexpected").exists());
    assert!(!dir.join("home").exists());
}

#[test]
fn altered_runner_fails_closed_even_when_game_layout_is_valid() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("game/data/ttdb/graphics")).unwrap();
    fs::write(dir.join("game/appdata0.rpf"), "x").unwrap();
    fs::write(dir.join("game/data/ttdb/graphics/ttdb_graphics.ttpf"), "x").unwrap();
    fs::write(
        dir.join("game/game_scarlett_master.exe"),
        format!("MZ{}", "0".repeat(62)),
    )
    .unwrap();
    fs::create_dir(dir.join("launcher")).unwrap();
    fs::write(dir.join("launcher/vodka.exe"), "untrusted").unwrap();
    let err = call(
        dir,
        &[
            "play",
            BUILTIN,
            "--dry-run",
            "--game-dir",
            "game",
            "--root",
            "launcher",
        ],
        5,
    );
    assert_eq!(err["code"], "HASH_MISMATCH");
    assert!(!dir.join("launcher/mods").exists());
    assert!(!dir.join("home").exists());
}
