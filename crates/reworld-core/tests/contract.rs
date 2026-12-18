use reworld_core::{Asset, Filter, Lock, Manifest, Result, decode, select, sha256};
use serde_json::{Value, json};

const MANIFEST: &str = include_str!("../../../examples/amber-valley/setup.toml");
const LOCK: &str = include_str!("../../../examples/amber-valley/mods.lock");
const ASSETS: &str = include_str!("../../../examples/amber-valley/assets.toml");

// Keep the manifest hash consistent so failures exercise semantic validation.
fn edited(text: &str, edit_lock: impl FnOnce(&mut Value)) -> Result<(Manifest, Lock, Vec<Asset>)> {
    let mut lock: Value = serde_json::from_str(LOCK).unwrap();
    lock["setup_sha256"] = json!(sha256(text.as_bytes()));
    edit_lock(&mut lock);
    decode(
        text.as_bytes(),
        lock.to_string().as_bytes(),
        Some(ASSETS.as_bytes()),
    )
}

#[test]
fn golden_manifest_preserves_every_original_byte() {
    assert_eq!(
        sha256(MANIFEST.as_bytes()),
        "0f8b2efbcea0e949afdd0cf5f81888d46b5a5c530ffbfb9d1a740bce924a0e55"
    );
    assert!(decode(MANIFEST.as_bytes(), LOCK.as_bytes(), None).is_ok());
}

#[test]
fn checks_identity_schema_and_unknown_fields() {
    for s in [
        "Alice",
        "con",
        "foo/bar",
        "dev.local",
        "lpt4",
        "-leading",
        "trailing-",
    ] {
        assert!(edited(&MANIFEST.replace("alice", s), |_| {}).is_err());
    }
    assert!(edited(&MANIFEST.replacen("1.0.0", "01.0.0", 1), |_| {}).is_err());
    assert_eq!(
        edited(MANIFEST, |l| l["schema"] = json!(2))
            .unwrap_err()
            .code,
        "UNSUPPORTED_SCHEMA"
    );
    assert!(edited(&format!("run = \"example\"\n{MANIFEST}"), |_| {}).is_err());
}

#[test]
fn graph_rejects_cycles_unknown_edges_orphans_and_duplicate_nodes() {
    for input in [
        MANIFEST.replacen("requires = []", "requires = [\"demo/scarf\"]", 1),
        MANIFEST.replacen(
            "requires = [\"demo/core\"]",
            "requires = [\"demo/missing\"]",
            1,
        ),
        MANIFEST.replace("requires = [\"demo/core\"]", "requires = []"),
        MANIFEST.replace("demo/market", "demo/scarf"),
    ] {
        assert_eq!(edited(&input, |_| {}).unwrap_err().code, "INVALID_MANIFEST");
    }
    let conflict = MANIFEST.replacen("conflicts = []", "conflicts = [\"demo/market\"]", 1);
    assert_eq!(edited(&conflict, |_| {}).unwrap_err().code, "CONFLICT");
    assert!(
        edited(MANIFEST, |l| l["load_order"] =
            json!(["demo/core", "demo/scarf", "demo/scarf"]))
        .is_err()
    );
}

#[test]
fn malformed_and_duplicate_paths_fail_on_every_host() {
    for target in [
        "../core.txt",
        "/tmp/file.txt",
        "mods/CON.txt",
        "mods/aux.txt",
        "mods/scarf.txt",
        "mods/scarf.txt:data",
        "mods/SCARF.txt",
        r"C:\secret",
        r"mods\core.txt",
    ] {
        let e = edited(MANIFEST, |l| l["artifacts"][0]["target"] = json!(target)).unwrap_err();
        assert_eq!(e.code, "UNSAFE_PATH", "{target}");
    }
}

#[test]
fn mixed_package_asks_for_review() {
    let text = MANIFEST.replace(
        "categories = [\"cosmetics\"]",
        "categories = [\"cosmetics\", \"story\"]",
    );
    let (m, l, a) = edited(&text, |_| {}).unwrap();
    let filter = Filter {
        include: vec!["cosmetics".into()],
        ..Default::default()
    };
    assert_eq!(
        select(&m, &l, &a, &filter).unwrap_err().code,
        "MIXED_CATEGORY"
    );
}

#[test]
fn assets_must_have_a_unique_id_and_a_known_owner() {
    for text in [
        ASSETS.replace("demo/scarf", "demo/missing"),
        format!(
            "{ASSETS}\n[[assets]]\nid='amber-scarf'\nname='other'\ntype='clothing'\ncomponent='demo/core'\n"
        ),
    ] {
        assert!(decode(MANIFEST.as_bytes(), LOCK.as_bytes(), Some(text.as_bytes())).is_err());
    }
}

#[test]
fn transitive_selection_retains_load_order_and_full_exclusion_chain() {
    let text = MANIFEST.replace(
        "requires = [\"demo/core\"]\nconflicts = []\n\n[[configs]]",
        "requires = [\"demo/scarf\"]\nconflicts = []\n\n[[configs]]",
    );
    let (m, l, a) = edited(&text, |_| {}).unwrap();
    let mut filter = Filter {
        include: vec!["story".into()],
        ..Default::default()
    };
    let selected = select(&m, &l, &a, &filter).unwrap();
    assert_eq!(selected.required, ["demo/core", "demo/scarf"]);
    assert_eq!(selected.load_order, l.load_order);
    filter.exclude.push("framework".into());
    let e = select(&m, &l, &a, &filter).unwrap_err();
    assert!(e.message.contains("demo/market -> demo/scarf -> demo/core"));
}
