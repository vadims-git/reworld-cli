use reworld_gta6::{profile_bytes, scan};
use std::fs;
use tempfile::tempdir;

#[test]
fn profile_is_not_an_inventory() {
    let v=profile_bytes(br#"{"name":"Sunset","launch":{"vsync":true,"secret":"omit me"},"settings":{"frame_rate":"60"}}"#).unwrap();
    assert_eq!(v["frame_rate"], "60");
    assert_eq!(v["uninspected_fields"], 1);
    assert!(!v.to_string().contains("omit me"));
    assert!(v["game_build"].is_null());
    for bytes in [
        br#"{"name":"Test","launch":{"vsync":true,"vsync":false},"settings":{}}"#.as_slice(),
        br#"{"name":"Test","launch":{},"settings":{},"paths":{}}"#,
        br#"{"name":"Test","launch":{},"settings":{"frame_rate":"script"}}"#,
    ] {
        assert!(profile_bytes(bytes).is_err())
    }
    assert!(profile_bytes(&vec![0; 262145]).is_err());
}
#[test]
fn mismatched_launcher_and_disabled_mods() {
    let root = tempdir().unwrap();
    let dir = root.path();
    fs::write(
        dir.join("vodka.exe"),
        "VODKA-BUILD-ID:0123456789ab-20261217000000;",
    )
    .unwrap();
    fs::write(
        dir.join("vodka-launcher.exe"),
        "VODKA-BUILD-ID:0123456789ab-20261217000001;",
    )
    .unwrap();
    fs::write(
        dir.join("launcher-config.json"),
        r#"{"launch":{"disableNativeMods":true},"paths":{"modsDir":"C:\\Private"}}"#,
    )
    .unwrap();
    fs::create_dir(dir.join("mods")).unwrap();
    fs::write(dir.join("mods/wardrobe.asi.disabled"), "sample").unwrap();
    let result = scan(dir, None, false).unwrap();
    assert_eq!(result["pair_matches"], false);
    assert!(result["version"].is_null());
    assert_eq!(result["mods"][0]["parked"], true);
    assert_eq!(result["native_enabled"], false);
    assert!(result["vise_enabled"].is_null());
    assert!(!result.to_string().contains("Private"))
}
#[test]
fn lmb_and_americas_have_different_priorities() {
    let root = tempdir().unwrap();
    let shared = tempdir().unwrap();
    let dir = root.path();
    fs::create_dir_all(dir.join("bin/mods")).unwrap();
    fs::create_dir(dir.join("mods")).unwrap();
    fs::write(dir.join("mods/Homestead.DLL"), "A").unwrap();
    fs::write(shared.path().join("homestead.dll"), "A").unwrap();
    fs::write(dir.join("mods/hat.asi"), "B").unwrap();
    fs::write(shared.path().join("hat.asi"), "C").unwrap();
    fs::write(dir.join("BUILD.txt"), "larp-more-better v0.6.3 Universal").unwrap();
    fs::write(dir.join("larp-launcher.exe"), "fixture").unwrap();
    let lmb = scan(dir, Some(shared.path()), false).unwrap();
    assert_eq!(lmb["runtime"], "lmb");
    assert_eq!(lmb["version"], "0.6.3");
    assert!(lmb["warnings"].to_string().contains("HOMESTEAD_DUPLICATE"));
    assert!(lmb["warnings"].to_string().contains("MOD_CONFLICT"));
    assert!(
        lmb["mods"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["duplicate"] == (m["folder"] == "shared"))
    );
    fs::write(dir.join("vodka.exe"), "fixture").unwrap();
    assert_eq!(
        scan(dir, None, false).unwrap_err().code,
        "AMBIGUOUS_RUNTIME"
    );
    fs::remove_file(dir.join("larp-launcher.exe")).unwrap();
    let vd = scan(dir, Some(shared.path()), true).unwrap();
    assert!(
        vd["mods"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["duplicate"] == (m["folder"] == "runtime"))
    );
    assert_eq!(fs::read(shared.path().join("hat.asi")).unwrap(), b"C")
}
#[test]
fn city_uses_the_package_marker() {
    let root = tempdir().unwrap();
    let d = root.path();
    fs::create_dir(d.join("bin")).unwrap();
    fs::write(d.join("bin/larp.exe"), "fixture").unwrap();
    assert_eq!(scan(d, None, false).unwrap_err().code, "UNKNOWN_RUNTIME");
    fs::write(d.join("BUILD.txt"), "LarpCity v1.3.1 - Windows AMD\nNVIDIA").unwrap();
    let v = scan(d, None, false).unwrap();
    assert_eq!(v["variant"], "amd");
    assert_eq!(v["version"], "1.3.1")
}
#[cfg(unix)]
#[test]
fn rejects_links_below_chosen_folder() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    fs::write(root.path().join("vodka.exe"), "fixture").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("mods")).unwrap();
    assert_eq!(
        scan(root.path(), None, false).unwrap_err().code,
        "LINK_BOUNDARY"
    )
}
