use catalog::requests::GameAction;
mod catalog;
mod games;
mod mcp;
mod play;
use catalog::{Auth, Client, Publish, Query};
use clap::{CommandFactory, Parser, Subcommand};
use reworld_core::{Error, Filter, Result};
use reworld_demo as demo;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "rw",
    version = concat!("Reworld ", env!("CARGO_PKG_VERSION")),
    about = "Reworld · Find, publish and verify game mods, assets and setups",
    after_help = "Try  rw demo  |  rw assets --type clothing  |  rw plan --include cosmetics --json"
)]
struct Cli {
    /// Write one JSON response without prompts or progress output.
    #[arg(long, global = true)]
    json: bool,
    /// Print the built-in agent guide for this version.
    #[arg(long)]
    skills: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show the executable identity, supported scope and operating system.
    Capabilities,
    /// Check the layout of a player-supplied game directory offline.
    Detect(games::Detect),
    /// Find a game ID by name, alias or Steam ID. Lists catalog entries, not installed games.
    #[command(
        subcommand_precedence_over_arg = true,
        args_conflicts_with_subcommands = true
    )]
    Games {
        #[command(subcommand)]
        action: Option<GameAction>,
        query: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Search versioned mods, setups, assets, presets, wikis and mechanics.
    Search(Query),
    /// Fetch game and mod Markdown into a docs tree. No game files are downloaded.
    Fetch {
        /// Game ID or author/mod[@version].
        target: String,
        /// Parent for the game directory. Defaults to RW_HOME/docs.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// List public wiki entries.
    #[command(alias = "wikis")]
    Wiki(Query),
    /// List game mechanics.
    Mechanics(Query),
    /// Browse package folders or search indexed paths without downloading.
    Files(catalog::files::Listing),
    /// Compare the file paths and digests of two releases.
    Diff {
        reference: String,
        other: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Read a document, or a verified UTF-8 file inside a release.
    Read {
        reference: String,
        path: Option<String>,
        #[command(flatten)]
        source: catalog::files::Source,
    },
    /// Verify and cache all files in a pinned setup or a single release.
    Pull {
        reference: String,
        #[arg(long)]
        sha256: Option<String>,
    },
    /// List local setup receipts, without contacting the registry.
    Library,
    /// Verify, stage and launch a supported setup (Linux x86_64).
    Play(play::Play),
    /// Stage a reviewed native mod in a fresh launcher copy. Close the game first.
    Stage {
        reference: String,
        /// VODKA 0.7.7 directory without an existing mods folder.
        #[arg(long)]
        root: PathBuf,
        /// Use the original local ZIP instead of the library or creator's site.
        #[arg(long, conflicts_with = "check")]
        archive: Option<PathBuf>,
        /// Check every staged file offline without changing anything.
        #[arg(long)]
        check: bool,
    },
    /// Download author/name (latest) or author/name@version and verify the file.
    #[command(alias = "grab")]
    Download {
        reference: String,
        #[command(flatten)]
        source: catalog::files::Source,
        /// Fetch the verified corresponding source archive.
        #[arg(long = "source", conflicts_with_all = ["path", "file", "archive"])]
        source_code: bool,
        /// Select an indexed file or folder. --sha256 pins the original package.
        #[arg(long)]
        path: Option<String>,
        #[arg(long, short)]
        output: Option<PathBuf>,
        #[arg(long)]
        sha256: Option<String>,
    },
    /// Publish an original or redistributable file under your account.
    #[command(alias = "push")]
    Upload(Publish),
    /// Approve this client in a browser and manage the local session.
    Auth {
        #[command(subcommand)]
        action: Auth,
    },
    /// Run MCP over stdio. Each local inspection requires a directory at startup.
    Mcp {
        /// Allow request_game and vote_game to use your signed-in account.
        #[arg(long)]
        allow_game_requests: bool,
        /// Launcher directory for scan and verify_stage.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Existing game directory for offline detection.
        #[arg(long)]
        game_dir: Option<PathBuf>,
    },
    /// Inventory a local runtime without running executables or reading saves.
    Scan {
        #[arg(long)]
        game: String,
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        extra_mods: Option<PathBuf>,
        #[arg(long)]
        americas: bool,
    },
    /// Inspect a catalog release and its requirements, or verify a local demo setup.
    Inspect {
        path: Option<PathBuf>,
        #[arg(long,value_parser=["vodka-profile"])]
        format: Option<String>,
    },
    /// List individual assets and their owning packages.
    Assets {
        #[arg(long)]
        game: Option<String>,
        #[arg(long)]
        catalog: bool,
        path: Option<PathBuf>,
        #[arg(long = "type")]
        kind: Option<String>,
    },
    /// Preview a draft setup JSON, catalog reference or demo directory.
    Plan {
        path: Option<PathBuf>,
        /// Select roots by category. Repeatable.
        #[arg(long)]
        include: Vec<String>,
        /// Omit a category. Explicitly excluded dependencies block the plan.
        #[arg(long)]
        exclude: Vec<String>,
        /// Select the entire package owning a specific asset.
        #[arg(long, conflicts_with = "include")]
        asset: Option<String>,
    },
    /// Exercise three profiles and restore a private, temporary synthetic game.
    Demo,
}

const GUIDE: &str = include_str!("agent-guide.md");

struct Output {
    data: Value,
    human: String,
}

fn execute(cli: Cli) -> Result<Output> {
    if cli.skills {
        if cli.command.is_some() {
            return Err(Error::new("INVALID_ARGUMENT", "Use --skills by itself.", 2));
        }
        return Ok(Output {
            data: json!({"guide":GUIDE}),
            human: GUIDE.trim_end().into(),
        });
    }
    let Some(command) = cli.command else {
        return Err(Error::new(
            "INVALID_ARGUMENT",
            "Choose a command. Run rw --help for examples.",
            2,
        ));
    };
    let output = match command {
        Command::Capabilities => Output {
            data: json!({"name":"Reworld","binary":"rw","version":env!("CARGO_PKG_VERSION"),
                         "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
                         "commands":["capabilities","detect","inspect","assets","plan","demo","scan","games","search","read","files","diff","fetch","download","pull","library","stage","play","upload","wiki","mechanics","auth","mcp"],
                         "games_actions":["requests","request","vote"],"base_game":{"source":"user_directory","acquisition":false,"detection":["gta6"]},
                         "adapters":["demo","gta6"],"kinds":catalog::KINDS,"categories":reworld_core::CATEGORIES,
                         "play":{"available":reworld_gta6::play::SUPPORTED,"platform":"linux-x86_64",
                                 "setups":[play::HOMESTEAD],"runtime":"vodka@0.7.7","native_consent":true},
                         "real_game_writes":false, "launcher_mod_writes":true,"stage_packages":[reworld_gta6::native::HOMESTEAD.reference],"network":true}),
            human: format!(
                "Reworld {} · {} {}\nCatalog + MCP · demo, GTA VI inventory and native mod staging · rw play on Linux x86_64",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        },
        Command::Detect(args) => games::execute(args)?,
        Command::Games {
            query,
            offset,
            action,
        } => {
            let client = Client::new()?;
            match action {
                None => client.games(query.as_deref(), offset)?,
                Some(GameAction::Requests { query, offset }) => {
                    client.game_requests(query.as_deref(), offset)?
                }
                Some(GameAction::Request { steam }) => client.request_game(&steam)?,
                Some(GameAction::Vote { steam, remove }) => client.vote_game(&steam, !remove)?,
            }
        }
        Command::Search(q) => Client::new()?.search(q)?,
        Command::Wiki(q) => Client::new()?.search(Query {
            kind: Some("wiki".into()),
            ..q
        })?,
        Command::Mechanics(q) => Client::new()?.search(Query {
            kind: Some("mechanic".into()),
            ..q
        })?,
        Command::Fetch { target, output } => Client::new()?.fetch_docs(&target, output)?,
        Command::Files(q) => Client::new()?.files(q, None, false)?,
        Command::Diff {
            reference,
            other,
            offset,
        } => Client::new()?.files(
            catalog::files::Listing {
                reference: Some(reference),
                offset,
                ..Default::default()
            },
            Some(&other),
            false,
        )?,
        Command::Read {
            reference,
            path,
            source,
        } => match path {
            Some(path) => Client::new()?.read_member(&reference, &source, &path)?,
            None if source.file.is_none() => Client::new()?.read(&reference)?,
            None => return Err(Error::invalid("Supply a path with --file.")),
        },
        Command::Pull { reference, sha256 } => {
            Client::new()?.setup(&reference, sha256.as_deref(), true)?
        }
        Command::Play(args) => play::execute(args, cli.json)?,
        Command::Library => catalog::setup::library()?,
        Command::Stage {
            reference,
            root,
            archive,
            check,
        } => {
            let data = if check {
                reworld_gta6::native::verify(&reference, &root)?
            } else {
                reworld_gta6::native::stage(
                    &reference,
                    &root,
                    archive.as_deref(),
                    Client::stage_bytes,
                )?
            };
            let verb = if check {
                "Verified"
            } else {
                "Staged and verified"
            };
            let human = format!(
                "{verb} {} files for {reference} in {}.\nNative code can run at game launch. In-game behavior is unverified.",
                data["files"],
                escape(&root.join("mods").display().to_string())
            );
            Output { data, human }
        }
        Command::Download {
            reference,
            source,
            source_code,
            path,
            output,
            sha256,
        } => match path {
            None if source_code => {
                Client::new()?.download_source(&reference, output, sha256.as_deref())?
            }
            Some(path) => Client::new()?.download_members(
                &reference,
                &source,
                &path,
                output,
                sha256.as_deref(),
            )?,
            None => Client::new()?.download_file(
                &reference,
                output,
                sha256.as_deref(),
                source.file.as_deref(),
            )?,
        },
        Command::Upload(p) => Client::new()?.upload(p)?,
        Command::Auth { action } => Client::new()?.auth(action, cli.json)?,
        Command::Mcp { .. } => return Err(Error::invalid("Use rw mcp by itself.")),
        Command::Scan {
            game,
            root,
            extra_mods,
            americas,
        } => {
            if game != "gta6" {
                return Err(Error::new(
                    "UNSUPPORTED_GAME",
                    "No local scanner for this game.",
                    3,
                ));
            }
            render(reworld_gta6::scan(&root, extra_mods.as_deref(), americas)?)
        }
        Command::Inspect {
            path: Some(path),
            format: Some(_),
        } => render(reworld_gta6::profile(&path)?),
        Command::Inspect {
            path: None,
            format: Some(_),
        } => return Err(Error::invalid("Choose a profile file.")),
        Command::Inspect {
            path: Some(path),
            format: None,
        } if (catalog::setup::is_ref(&path.to_string_lossy())
            || catalog::setup::is_project(&path.to_string_lossy()))
            && !path.exists() =>
        {
            Client::new()?.inspect(&path.to_string_lossy())?
        }
        Command::Inspect { path, .. } => {
            let setup = demo::load(path.as_deref())?;
            let m = setup.manifest();
            let selection = setup.select(&Filter::default())?;
            let names = selection.load_order.join(", ");
            let count = setup.assets().len();
            Output {
                data: json!({"reference":m.reference(),"digest":setup.digest(),"manifest":m,
                            "load_order":selection.load_order,"assets":setup.assets(),"source":"demo"}),
                human: format!(
                    "{} · Demo {}\n{}\nComponents  {names}\nIndexed assets  {count}\n{}",
                    m.reference(),
                    m.game.build,
                    escape(&m.summary),
                    setup.digest()
                ),
            }
        }
        Command::Assets {
            game,
            catalog,
            kind,
            path,
        } if game.is_some() || catalog => Client::new()?.search(Query {
            query: path.map(|p| p.to_string_lossy().into_owned()),
            game,
            asset_type: kind,
            kind: Some("asset".into()),
            ..Query::default()
        })?,
        Command::Assets { path, kind, .. } => {
            let setup = demo::load(path.as_deref())?;
            let items: Vec<_> = setup
                .assets()
                .iter()
                .filter(|a| kind.as_ref().is_none_or(|k| k == &a.kind))
                .collect();
            let mut rows = vec![format!(
                "{} · {} {}",
                setup.manifest().reference(),
                items.len(),
                if items.len() == 1 { "asset" } else { "assets" }
            )];
            for item in &items {
                rows.push(format!(
                    "  {} · {} · {} · requires {}",
                    item.id,
                    escape(&item.name),
                    item.kind,
                    item.component
                ));
            }
            Output {
                data: json!({"reference":setup.manifest().reference(),"digest":setup.digest(),
                            "assets":items,"selection_scope":"owning_package"}),
                human: rows.join("\n"),
            }
        }
        Command::Plan {
            path: Some(path),
            include,
            exclude,
            asset,
        } if path == std::path::Path::new(play::HOMESTEAD)
            || (catalog::setup::is_ref(&path.to_string_lossy()) && !path.exists())
            || (path.extension().is_some_and(|x| x == "json") && path.is_file()) =>
        {
            if !include.is_empty() || !exclude.is_empty() || asset.is_some() {
                return Err(Error::invalid(
                    "For a single catalog component, download its pinned reference.",
                ));
            }
            if path == std::path::Path::new(play::HOMESTEAD) {
                play::builtin_plan()?
            } else if path.is_file() {
                Client::new()?.draft(&path)?
            } else {
                Client::new()?.setup(&path.to_string_lossy(), None, false)?
            }
        }
        Command::Plan {
            path,
            include,
            exclude,
            asset,
        } => {
            let setup = demo::load(path.as_deref())?;
            let filter = Filter {
                include,
                exclude,
                asset,
            };
            let s = setup.select(&filter)?;
            let describe = |items: &[String]| {
                if items.is_empty() {
                    "none".to_owned()
                } else {
                    items.join(", ")
                }
            };
            let human = format!(
                "{} · {}\nSelected  {}\nRequired  {}\nOmitted   {}\nTargets   {}\nRead-only preview. No files changed.",
                setup.manifest().reference(),
                if s.custom {
                    "custom selection"
                } else {
                    "full setup"
                },
                describe(&s.roots),
                describe(&s.required),
                describe(&s.omitted),
                describe(&s.targets)
            );
            Output {
                data: json!({"reference":setup.manifest().reference(),"digest":setup.digest(),
                             "preview_only":true,"asset":filter.asset,"selection":s}),
                human,
            }
        }
        Command::Demo => {
            let report = demo::run()?;
            let mut rows = vec![format!("{} · temporary demo", report.reference)];
            for o in &report.observations {
                rows.push(format!(
                    "  {:10} tint {:7} market {:3}  {}",
                    o.profile,
                    o.tint,
                    if o.market { "yes" } else { "no" },
                    o.load_order.join(", ")
                ));
            }
            rows.push("Restored the original demo files. Unrelated file preserved.".into());
            Output {
                data: json!(report),
                human: rows.join("\n"),
            }
        }
    };
    Ok(output)
}

fn render(data: Value) -> Output {
    Output {
        human: serde_json::to_string_pretty(&data).expect("json value"),
        data,
    }
}
fn escape(text: &str) -> String {
    text.chars().flat_map(char::escape_debug).collect()
}

fn run(machine: bool) -> Result<()> {
    let args = match Cli::try_parse() {
        Ok(args) => args,
        Err(e) if e.exit_code() == 0 => {
            e.print()?;
            return Ok(());
        }
        Err(e) => {
            return Err(Error::new(
                "INVALID_ARGUMENT",
                if machine {
                    "Check arguments with rw --help.".into()
                } else {
                    e.to_string()
                },
                2,
            ));
        }
    };
    if !args.skills && args.command.is_none() && !machine {
        Cli::command().print_help()?;
        return Ok(());
    }
    if let Some(Command::Mcp {
        root,
        game_dir,
        allow_game_requests,
    }) = &args.command
        && !args.skills
        && !args.json
    {
        return mcp::serve(root.as_deref(), game_dir.as_deref(), *allow_game_requests);
    }
    let result = execute(args)?;
    if machine {
        println!(
            "{}",
            json!({"schema":1,"ok":true,"data":result.data,"error":null})
        );
    } else {
        println!("{}", result.human);
    }
    Ok(())
}

fn main() -> ExitCode {
    // Identify machine mode before parsing, so malformed invocations also return JSON.
    let machine = std::env::args_os()
        .skip(1)
        .take_while(|a| a != "--")
        .any(|a| a == "--json");
    match run(machine) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if machine {
                println!(
                    "{}",
                    json!({"schema":1,"ok":false,"data":null,
                    "error":{"code":e.code,"message":e.message}})
                );
            } else {
                eprintln!("{}: {e}", e.code);
            }
            ExitCode::from(e.exit)
        }
    }
}
