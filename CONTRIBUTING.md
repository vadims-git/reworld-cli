# Contributing to Reworld CLI

A useful first contribution can be as small as a command that fails on your machine, a clearer example or a test for a bug you hit. Search [existing issues](https://github.com/vadims-git/reworld-cli/issues) and pull requests before starting.

## Where to start

| You want to… | Start here |
| --- | --- |
| See a game listed | [Request it or vote](https://reworld.dev/games?tab=requests). Catalog votes are separate from adapter development. |
| Report a security problem | [Report it privately](SECURITY.md). |
| Report an ordinary bug | [File a bug](https://github.com/vadims-git/reworld-cli/issues/new?template=bug.yml) with the shortest reproduction you have. |
| Fix a typo, improve a test or fix a small reproducible bug | Open a focused pull request directly. Include the failing example for a bug. |
| Add a command, game adapter, provider or MCP tool, or change permissions or an output format | [Propose the change](https://github.com/vadims-git/reworld-cli/issues/new?template=proposal.yml). Wait for a maintainer to agree on the scope and how to verify it before building. |

Look for [good first issues](https://github.com/vadims-git/reworld-cli/labels/good%20first%20issue) or [help wanted](https://github.com/vadims-git/reworld-cli/labels/help%20wanted). If an issue already has agreed acceptance criteria, comment with your plan to avoid duplicate work. Be specific and kind in reviews. Discuss the change and respect the people involved.

## Try a change

Fork the repository and create a branch from `main`. Use stable Rust with rustfmt and Clippy. The demo runs against temporary synthetic files. You can try it without a game, an account or a running registry.

```sh
cargo run --locked -- demo
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
```

For documentation edits, check the links and commands you changed. For behavior changes, add a regression test and update the relevant help, examples and agent guide. If a check cannot run locally, tell reviewers what is missing. CI also builds the CLI and exercises the installer on Linux, macOS and Windows.

## Protect players and their files

- Use synthetic fixtures, temporary directories and an isolated `RW_HOME`. Use a loopback `RW_ORIGIN` for registry tests. Never commit game data, saves, third-party mod archives, credentials or signing keys.
- For an adapter, specify the game, OS, runtime and versions. Separate detection, staging and launch claims. Include an unsupported layout and a test that existing files survive a failure. Say which behavior you observed in a game and which you tested with fixtures.
- Preserve checksum, signature and path checks. Explain each new file write or network request. Keep MCP writes opt-in and test denied access. Flag changes to JSON fields, exit codes or tool schemas in the pull request.

## Review and merge

Keep each pull request to one change. Include the command or tool call, expected result and what you tested. For user-visible changes, add a sentence that could go in the release notes.

Agents are welcome. Read the full diff, run the relevant checks yourself and be ready to explain the result. A person must review and own the submission. Avoid unattended batches of issues or pull requests.

Maintainers review the scope, safety and test evidence before merging. Changes to installers, authentication, downloads or filesystem writes need a failure case in the review. Only submit material you have the right to share. Code contributions to the client use the [MIT License](LICENSE). Third-party mods and their assets retain their own terms.
