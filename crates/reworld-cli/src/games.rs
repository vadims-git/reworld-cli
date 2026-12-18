//! Local game selections are separate from registry identities and setup pins.
use crate::{Output, catalog};
use reworld_core::{Error, Result};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Detect {
    /// Existing game directory. Omit to recheck the last remembered selection.
    directory: Option<PathBuf>,
    #[arg(long,default_value="gta6", value_parser=["gta6"])]
    game: String,
    /// Keep a private local path for later checks. Requires a successful check.
    #[arg(long, requires = "directory")]
    remember: bool,
    /// Remove only the local path record for this game.
    #[arg(long,conflicts_with_all=["directory","remember"])]
    forget: bool,
}

fn record(game: &str) -> Result<PathBuf> {
    Ok(catalog::home()?.join(format!("game-{game}.json")))
}

pub(crate) fn saved(path: &Path, game: &str) -> Result<Option<PathBuf>> {
    let bad = || {
        Error::new(
            "INVALID_GAME_RECORD",
            "Invalid local game record. Check your Reworld home.",
            4,
        )
    };
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return Err(bad());
    }
    let mut b = Vec::new();
    fs::File::open(path)?
        .take(64 * 1024 + 1)
        .read_to_end(&mut b)?;
    let v: Value = serde_json::from_slice(&b).map_err(|_| bad())?;
    let dir = PathBuf::from(v["directory"].as_str().ok_or_else(bad)?);
    if v["schema"] != 1 || v["game"] != game || !dir.is_absolute() {
        return Err(bad());
    }
    Ok(Some(dir))
}

// Resolve existing parents before creating any directories. RW_HOME can be
// redirected by the user, including via a symlink.
pub(crate) fn remember(game: &str, dir: &Path) -> Result<()> {
    let dir = dir.canonicalize()?;
    let file = record(game)?;
    let home = std::path::absolute(
        file.parent()
            .ok_or_else(|| Error::invalid("Invalid Reworld home."))?,
    )?;
    if home
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(Error::invalid(
            "Use a Reworld home without parent components.",
        ));
    }
    let existing = home
        .ancestors()
        .find(|p| p.exists())
        .ok_or_else(|| Error::invalid("Invalid Reworld home."))?;
    if existing.canonicalize()?.starts_with(&dir) {
        return Err(Error::new(
            "GAME_DIR_PROTECTED",
            "Choose a Reworld home outside the game directory.",
            4,
        ));
    }
    let directory = dir
        .to_str()
        .ok_or_else(|| Error::invalid("Only Unicode paths can be remembered."))?;
    // Refuse to replace an unrelated file at the record path.
    saved(&file, game)?;
    catalog::store(
        &file,
        &json!({"schema":1,"game":game,"directory":directory}),
    )
}

pub fn execute(args: Detect) -> Result<Output> {
    let game = &args.game;
    if args.forget {
        let file = record(game)?;
        let found = saved(&file, game)?.is_some();
        if found {
            fs::remove_file(file)?
        }
        return Ok(Output {
            data: json!({"game":game,"forgotten":found}),
            human: if found {
                "Cleared the local game selection."
            } else {
                "No saved game selection."
            }
            .into(),
        });
    }
    let from_record = args.directory.is_none();
    let dir = selection(game, args.directory)?;
    let mut data = reworld_gta6::detect(&dir)?;
    if args.remember {
        remember(game, &dir)?
    }
    data["selection"] = json!(if from_record {
        "remembered"
    } else {
        "explicit"
    });
    data["saved_now"] = json!(args.remember);
    let mut human =
        "GTA VI folder layout detected. Game build and playability remain unverified.".to_owned();
    if args.remember {
        human.push_str("\nSaved this selection locally. Run rw detect to recheck it.")
    }
    Ok(Output { human, data })
}

pub(crate) fn selection(game: &str, directory: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(dir) = directory {
        return Ok(dir);
    }
    saved(&record(game)?, game)?.ok_or_else(|| {
        Error::new(
            "GAME_DIR_REQUIRED",
            "Choose your existing game directory with rw detect <DIR> --remember.",
            4,
        )
    })
}
