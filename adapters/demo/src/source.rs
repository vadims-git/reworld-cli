use reworld_core::{Error, Result};
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read};
use std::path::Path;

const MAX_SIZE: u64 = 1024 * 1024;

pub(super) struct Source<'a>(Option<&'a Path>);

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject all reparse points, including junctions.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn unsafe_path() -> Error {
    Error::new(
        "UNSAFE_PATH",
        "Choose a regular demo workspace without symlinks or special files.",
        5,
    )
}

fn check_dir(path: &Path) -> Result<()> {
    let info = fs::symlink_metadata(path)?;
    if is_link(&info) || !info.is_dir() {
        return Err(unsafe_path());
    }
    Ok(())
}

impl<'a> Source<'a> {
    pub fn new(folder: Option<&'a Path>) -> Result<Self> {
        if let Some(path) = folder {
            check_dir(path)?;
        }
        Ok(Self(folder))
    }

    pub fn read(&self, name: &'static str) -> Result<Vec<u8>> {
        self.optional(name)?.ok_or_else(|| {
            Error::new(
                "MISSING_FILE",
                format!("Restore the required {name} file."),
                3,
            )
        })
    }

    pub fn optional(&self, name: &'static str) -> Result<Option<Vec<u8>>> {
        // Only source-code constants are admissible, even for the local reader.
        macro_rules! bundled {
            ($file:literal) => {
                include_bytes!(concat!("../../../examples/amber-valley/", $file))
            };
        }
        let data: &[u8] = match name {
            "setup.toml" => bundled!("setup.toml"),
            "mods.lock" => bundled!("mods.lock"),
            "README.md" => bundled!("README.md"),
            "CHANGELOG.md" => bundled!("CHANGELOG.md"),
            "configs/scarf.ini" => bundled!("configs/scarf.ini"),
            "assets.toml" => bundled!("assets.toml"),
            _ => return Err(unsafe_path()),
        };
        let Some(root) = self.0 else {
            return Ok(Some(data.to_vec()));
        };
        if name.starts_with("configs/") {
            check_dir(&root.join("configs"))?;
        }
        let path = root.join(name);
        let info = match fs::symlink_metadata(&path) {
            Ok(info) => info,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if is_link(&info) || !info.is_file() {
            return Err(unsafe_path());
        }
        let mut bytes = vec![];
        File::open(path)?
            .take(MAX_SIZE + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_SIZE {
            return Err(Error::new(
                "FILE_TOO_LARGE",
                format!("{name} exceeds 1 MiB."),
                2,
            ));
        }
        Ok(Some(bytes))
    }
}
