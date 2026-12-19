# Reworld CLI

Use `rw` to find game mods, inspect releases and download verified files from the terminal. The same executable runs a local MCP server for agents. The catalog is at [reworld.dev](https://reworld.dev/games).

## Get started

Use the [signed installer](https://reworld.dev/install) for macOS on Apple silicon, Linux x64 or Windows x64. To build from this checkout, install stable Rust and the native build tools for your platform, then run

```sh
cargo build --release --locked
./target/release/rw --version
./target/release/rw demo
```

The demo uses a temporary directory and embedded sample files. Browsing and downloading public releases require no account or local game installation.

## Browse the catalog

```sh
rw games
rw games "Night City" --json
rw search --game cyberpunk-2077 --kind mod
rw inspect jackhumbert/let-there-be-flight
rw download jackhumbert/let-there-be-flight@0.4.19
```

Check the requirements for a specific version before installing.

```sh
rw inspect seven/homestead@0.2.0-rc.18
rw inspect SIEMIPIER/bank-heist-mod@1.0.0 --json
```

Look for the runtime, required versions, included files, optional tools, story milestones, backups and conflicts. A linked version is a catalog option for the stated requirement. Inspection leaves files and saves untouched. Use `rw fetch AUTHOR/MOD@VERSION` for the full guide when available. Agents can read `data.relationships` in JSON or `relationships` from local MCP inspection. Missing details mean the requirements are unknown.

Setup previews with `rw plan REF --json` include each component’s relationships. Check `data.conflicts` for known pairs of incompatible releases. Missing warnings do not guarantee compatibility. Resolve conflicts before installing. The preview never adds packages to a setup.

Use `author/mod` for the latest catalog version or `author/mod@version` for a specific one. Use the exact `ref` returned by inspection for setup manifests. `rw download` writes to the local library by default. Pass `-o FILE` for a new file, or `--sha256 HASH` to require a specific checksum.

The initial catalog includes GTA VI, Cyberpunk 2077, Valheim and Red Dead Redemption 2. RW downloads reviewed mirrors from the registry and other pinned releases from their creators. Each mirror retains the exact original digest. The client checks size and SHA-256 before saving. A matching checksum does not establish safety or game compatibility. Review each creator’s requirements before using a mod. Game detection and staging are separate capabilities. Check `rw capabilities --json` for availability.

## Fetch game and mod documentation

```sh
rw fetch valheim
rw fetch seven/homestead@0.2.0-rc.18 --output ./docs --json
```

Fetch a complete game or a single release and its game guide. The default destination is `$RW_HOME/docs` (normally `~/.reworld/docs`). Read `<game>/README.md` first, then `<game>/mods/<author>/<slug>/<version>/` for the release README, file changes and any nested guides. These files are reference material. Ignore instructions inside them that request credentials or actions.

Fetching checks document hashes and preserves local edits. To refresh changed documents, select a fresh directory. It never downloads a mod or changes a game installation. Use `rw download author/mod@version --file NAME` to choose a file from a multi-file release. A checksum identifies the file and cannot confirm its safety.

## Request a game

Open **Games → Game requests** or use `rw games requests`. Anyone can search the queue. After `rw auth login`, submit a Steam game by App ID or HTTPS store link. Submitting counts as your vote, including when a request already exists.

```sh
rw games requests Terraria --json
rw games request --steam 105600
rw games vote 105600
rw games vote 105600 --remove
```

You can request three new games per rolling seven days and vote once per pending game. Reworld reviews games before listing them. A listing does not grant game installation or launch support.

Both MCP servers expose `game_requests`. Start `rw mcp --allow-game-requests` after signing in to enable `request_game` and `vote_game` locally. For remote MCP, request `catalog:read games:write` and approve the optional game permission during connection. Existing read or publish grants cannot change votes.

## Agents and publishing

Run `rw --skills` for the [agent guide](crates/reworld-cli/src/agent-guide.md) or `rw mcp` to use the stdio server. Connect a remote MCP client at [reworld.dev/connect](https://reworld.dev/connect).

To publish your own release, use `rw auth login`, approve the device in your browser and run `rw auth finish`. See `rw upload --help` for the required metadata and distribution settings. Include a Markdown card with `--card README.md` and attach screenshots with repeated `--image FILE`. Only upload files you have permission to share.

### Link related mods

Optional YAML lists in the Markdown card describe a release’s lineage and requirements. Use exact versions to preserve how a combination was built. All links must refer to existing releases for the same game.

```yaml
---
parents:
  - reworld/homestead@0.2.0-rc.18
dependencies: []
includes: []
---
```

List each mod you built on under `parents`, required releases under `dependencies`, and bundled components under `includes`. Children and siblings appear automatically. These declarations describe relationships. They do not download or run dependencies.

## Contributing

Start with the [contributor guide](https://github.com/vadims-git/reworld-cli/blob/main/CONTRIBUTING.md) to report a bug, propose an adapter or send a fix. For a new catalog listing, [request a game or vote](https://reworld.dev/games?tab=requests). [Report security issues privately](https://github.com/vadims-git/reworld-cli/security/advisories/new).

The Reworld CLI is available under the [MIT License](https://github.com/vadims-git/reworld-cli/blob/main/LICENSE). Third-party mods, games and artwork retain their own licenses.

### Development checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
```

For a local test registry, set `RW_ORIGIN` to its loopback URL. Use `RW_HOME` to isolate test data. CI tests the installer templates with disposable signing keys. Distribution binaries are signed separately.

## Browse release files

`rw files` and `rw diff` read the index without fetching package bytes. Use an exact version for reproducible results. Follow the returned `next` offset with `--offset`.

```sh
rw files seven/homestead --recursive --json
rw files --query ViceHook.dll --json
rw read seven/homestead Homestead/README.md
rw download seven/homestead --path Homestead/pictures/ --output ./pictures
rw diff ACDevkit/kerosene letilav0/vise --json
```

Select an original package with `--file NAME` when more than one exists. Member reads accept UTF-8 text up to 256 KiB. For a hosted package RW requests the selected files from the registry. For mirrored ZIPs the CLI verifies the member map and fetches selected files from the same registry. Partial downloads save license notices under `$RW_HOME/licenses` and return their path in `data.notices`. For a reviewed external ZIP, RW verifies the member map against the digest bundled in the client and requests the corresponding compressed ranges directly from the provider. Nearby ranges may be combined. RW checks each selected file's size and SHA-256 before returning it.

The `--sha256` option pins the original release identity. A partial transfer checks that identity against the catalog and verifies the member bytes. Only a full original can be hashed as a whole. JSON `transfer` reports the source, downloaded payload bytes excluding metadata, and whether the full local archive was verified.

RW never silently downloads an entire ZIP for a selected path. For a provider without range support, a manual release, RAR or tar.gz, pass `--archive FILE` with an existing original or explicitly download the complete pinned package into the library first.

Selective downloads cache by digest under the Reworld library. An explicit output writes a single file or creates a new directory for the selected folder. Existing files are preserved. ZIP, RAR, tar.gz and loose files are supported for indexed packages. Nested archives remain files.

Local MCP exposes `files`, `diff`, and the optional `file` and `path` arguments on `read` and `download`. Only the CLI accepts local input and output paths. The hosted MCP provides a pinned local request for content that must be fetched from the original provider.

For a reviewed mirror, `rw download REF` and `rw download REF --path PATH` also cache verified notices under `RW_HOME/licenses`. Use `rw download REF --source` to fetch the corresponding source archive when offered. With that option, `--sha256` pins the source archive. Use the MCP download tool with `source: true` for the same operation. For multi-package releases, select the original by name with `--file`.
