//! Single-player launch from a private copy of the reviewed Linux runtime.
//! Nothing under the player's game or original launcher is a staging target.
use super::{LAUNCHER, MIB, RUNTIME, check_path, detect, native, read, selected};
use reworld_core::{Error, Result, release_digest, sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const SUPPORTED: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));
const SHADERS: &str = "sha256:ce7bd2fd34eee19e7de1759334732af7c6218d5f6e2c5d4fb66972f7e23b3e11";
// VODKA 0.7.7 Linux x86_64. The scripts are executable code too.
const REQUIRED: &[(&str, &str)] = &[
    ("vodka.exe", RUNTIME),
    ("vodka-launcher", LAUNCHER),
    (
        "linux/run.sh",
        "6332d4381f186ba72ee36307d2f820c9c2b08c0c8cfb078a89d61b08bdb9ba2a",
    ),
    (
        "linux/common.sh",
        "eba8b11a6f623540325abd683b6bd870b2cf4028e00c600ed5b0b49a453dfa7a",
    ),
];
// A configured Proton installation may supply these itself. Only copy known
// sidecars. Other local files, launcher settings and mods stay behind.
const OPTIONAL: &[(&str, &str)] = &[
    (
        "d3dcompiler_47.dll",
        "3e56c1a0867aa04cbca948b3664fcac5d51275865cd044a45a3fd6ce636ee914",
    ),
    (
        "d3d12.dll",
        "c53ef84c0948df474b71c50c70dfd3e885101af3a5582c276a48e181e760c90b",
    ),
    (
        "d3d12core.dll",
        "9718e470804f3f1bd78fa2cb6af8dbecbb1b2184d2becab35b513723be8a5340",
    ),
    (
        "dxgi.dll",
        "45051464bb0f50bb14d4773b81c8743712624eb2273fae627fea4c14f535ff4b",
    ),
];

fn incompatible() -> Error {
    Error::new(
        "INCOMPATIBLE_RUNTIME",
        "Select a complete VODKA 0.7.7 Linux x86_64 folder with --root.",
        3,
    )
}

// Retain the checked bytes so a later copy never reopens a source by name.
fn runtime_files(root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for &(name, digest) in REQUIRED.iter().chain(OPTIONAL) {
        let path = root.join(name);
        check_path(&path)?;
        if !path.try_exists()? {
            if OPTIONAL.iter().any(|(file, _)| *file == name) {
                continue;
            }
            return Err(incompatible());
        }
        let bytes = read(&path, 48 * MIB)?;
        if sha256(&bytes) != digest {
            return Err(Error::mismatch(name));
        }
        files.insert(name.into(), bytes);
    }
    let mut remaining = 16 * MIB;
    let mut hashes = BTreeMap::new();
    for prefix in ["", "nvidia-od/"] {
        let dir = root.join("shader-replace").join(prefix);
        check_path(&dir)?;
        for entry in fs::read_dir(dir).map_err(|_| incompatible())? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| incompatible())?;
            if prefix.is_empty() && name == "nvidia-od" && entry.file_type()?.is_dir() {
                continue;
            }
            if hashes.len() >= 183 || !entry.file_type()?.is_file() {
                return Err(incompatible());
            }
            let bytes = read(&entry.path(), remaining)?;
            remaining -= bytes.len() as u64;
            let name = format!("{prefix}{name}");
            hashes.insert(name.clone(), sha256(&bytes));
            files.insert(Path::new("shader-replace").join(name), bytes);
        }
    }
    if release_digest(
        hashes
            .iter()
            .map(|(n, h)| (n.as_str(), h.clone()))
            .collect(),
    )? != SHADERS
    {
        return Err(Error::mismatch("VODKA shader replacements"));
    }
    Ok(files)
}

pub struct Launch {
    game: PathBuf,
    root: PathBuf,
    state: PathBuf,
    files: BTreeMap<PathBuf, Vec<u8>>,
}

fn private_home(home: &Path, game: &Path, root: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(home)?;
    if home.as_os_str().is_empty()
        || absolute
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(Error::invalid(
            "Use a Reworld home without parent components.",
        ));
    }
    // A logical /home can resolve to /var/home on Bazzite. Resolve before
    // checking overlap, including when the last directory does not yet exist.
    let mut existing = absolute.as_path();
    while existing.symlink_metadata().is_err() {
        existing = existing
            .parent()
            .ok_or_else(|| Error::invalid("Invalid Reworld home."))?;
    }
    let home = existing
        .canonicalize()?
        .join(absolute.strip_prefix(existing).expect("ancestor"));
    let state = home.join("play/gta6-homestead");
    for path in [&state, &home.join("library")] {
        check_path(path)?;
        if [game, root]
            .iter()
            .any(|p| path.starts_with(p) || p.starts_with(path))
        {
            return Err(Error::new(
                "GAME_DIR_PROTECTED",
                "Keep Reworld storage separate from the game and launcher.",
                4,
            ));
        }
    }
    if home.starts_with(game) || home.starts_with(root) {
        return Err(Error::new(
            "GAME_DIR_PROTECTED",
            "Choose a Reworld home outside the game and launcher.",
            4,
        ));
    }
    for name in ["data", "cache", "prefix"] {
        check_path(&state.join(name))?;
    }
    Ok(state)
}

pub fn inspect(game: &Path, root: &Path, home: &Path) -> Result<Launch> {
    detect(game)?;
    let game = game.canonicalize()?;
    let root = selected(root)?;
    check_path(&root)?;
    if !root.is_dir() {
        return Err(incompatible());
    }
    let root = root.canonicalize()?;
    if root.starts_with(&game) || game.starts_with(&root) {
        return Err(Error::new(
            "GAME_DIR_PROTECTED",
            "Choose a launcher separate from the game.",
            4,
        ));
    }
    let state = private_home(home, &game, &root)?;
    let files = runtime_files(&root)?;
    Ok(Launch {
        game,
        root,
        state,
        files,
    })
}

// Pass desktop, driver and compatibility settings only. In particular do not
// forward shell startup hooks, mod overrides, application tokens or save paths.
fn runner(game: &Path, runtime: &Path, state: &Path, preflight: bool) -> Command {
    let mut cmd = Command::new("/bin/bash");
    cmd.env_clear();
    for name in [
        "HOME",
        "USER",
        "LOGNAME",
        "LANG",
        "LC_ALL",
        "PATH",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "DBUS_SESSION_BUS_ADDRESS",
        "PULSE_SERVER",
        "PIPEWIRE_REMOTE",
        "LD_LIBRARY_PATH",
        "VK_DRIVER_FILES",
        "VK_ICD_FILENAMES",
        "__EGL_EXTERNAL_PLATFORM_CONFIG_DIRS",
        "__EGL_VENDOR_LIBRARY_FILENAMES",
        "GBM_BACKEND",
        "GBM_BACKENDS_PATH",
        "DISABLE_LAYER_AMD_SWITCHABLE_GRAPHICS_1",
        "DRI_PRIME",
        "__NV_PRIME_RENDER_OFFLOAD",
        "__GLX_VENDOR_LIBRARY_NAME",
        "VODKA_RUNNER",
        "WINE",
        "PROTONPATH",
        "STEAM_COMPAT_CLIENT_INSTALL_PATH",
        "WINEDEBUG",
    ] {
        if let Some(value) = env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd.current_dir(runtime)
        .args(["--noprofile", "--norc"])
        .arg(runtime.join("linux/run.sh"))
        .arg(game);
    if preflight {
        cmd.arg("--print-env");
    } else {
        cmd.args(["--", "--console", "series-s"]);
    }
    cmd.env("VODKA_EXPECTED_CORE", runtime.join("vodka.exe"))
        .env("LARP_LINUX_DATA", state.join("data"))
        .env("LARP_LINUX_CACHE", state.join("cache"))
        .env("WINEPREFIX", state.join("prefix"))
        .env("LARP_LAZY_PIPELINES", "1")
        .env("LARP_FRAME_GENERATION", "off")
        .env("LARP_RESOLUTION", "1920x1080")
        .env("WINEDLLOVERRIDES", "mscoree,mshtml,winemenubuilder.exe=")
        .env("DXVK_CONFIG", "dxgi.hideNvidiaGpu = False")
        .env("DXVK_LOG_PATH", state)
        .stdin(Stdio::null());
    cmd
}

// Do not return paths or arbitrary child output in the machine-readable envelope.
fn prerequisite(stderr: &[u8]) -> &'static str {
    let line = String::from_utf8_lossy(stderr);
    if line.contains("umu-launcher") {
        "Install umu-launcher so VODKA can find umu-run."
    } else if line.contains("Proton") || line.contains("PROTONPATH") {
        "Install GE-Proton or Proton Experimental and set PROTONPATH to its directory."
    } else if line.contains("shader compiler") {
        "Install the Microsoft shader compiler using VODKA's Linux setup instructions."
    } else if line.contains("Wine prefix")
        || line.contains("Wine path")
        || line.contains("Install Wine")
    {
        "Check Wine and initialize its dedicated prefix at play/gta6-homestead/prefix under the Reworld home."
    } else if line.contains("vkd3d-proton") {
        "Configure x64 vkd3d-proton and DXVK in the dedicated Wine prefix."
    } else if line.contains("AVX2") {
        "VODKA requires an x86-64-v3 CPU with AVX2."
    } else {
        "VODKA preflight failed. Check your Linux runner configuration."
    }
}

fn lock(state: &Path) -> Result<fs::File> {
    let file = fs::File::open(state)?;
    file.try_lock().map_err(|e| match e {
        fs::TryLockError::WouldBlock => Error::new(
            "PROFILE_BUSY",
            "Close the running Reworld session first.",
            4,
        ),
        fs::TryLockError::Error(e) => e.into(),
    })?;
    Ok(file)
}

impl Launch {
    pub fn game(&self) -> &Path {
        &self.game
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn run(
        self,
        archive: Option<&Path>,
        fetch: impl FnOnce(&native::Package) -> Result<Vec<u8>>,
        verbose: bool,
    ) -> Result<()> {
        if !SUPPORTED {
            return Err(unsupported());
        }
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&self.state)?;
        let _lock = lock(&self.state)?;
        let temp = tempfile::Builder::new()
            .prefix("session-")
            .tempdir_in(&self.state)?;
        let runtime = temp.path();
        fs::create_dir(runtime.join("linux"))?;
        fs::create_dir_all(runtime.join("shader-replace/nvidia-od"))?;
        for (name, bytes) in self.files {
            fs::write(runtime.join(name), bytes)?;
        }
        let mut cmd = runner(&self.game, runtime, &self.state, false);
        let (mut log, path) = tempfile::Builder::new()
            .prefix("launch-")
            .suffix(".log")
            .tempfile_in(&self.state)?
            .keep()
            .map_err(|e| e.error)?;
        let name = path.file_name().unwrap().to_string_lossy();
        let log_hint = format!("See play/gta6-homestead/{name} under the Reworld home.");
        let result = runner(&self.game, runtime, &self.state, true).output()?;
        if !result.status.success() {
            use std::io::Write;
            log.write_all(&result.stderr)?;
            return Err(Error::new(
                "RUNNER_NOT_READY",
                format!("{} {log_hint}", prerequisite(&result.stderr)),
                3,
            ));
        }
        cmd.stdout(log.try_clone()?).stderr(log);
        if verbose {
            eprintln!("Verifying and staging Homestead RC18 in a private launcher copy…");
        }
        native::stage(native::HOMESTEAD.reference, runtime, archive, fetch)?;
        detect(&self.game)?;
        if verbose {
            eprintln!("Starting GTA VI. {log_hint}");
        }
        let status = cmd
            .status()
            .map_err(|_| Error::new("LAUNCH_FAILED", "Could not start the Linux launcher.", 7))?;
        if !status.success() {
            return Err(Error::new(
                "GAME_EXITED",
                format!("The runner stopped with {status}. {log_hint}"),
                1,
            ));
        }
        Ok(())
    }
}

pub fn unsupported() -> Error {
    Error::new(
        "UNSUPPORTED_PLATFORM",
        "Launching this setup requires Linux x86_64.",
        3,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_errors_are_actionable_and_redacted() {
        let msg = prerequisite(b"VODKA: Install umu-launcher to provide umu-run. /secret");
        assert!(msg.contains("umu-run"));
        assert!(!msg.contains("/secret"));
        assert!(
            prerequisite(b"VODKA: Missing Microsoft shader compiler.").contains("shader compiler")
        );
    }

    #[cfg(unix)]
    #[test]
    fn child_uses_literal_paths_and_private_state() {
        let game = Path::new("/Game files/$(touch unsafe)");
        let runtime = Path::new("/test/session");
        let state = Path::new("/test/profile");
        let cmd = runner(game, runtime, state, false);
        assert_eq!(cmd.get_program(), "/bin/bash");
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                "--noprofile",
                "--norc",
                "/test/session/linux/run.sh",
                "/Game files/$(touch unsafe)",
                "--",
                "--console",
                "series-s"
            ]
        );
        let env = cmd
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(env["WINEPREFIX"], "/test/profile/prefix");
        assert_eq!(env["LARP_LINUX_DATA"], "/test/profile/data");
        assert_eq!(env["LARP_LINUX_CACHE"], "/test/profile/cache");
        assert!(!env.contains_key("BASH_ENV"));
        assert!(!env.contains_key("LARP_MODS_DIR"));
        assert!(!env.contains_key("RW_HOME"));
        let check = runner(game, runtime, state, true);
        assert_eq!(check.get_args().last().unwrap(), "--print-env");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn concurrent_sessions_cannot_share_a_profile() {
        let temp = tempfile::tempdir().unwrap();
        let lease = lock(temp.path()).unwrap();
        assert_eq!(lock(temp.path()).unwrap_err().code, "PROFILE_BUSY");
        drop(lease);
        assert!(lock(temp.path()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn redirected_storage_is_refused_before_writing() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let game = base.join("game");
        let root = base.join("launcher");
        let home = base.join("home");
        for dir in [&game, &root, &home] {
            fs::create_dir(dir).unwrap();
        }
        std::os::unix::fs::symlink(&game, home.join("play")).unwrap();
        assert_eq!(
            private_home(&home, &game, &root).unwrap_err().code,
            "LINK_BOUNDARY"
        );
        assert_eq!(
            private_home(&game.join("storage"), &game, &root)
                .unwrap_err()
                .code,
            "GAME_DIR_PROTECTED"
        );
        assert_eq!(fs::read_dir(game).unwrap().count(), 0);
    }
}
