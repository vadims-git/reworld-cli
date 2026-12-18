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

Use `author/mod` for the latest catalog version or `author/mod@version` for a specific one. Use the exact `ref` returned by inspection for setup manifests. `rw download` writes to the local library by default. Pass `-o FILE` for a new file, or `--sha256 HASH` to require a specific checksum.

The initial catalog includes GTA VI, Cyberpunk 2077, Valheim and Red Dead Redemption 2. Pinned external releases come directly from their creators. The client checks size and SHA-256 before saving. A matching checksum does not establish safety or game compatibility. Review each creator’s requirements before using a mod. Game detection and staging are separate capabilities. Check `rw capabilities --json` for availability.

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

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
```

For a local test registry, set `RW_ORIGIN` to its loopback URL. Use `RW_HOME` to isolate test data. CI tests the installer templates with disposable signing keys. Distribution binaries are signed separately.
