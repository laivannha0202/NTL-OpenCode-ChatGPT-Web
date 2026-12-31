# Contributing

```sh
scripts/ci-local.sh prepare             # once: fetch crates and plugin packages; the only step that uses the network
scripts/verify.sh quick                 # after each change
scripts/verify.sh                       # everything that needs no account
TUNNEL_CLIENT=/path/to/tunnel-client scripts/ci-local.sh   # the same and the package, from a clean clone of HEAD, offline
SKIP_OPENCODE=1 scripts/verify.sh       # without OpenCode 2.x; prints SKIPPED for those parts
TUNNEL_CLIENT=/path/to/tunnel-client scripts/tunnel_test.py
scripts/bench.py --baseline /path/to/old/ntl
```

There is no GitHub Actions workflow, and `scripts/check_no_actions.py` fails if one comes back. What replaced each step: [docs/v6-2-local-checks.md](docs/v6-2-local-checks.md).

You need Rust 1.89+, git, bubblewrap and python3. The plugin type check uses the Bun inside OpenCode.

Rules that reviews will hold you to:

- No browser automation, cookies, private endpoints or scraping of ChatGPT output.
- Nothing that calls a model on its own, and no fallback to another provider.
- No label that claims more than was observed. A mock, a sample reply or a local client is not evidence about ChatGPT.
- A bug fix comes with a test that failed before it.
- Test code from a repository runs only inside the sandbox.
- Never put keys, tokens, account e-mails or real source code in issues, logs or fixtures.

Status claims live in `docs/v4-report.json`. Edit that file, then run `scripts/check_report_v4.py --write` to regenerate `docs/v4-matrix.md` and `docs/v4-regressions.md`. The V3 files are history. `scripts/ci-local.sh` writes its result outside the repository, under `~/.cache/ntl-ci/<sha>`.

Mark MCP test clients with `ntl mcp serve --mock`, so their evidence can never be read as ChatGPT.
