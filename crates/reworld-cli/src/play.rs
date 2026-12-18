//! CLI-only consent boundary. MCP and catalog data cannot request execution.
use crate::{
    Output,
    catalog::{self, Client, setup},
    games,
};
use reworld_core::{Error, Result, sha256};
use reworld_gta6::{native, play};
use serde_json::json;
use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

pub const HOMESTEAD: &str = "reworld/gta6-homestead";
const RECIPE: &[u8] = include_bytes!("../../../examples/homestead-vodka.json");

#[derive(clap::Args)]
pub struct Play {
    /// reworld/gta6-homestead, a pinned setup reference or a local setup JSON file.
    setup: String,
    /// Existing GTA VI folder. Defaults to the selection from rw detect --remember.
    #[arg(long)]
    game_dir: Option<PathBuf>,
    /// Extracted VODKA 0.7.7 Linux folder. Reworld leaves this folder unchanged.
    #[arg(long)]
    root: Option<PathBuf>,
    /// Keep the validated game and launcher paths locally for future launches.
    #[arg(long, conflicts_with = "dry_run")]
    remember: bool,
    /// Use the original Homestead ZIP instead of the local cache or creator download.
    #[arg(long, conflicts_with = "dry_run")]
    archive: Option<PathBuf>,
    /// Verify the setup, game layout and launcher without staging or running code.
    #[arg(long)]
    dry_run: bool,
    /// Approve native Homestead code for this launch only. Required without a terminal.
    #[arg(long, conflicts_with = "dry_run")]
    trust_native: bool,
}

pub fn builtin_plan() -> Result<Output> {
    setup::play_recipe(RECIPE)?;
    let p = &native::HOMESTEAD;
    Ok(Output {
        human: format!(
            "{HOMESTEAD} · GTA VI · VODKA 0.7.7 Linux x86_64\n  {} · creator download · {} bytes\nPreview only. No files written.",
            p.reference, p.size
        ),
        data: json!({"reference":HOMESTEAD,"sha256":sha256(RECIPE),"game":"gta6",
            "runtime_claim":"vodka","creator_play_claim":false,"play_verified":false,
            "preview_only":true,"total_bytes":p.size,"source":"builtin",
            "components":[{"ref":p.reference,"kind":"mod","game":"gta6","size":p.size,
                "rights":"reference-only","sha256":p.sha256,"source":p.source}]}),
    })
}

fn recipe(input: &str) -> Result<String> {
    let path = PathBuf::from(input);
    let bytes = if input == HOMESTEAD {
        RECIPE.to_vec()
    } else if setup::is_ref(input) {
        return Client::new()?.play_digest(input);
    } else if path.extension().is_some_and(|s| s == "json") {
        setup::draft_bytes(&path)?
    } else {
        return Err(Error::new(
            "UNSUPPORTED_SETUP",
            "Use reworld/gta6-homestead, OWNER/SLUG@VERSION or a setup.json file.",
            3,
        ));
    };
    setup::play_recipe(&bytes)?;
    Ok(sha256(&bytes))
}

fn prompt(label: &str) -> Result<String> {
    eprint!("{label} ");
    io::stderr().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn choose(label: &str, interactive: bool, missing: Error) -> Result<PathBuf> {
    if interactive {
        let path = prompt(label)?;
        if !path.is_empty() {
            return Ok(path.into());
        }
    }
    Err(missing)
}

pub fn execute(args: Play, machine: bool) -> Result<Output> {
    if !play::SUPPORTED && !args.dry_run {
        return Err(play::unsupported());
    }
    let digest = recipe(&args.setup)?;
    let home = catalog::home()?;
    let runtime_file = home.join("runtime-vodka.json");
    let interactive =
        !machine && !args.dry_run && io::stdin().is_terminal() && io::stderr().is_terminal();
    let mut remember = args.remember;
    let game = match games::selection("gta6", args.game_dir) {
        Err(e) if e.code == "GAME_DIR_REQUIRED" => {
            remember = true;
            choose("Path to your installed GTA VI folder?", interactive, e)?
        }
        other => other?,
    };
    let root = match args.root {
        Some(dir) => dir,
        None => match games::saved(&runtime_file, "gta6")? {
            Some(dir) => dir,
            None => {
                remember = true;
                choose(
                    "Path to VODKA 0.7.7 for Linux?",
                    interactive,
                    Error::new(
                        "RUNTIME_REQUIRED",
                        "Select VODKA 0.7.7 with --root DIR. Add --remember to save both paths.",
                        4,
                    ),
                )?
            }
        },
    };
    let launch = play::inspect(&game, &root, &home)?;
    let p = &native::HOMESTEAD;
    let mut data = json!({"setup_sha256":digest,"game":"gta6","runtime":"vodka","version":"0.7.7",
        "component":p.reference,"archive_sha256":p.sha256,"layout_detected":true,
        "runtime_verified":true,"game_build":null,"play_verified":false,"plugin_loaded":null,
        "files_verified":false,"launched":false,"dry_run":args.dry_run,"platform_supported":play::SUPPORTED});
    if args.dry_run {
        return Ok(Output {
            data,
            human: "GTA VI layout and VODKA 0.7.7 Linux files checked. Would stage Homestead RC18 in a private copy. No mod downloaded or game launched.".into(),
        });
    }
    if !args.trust_native {
        let mut approved = false;
        if interactive {
            eprintln!(
                "GTA VI · VODKA 0.7.7 · Homestead RC18\n{}\nNative code runs with your permissions. Reworld uses separate saves. The game build is unverified.",
                p.source
            );
            eprintln!(
                "Game     {}\nLauncher {}",
                launch.game().display().to_string().escape_debug(),
                launch.root().display().to_string().escape_debug()
            );
            if remember {
                eprintln!("Reworld will remember these two paths locally.");
            }
            approved = matches!(
                prompt("Stage and launch once? [y/N]")?
                    .to_ascii_lowercase()
                    .as_str(),
                "y" | "yes"
            );
        }
        if !approved {
            return Err(Error::new(
                "NATIVE_APPROVAL_REQUIRED",
                "Launch cancelled. Use --trust-native only with approval to run Homestead RC18 for this session.",
                4,
            ));
        }
    }
    if remember {
        games::saved(&runtime_file, "gta6")?;
        games::remember("gta6", launch.game())?;
        catalog::store(
            &runtime_file,
            &json!({"schema":1,"game":"gta6","directory":launch.root()}),
        )?;
    }
    launch.run(args.archive.as_deref(), Client::play_bytes, !machine)?;
    data["files_verified"] = json!(true);
    data["launched"] = json!(true);
    data["exit_code"] = json!(0);
    Ok(Output {
        data,
        human: "GTA VI runner exited successfully. Your Reworld profile is saved separately."
            .into(),
    })
}
