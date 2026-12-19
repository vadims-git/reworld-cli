# Working on Reworld CLI

Read [CONTRIBUTING.md](CONTRIBUTING.md) before editing. Follow the same review process as human contributors. Ask the contributor to confirm the agreed scope for a new adapter, command, permission or protocol change.

- Use the offline demo and synthetic fixtures. For registry tests, set `RW_ORIGIN` to a loopback test server and `RW_HOME` to a new temporary directory. Leave real user profiles and game installations untouched.
- Preserve machine-readable output, explicit permission checks and file integrity checks. Update tests and agent-facing help when behavior changes.
- Run the relevant checks in the contributor guide. Report exactly what passed, what failed and what you could not verify.
- Leave publication, signing, production writes and submission of public issues or pull requests to a human unless they explicitly authorize the action. Never share credentials or private vulnerability details.
