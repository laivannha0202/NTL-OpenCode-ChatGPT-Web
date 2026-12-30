# Security

Only the latest commit on `main` is supported.

Report a vulnerability through **Security → Report a vulnerability** on the GitHub repository. If that button is missing, open an issue that says you have a security report, without details, and wait for a private channel.

Do not include real keys, tokens, account data or private source code. A temporary repository from `scripts/fixture.sh` is enough to show most problems.

In scope: leaving the worktree or the test sandbox, reading files that should be filtered, writing without approval, reusing an MCP token outside its task, any way for `ntl open` to reach a model provider in its default mode, and any sign-in state in which `ntl open --chatgpt` starts with an API key.

The threat model and known limits are in [docs/security.md](docs/security.md).
