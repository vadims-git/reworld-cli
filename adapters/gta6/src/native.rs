//! Explicit staging of reviewed native packages. Catalog data cannot supply
//! an executable, an extraction path, a hash to trust or an install command.
use super::{MIB, check_path, read, scan, selected};
use reworld_core::{Error, Result, release_digest, sha256};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
    path::Path,
};

pub struct Package {
    pub reference: &'static str,
    pub source: &'static str,
    pub archive: &'static str,
    pub mirror: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    count: usize,
    unpacked: u64,
    tree: &'static str,
}
pub const HOMESTEAD: Package = Package {
    reference: "reworld/homestead@0.2.0-rc.18",
    source: "https://git.gtahub.st/seven/homestead/releases/tag/v0.2.0-rc.18",
    archive: "https://git.gtahub.st/seven/homestead/releases/download/v0.2.0-rc.18/Homestead-0.2.0-rc.18.zip",
    mirror: "https://lucia.st/git/seven/homestead/v0.2.0-rc.18/16863/Homestead-0.2.0-rc.18.zip",
    sha256: "6d6d92d82ed1a35d8d3c01b6a51cddf785282aadc47f1e878ea0442bc7b541b9",
    size: 65_949_209,
    count: 642,
    unpacked: 65_847_107,
    tree: "sha256:1e6ce06fdd145d779328b22f03bc21c43a5fe7d0c4c2189862303d29f07e6183",
};
pub(crate) const PLUGIN: &str = "7ac7ea18eca2d5097e6bab2c7f41c4020e9262db7f63fe15581d5e1dbcee8fc9";
pub fn reference_only(hash: &str) -> bool {
    hash == HOMESTEAD.sha256
        || hash == PLUGIN
        || hash == "a23db4a62952955b6ec34a33dce0e828a350277f2c9d66fa27432d1214864543"
}

pub fn package(reference: &str) -> Result<&'static Package> {
    match reference {
        r if r == HOMESTEAD.reference || r == "seven/homestead@0.2.0-rc.18" => Ok(&HOMESTEAD),
        _ => Err(Error::new(
            "UNSUPPORTED_PACKAGE",
            "No reviewed native package for this reference. Check the original provider.",
            3,
        )),
    }
}
fn invalid() -> Error {
    Error::new(
        "INVALID_PACKAGE",
        "Unexpected layout or file type in the native package.",
        5,
    )
}
fn allowed(name: &str) -> bool {
    if name == "homestead.dll" {
        return true;
    }
    let Some((parent, file)) = name.rsplit_once('/') else {
        return false;
    };
    matches!(
        parent,
        "Homestead" | "Homestead/pets" | "Homestead/pictures" | "Homestead/properties"
    ) && file.len() <= 100
        && !file.starts_with('.')
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && matches!(
            file.rsplit_once('.'),
            Some((_, "txt" | "md" | "tsv" | "png" | "jpg"))
        )
}

// Only stored ZIP entries are needed by the reviewed release. Check the
// complete archive before parsing it and the resulting files before publication.
fn extract(bytes: &[u8], dir: &Path, p: &Package) -> Result<()> {
    if bytes.len() as u64 != p.size || sha256(bytes) != p.sha256 {
        return Err(Error::mismatch("Provider archive"));
    }
    unpack(bytes, dir, p)
}
fn unpack(bytes: &[u8], dir: &Path, p: &Package) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if zip.len() != p.count {
        return Err(invalid());
    }
    let mut remaining = p.unpacked;
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(|_| invalid())?;
        let name = std::str::from_utf8(file.name_raw()).map_err(|_| invalid())?;
        if !allowed(name)
            || !file.is_file()
            || file.is_symlink()
            || file.encrypted()
            || file.compression() != zip::CompressionMethod::Stored
            || file.size() > remaining.min(16 * MIB)
        {
            return Err(invalid());
        }
        let dest = dir.join(name);
        fs::create_dir_all(dest.parent().ok_or_else(invalid)?)?;
        let mut out = fs::File::create_new(dest)?;
        let size = file.size();
        if std::io::copy(&mut file.take(size + 1), &mut out)? != size {
            return Err(invalid());
        }
        out.flush()?;
        remaining -= size;
    }
    if remaining != 0 {
        return Err(invalid());
    }
    verify_tree(dir, p)
}
fn verify_tree(dir: &Path, p: &Package) -> Result<()> {
    let mut hashes = BTreeMap::new();
    let mut pending = vec![String::new()];
    let mut remaining = p.unpacked;
    while let Some(prefix) = pending.pop() {
        let base = dir.join(&prefix);
        check_path(&base)?;
        for entry in fs::read_dir(&base)? {
            let e = entry?;
            let name = prefix.clone() + e.file_name().to_str().ok_or_else(invalid)?;
            if e.file_type()?.is_dir()
                && matches!(
                    name.as_str(),
                    "Homestead" | "Homestead/pets" | "Homestead/pictures" | "Homestead/properties"
                )
            {
                pending.push(name + "/");
                continue;
            }
            if !allowed(&name) || hashes.len() >= p.count {
                return Err(invalid());
            }
            let b = read(&e.path(), remaining.min(16 * MIB))?;
            remaining -= b.len() as u64;
            hashes.insert(name, sha256(&b));
        }
    }
    let index = hashes
        .iter()
        .map(|(name, hash)| (name.as_str(), hash.clone()))
        .collect();
    if remaining != 0 || hashes.len() != p.count || release_digest(index)? != p.tree {
        return Err(Error::mismatch("Staged files"));
    }
    Ok(())
}
fn publish(from: &Path, to: &Path) -> Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(std::io::Error::from)?;
    }
    #[cfg(windows)]
    // MoveFileExW without REPLACE_EXISTING also rejects an empty directory.
    renamore::rename_exclusive(from, to)?;
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    return Err(Error::new(
        "UNSUPPORTED_OS",
        "No exclusive directory rename on this OS.",
        3,
    ));
    Ok(())
}
fn validate_runtime(root: &Path) -> Result<Value> {
    let s = scan(root, None, false)?;
    if s["runtime"] != "vodka" || s["version"] != "0.7.7" || s["pair_matches"] != true {
        return Err(Error::new(
            "INCOMPATIBLE_RUNTIME",
            "Choose a matched VODKA 0.7.7 release directory.",
            3,
        ));
    }
    Ok(s)
}
fn report(p: &Package, s: &Value, staged: bool) -> Value {
    json!({"reference":p.reference,"runtime":s["runtime"],"version":s["version"],"variant":s["variant"],
        "files":p.count,"bytes":p.unpacked,"tree":p.tree,"archive_sha256":p.sha256,
        "staged_now":staged,"files_verified":true,"plugin_loaded":null,"play_verified":false,
        "native_enabled":s["native_enabled"],"warnings":s["warnings"]})
}
pub fn verify(reference: &str, root: &Path) -> Result<Value> {
    let p = package(reference)?;
    let root = selected(root)?;
    let s = validate_runtime(&root)?;
    if s["mods"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|m| m["plugin_ref"] == reference && m["parked"] == true)
    }) {
        return Err(Error::new(
            "PLUGIN_DISABLED",
            "Homestead is disabled in this launcher. Check the Mods tab.",
            3,
        ));
    }
    verify_tree(&root.join("mods"), p)?;
    Ok(report(p, &s, false))
}
pub fn stage(
    reference: &str,
    root: &Path,
    archive: Option<&Path>,
    fetch: impl FnOnce(&Package) -> Result<Vec<u8>>,
) -> Result<Value> {
    let p = package(reference)?;
    let root = selected(root)?;
    check_path(&root)?;
    let exe = root.join(super::detect::EXE);
    check_path(&exe)?;
    if exe.try_exists()? {
        return Err(Error::new(
            "GAME_DIR_PROTECTED",
            "Choose a separate launcher copy outside the base game directory.",
            4,
        ));
    }
    let dest = root.join("mods");
    check_path(&dest)?;
    if dest.try_exists()? {
        return Err(Error::new(
            "MODS_EXIST",
            "Existing mods folder preserved. Use --check or choose a fresh launcher copy.",
            5,
        ));
    }
    let s = validate_runtime(&root)?;
    if s["native_enabled"] == false || s["warnings"] != json!(["GAME_BUILD_UNVERIFIED"]) {
        return Err(Error::new(
            "LAUNCHER_OVERRIDE",
            "Check native mods, extra folders and the selected runtime in VODKA.",
            3,
        ));
    }
    let bytes = match archive {
        Some(file) => read(&selected(file)?, p.size)?,
        None => fetch(p)?,
    };
    let temp = tempfile::Builder::new()
        .prefix(".rw-stage-")
        .tempdir_in(&root)?;
    extract(&bytes, temp.path(), p)?;
    publish(temp.path(), &dest)?;
    Ok(report(p, &s, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tempdir() -> std::io::Result<tempfile::TempDir> {
        // Match selected() in production where /var or /tmp can be an OS link.
        tempfile::tempdir_in(std::env::temp_dir().canonicalize()?)
    }
    use zip::write::SimpleFileOptions;

    const SAMPLE: Package = Package {
        count: 2,
        unpacked: 8,
        tree: "sha256:5d74478fd4716a2054c3d8cc7972e787ec64b01e56f93adc3e554a16f9afbd00",
        ..HOMESTEAD
    };
    fn fixture(filename: &str) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [(filename, b"data"), ("homestead.dll", b"fake")] {
            z.start_file(
                name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }
    #[test]
    fn tree_covers_all_files_and_rejects_drift() {
        let dir = tempdir().unwrap();
        let data = fixture("Homestead/README.md");
        unpack(&data, dir.path(), &SAMPLE).unwrap();
        fs::write(dir.path().join("Homestead/README.md"), "edit").unwrap();
        assert_eq!(
            verify_tree(dir.path(), &SAMPLE).unwrap_err().code,
            "HASH_MISMATCH"
        );
        fs::write(dir.path().join("other.dll"), "extra").unwrap();
        assert_eq!(
            verify_tree(dir.path(), &SAMPLE).unwrap_err().code,
            "INVALID_PACKAGE"
        );
    }
    #[test]
    fn invalid_pins_rejected_before_extraction() {
        let dir = tempdir().unwrap();
        let data = fixture("Homestead/README.md");
        let p = Package {
            size: data.len() as u64,
            ..SAMPLE
        };
        assert_eq!(
            extract(&data, dir.path(), &p).unwrap_err().code,
            "HASH_MISMATCH"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
    #[test]
    fn traversal_or_unreviewed_native_file_is_refused() {
        let dir = tempdir().unwrap();
        let child = tempdir_in(dir.path());
        for path in [
            "../escape.txt",
            "Homestead/../escape.txt",
            "Homestead/second.dll",
            r"Homestead\other.asi",
            "Homestead/text.md:stream",
            "/escape.txt",
            "Homestead/.hidden.txt",
        ] {
            assert!(!allowed(path));
            assert!(unpack(&fixture(path), child.path(), &SAMPLE).is_err());
        }
        assert!(!dir.path().join("escape.txt").exists());
    }
    fn tempdir_in(root: &Path) -> tempfile::TempDir {
        tempfile::tempdir_in(root).unwrap()
    }
    #[test]
    fn exclusive_commit_preserves_existing_directory() {
        let dir = tempdir().unwrap();
        let tmp = tempdir_in(dir.path());
        let target = dir.path().join("mods");
        fs::create_dir(&target).unwrap();
        fs::write(tmp.path().join("homestead.dll"), "fixture").unwrap();
        assert!(publish(tmp.path(), &target).is_err());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        fs::remove_dir(&target).unwrap();
        publish(tmp.path(), &target).unwrap();
        assert_eq!(fs::read(target.join("homestead.dll")).unwrap(), b"fixture");
    }
    #[test]
    fn unpaired_runner_cannot_download_or_stage() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("vodka.exe"), "fixture").unwrap();
        let e = stage(HOMESTEAD.reference, dir.path(), None, |_| {
            panic!("premature download")
        })
        .unwrap_err();
        assert_eq!(e.code, "INCOMPATIBLE_RUNTIME");
        assert!(!dir.path().join("mods").exists());
    }
    #[cfg(unix)]
    #[test]
    fn verification_never_follows_a_link() {
        let dir = tempdir().unwrap();
        let data = fixture("Homestead/README.md");
        unpack(&data, dir.path(), &SAMPLE).unwrap();
        let path = dir.path().join("Homestead/README.md");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(dir.path().join("homestead.dll"), path).unwrap();
        assert_eq!(
            verify_tree(dir.path(), &SAMPLE).unwrap_err().code,
            "LINK_BOUNDARY"
        );
    }
}
