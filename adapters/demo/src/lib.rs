//! The only writable installation is an internal temporary fixture.
//! No caller-supplied path can reach the demonstration writer.
mod exercise;
mod source;
pub use exercise::{Report, run};

use reworld_core::{self as core, Asset, Error, Filter, Lock, Manifest, Result, Selection, sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub struct Setup {
    manifest: Manifest,
    lock: Lock,
    assets: Vec<Asset>,
    digest: String,
    files: BTreeMap<String, Vec<u8>>,
}

impl Setup {
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    pub fn assets(&self) -> &[Asset] {
        &self.assets
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn select(&self, filter: &Filter) -> Result<Selection> {
        core::select(&self.manifest, &self.lock, &self.assets, filter)
    }
}

fn artifact(id: &str) -> Option<(&'static str, &'static [u8])> {
    match id {
        "demo/core" => Some(("mods/core.txt", include_bytes!("../fixtures/core.txt"))),
        "demo/scarf" => Some(("mods/scarf.txt", include_bytes!("../fixtures/scarf.txt"))),
        "demo/market" => Some(("mods/market.txt", include_bytes!("../fixtures/market.txt"))),
        _ => None,
    }
}

fn unsupported() -> Error {
    Error::new(
        "UNSUPPORTED_CAPABILITY",
        "Only the data-only Demo 1.0 fixture layout is supported.",
        3,
    )
}

/// Read the embedded release by default. Local setup content is never executed.
pub fn load(folder: Option<&Path>) -> Result<Setup> {
    let source = source::Source::new(folder)?;
    let setup = source.read("setup.toml")?;
    let lock_bytes = source.read("mods.lock")?;
    let index = source.optional("assets.toml")?;
    let (manifest, lock, assets) = core::decode(&setup, &lock_bytes, index.as_deref())?;
    let game = &manifest.game;
    if game.id != "demo"
        || game.adapter != "demo"
        || game.build != "1.0"
        || game.loader != "demo-loader"
        || game.loader_version != "1.0"
        || manifest.modes != ["singleplayer"]
    {
        return Err(unsupported());
    }
    let mut portable = BTreeMap::from([
        ("setup.toml", sha256(&setup)),
        ("mods.lock", sha256(&lock_bytes)),
        ("README.md", sha256(&source.read("README.md")?)),
        ("CHANGELOG.md", sha256(&source.read("CHANGELOG.md")?)),
    ]);
    if let Some(bytes) = index {
        portable.insert("assets.toml", sha256(&bytes));
    }

    let mut files = BTreeMap::new();
    for a in &lock.artifacts {
        let (target, bytes) = artifact(&a.component).ok_or_else(unsupported)?;
        if a.target != target
            || a.distribution != "original"
            || a.source_kind != "registry"
            || a.format != "file"
        {
            return Err(unsupported());
        }
        if a.size != bytes.len() as u64 || a.sha256 != sha256(bytes) {
            return Err(Error::mismatch(target));
        }
        files.insert(target.to_owned(), bytes.to_owned());
    }
    for cfg in &manifest.configs {
        if cfg.file != "configs/scarf.ini"
            || cfg.owner_component != "demo/scarf"
            || cfg.target != "settings/scarf.ini"
        {
            return Err(unsupported());
        }
        let bytes = source.read("configs/scarf.ini")?;
        let hash = sha256(&bytes);
        let expected = lock
            .configs
            .iter()
            .find(|c| c.file == cfg.file)
            .ok_or_else(unsupported)?;
        if expected.size != bytes.len() as u64 || expected.sha256 != hash {
            return Err(Error::mismatch(&cfg.file));
        }
        if !matches!(
            bytes.as_slice(),
            b"tint=amber\n" | b"tint=green\n" | b"tint=blue\n"
        ) {
            return Err(Error::invalid("Unrecognized demo preset"));
        }
        portable.insert("configs/scarf.ini", hash);
        files.insert(cfg.target.clone(), bytes);
    }
    let digest = core::release_digest(portable)?;
    Ok(Setup {
        manifest,
        lock,
        assets,
        digest,
        files,
    })
}
