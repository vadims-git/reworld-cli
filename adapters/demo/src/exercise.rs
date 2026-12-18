use super::{Error, Filter, Result, Setup};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct Observation {
    pub profile: &'static str,
    pub load_order: Vec<String>,
    pub tint: String,
    pub market: bool,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub reference: String,
    pub digest: String,
    pub observations: Vec<Observation>,
    pub rollback_verified: bool,
    pub sentinel_preserved: bool,
    pub process_started: &'static str,
    pub player_confirmed: &'static str,
}

type Inventory = BTreeMap<String, Vec<u8>>;

fn snapshot(root: &Path) -> Result<Inventory> {
    let mut files = Inventory::new();
    for dir in ["mods", "settings"] {
        for entry in fs::read_dir(root.join(dir))? {
            let item = entry?;
            let key = format!("{dir}/{}", item.file_name().to_string_lossy());
            files.insert(key, fs::read(item.path())?);
        }
    }
    Ok(files)
}

fn check(ok: bool, message: &'static str) -> Result<()> {
    if !ok {
        return Err(Error::new("DEMO_FAILED", message, 7));
    }
    Ok(())
}

/// Only called on our private tree. A newly created file can be removed only if unchanged.
fn switch(root: &Path, owned: &mut Inventory, desired: Inventory) -> Result<()> {
    let actual = snapshot(root)?;
    for (path, original) in owned.iter() {
        if actual.get(path) != Some(original) {
            return Err(Error::new(
                "DRIFT_DETECTED",
                "Managed demo file changed. Preserving it.",
                5,
            ));
        }
    }
    for (path, bytes) in &desired {
        if let Some(old) = owned.get(path) {
            check(old == bytes, "Unexpected content change in fixed fixture")?;
        } else {
            File::create_new(root.join(path))?.write_all(bytes)?;
        }
    }
    for path in owned.keys().filter(|path| !desired.contains_key(*path)) {
        fs::remove_file(root.join(path))?;
    }
    *owned = desired;
    Ok(())
}

fn observe(
    root: &Path,
    owned: &Inventory,
    setup: &Setup,
    profile: &'static str,
) -> Result<Observation> {
    let actual = snapshot(root)?;
    for (path, expected) in &setup.files {
        let wanted = owned.contains_key(path).then_some(expected);
        check(
            actual.get(path) == wanted,
            "Unexpected bytes after profile switch",
        )?;
    }
    let scarf = actual.contains_key("mods/scarf.txt");
    let market = actual.contains_key("mods/market.txt");
    check(actual.contains_key("mods/core.txt"), "Missing framework")?;
    let tint = match (scarf, actual.get("settings/scarf.ini").map(Vec::as_slice)) {
        (true, Some(b"tint=amber\n")) => "amber",
        (false, None) => "default",
        _ => return Err(Error::new("DEMO_FAILED", "Scarf and preset disagree", 7)),
    };
    let load_order = setup
        .lock
        .load_order
        .iter()
        .filter(|id| super::artifact(id).is_some_and(|(path, _)| actual.contains_key(path)))
        .cloned()
        .collect();
    Ok(Observation {
        profile,
        load_order,
        tint: tint.into(),
        market,
    })
}

pub fn run() -> Result<Report> {
    let setup = super::load(None)?;
    let dir = tempfile::Builder::new().prefix("Reworld Demo ").tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("mods"))?;
    fs::create_dir(root.join("settings"))?;
    fs::write(root.join("mods/sentinel.txt"), b"unrelated user data\0\n")?;
    let original = snapshot(root)?;
    let mut owned = Inventory::new();
    let mut observations = vec![];
    for (profile, expected_tint, expected_market) in [
        ("full", "amber", true),
        ("cosmetics", "amber", false),
        ("story", "default", true),
    ] {
        let filter = Filter {
            include: if profile == "full" {
                vec![]
            } else {
                vec![profile.into()]
            },
            ..Default::default()
        };
        let selection = setup.select(&filter)?;
        let desired = selection
            .targets
            .iter()
            .map(|path| (path.clone(), setup.files[path].clone()))
            .collect();
        switch(root, &mut owned, desired)?;
        let result = observe(root, &owned, &setup, profile)?;
        check(
            result.tint == expected_tint
                && result.market == expected_market
                && result.load_order == selection.load_order,
            "Synthetic behavior did not match profile",
        )?;
        observations.push(result);
    }
    switch(root, &mut owned, Inventory::new())?;
    check(
        snapshot(root)? == original,
        "Failed to restore the initial inventory",
    )?;
    dir.close()?;
    Ok(Report {
        reference: setup.manifest.reference(),
        digest: setup.digest,
        observations,
        rollback_verified: true,
        sentinel_preserved: true,
        process_started: "not_run",
        player_confirmed: "not_run",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversal_preserves_an_edit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("mods")).unwrap();
        fs::create_dir(root.join("settings")).unwrap();
        let mut owned = Inventory::new();
        switch(
            root,
            &mut owned,
            BTreeMap::from([("mods/scarf.txt".into(), b"scarf".to_vec())]),
        )
        .unwrap();
        let path = root.join("mods/scarf.txt");
        fs::write(&path, b"hand edit").unwrap();
        assert_eq!(
            switch(root, &mut owned, Inventory::new()).unwrap_err().code,
            "DRIFT_DETECTED"
        );
        assert_eq!(fs::read(path).unwrap(), b"hand edit");
    }
}
