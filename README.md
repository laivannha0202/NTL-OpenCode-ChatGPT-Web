# NTL-OpenCode-ChatGPT-Web

`ntl` takes patches written by ChatGPT Web, checks them, applies them in a separate Git worktree and runs your tests in a sandbox. You drive it from OpenCode 2.x with `/ntl…` commands, or from the command line. Author: Lại Văn Nhã. [Tiếng Việt](README.vi.md)

## V6.2.2 (0.6.7)

In stock `opencode`, run **`/ntl-auto`** in an empty composer. Wait for **GPT Web Free Auto** before entering a prompt. This starts a separate protected OpenCode session in the same terminal, without forwarding drafts. Exiting it returns to ordinary OpenCode, where other providers may charge.

For Auto only, run `ntl settings auto_only on` once, then `ntl-oc` in a Git project. This overrides old Think selections without deleting history. `ntl settings auto_only off` restores the two-mode picker. OpenCode runs standalone under NTL's network guard, not on the shared server.

`ntl settings think_only on` limits the protected picker to Think. Currently local only: no per-message proof means no Web dispatch or new project grant. `ntl settings hands_free on` enables onboarding at the exact Git root in an interactive launcher when Web is available, and automatic promotion of newly completed, tested, conflict-free patches under the project's automatic write policy. Use `off` to disable either setting. Neither setting grants external service permissions.

Auto can deliver the pending task via MCP within a new pairing turn, after the destination confirms a one-use code. This is not a second Web post. When no widget ever loaded, a follow-up can open a separate chat with the same task context. Think still requires per-message proof.

`ntl-oc` opens the protected launcher. New sessions prefer a visible relay for pairing; a host that cannot save widget state can still deliver requests while the card is open.

For a verified Linux bundle, use `scripts/install-bundle.py` from the extracted directory. Staging is the default; `--activate` installs a stable launcher without requiring another archive. An existing tunnel or pending transaction blocks activation. [Installation and rollback](docs/update.vi.md) · [Acceptance evidence](docs/v6-2-2.md).

Type one request in OpenCode. Your own ChatGPT Web Free reads the repository, plans, edits in a separate worktree and runs the tests in a sandbox; the answer and the evidence appear right there. Quick start (Vietnamese): [docs/v6-2-quickstart.vi.md](docs/v6-2-quickstart.vi.md).

`ntl go` offers **GPT Web Free Auto** and **GPT Web Free Think** separately. Auto requests the web default, without claiming backend identity. Think stays local (`WAITING_FOR_THINK`): pairing a chat does not select Think for the next message. The native shared `opencode` server is **not protected**; no native model provider is installed.

What has run against the real ChatGPT Free, case by case, and what has not: [docs/v6-2-matrix.md](docs/v6-2-matrix.md) (Vietnamese).

There are no GitHub Actions. Checks and packaging run on your own machine: [docs/v6-2-local-checks.md](docs/v6-2-local-checks.md) (Vietnamese).

It needs an account that shows **Add custom MCP server** and **Tunnel** at chatgpt.com/plugins. The seven-day local confirmation is historical, not proof of a future message's mode.

Tested on CaramOS 1.7 (Ubuntu 24.04 base, x86_64, XFCE X11), OpenCode 2.7.0, Brave 159, bubblewrap 0.9.0.

## First time with ChatGPT Web

```sh
ntl setup                            # opens a separate window; you sign in to ChatGPT Free yourself
ntl tunnel setup tunnel_…            # after creating the tunnel and its key
cd project
ntl init --test 'unit=python3 -m unittest discover -s tests'
ntl open --web --trial auto
```

Follow [docs/tunnel.vi.md](docs/tunnel.vi.md) (Vietnamese) step by step. Each project and mode is paired with one chat, once, by pasting one line.

## Every day

```sh
cd project
ntl go                               # or: ntl go auto, ntl go think
```

For a new repository `ntl` asks before sharing. An identified card can request a new chat with an invitation only. Otherwise follow the pairing instructions in the TUI. Host consent is separate.

- A lost card comes back by itself: `ntl` reopens the chat you saved with `/ntl-chat`.
- `/ntl-take` puts a tested patch into your own tree, exactly the diff you saw, without committing.
- `ntl go auto --new` opens a clean session; `--pick` lists the paired ones.

## Without a tunnel: paste by hand

You need Rust 1.89+, git and bubblewrap. xclip is needed for the clipboard steps.

```sh
cargo build --release --locked
scripts/demo.sh                 # temporary repository, fixed reply, no AI, touches nothing of yours
target/release/ntl install      # ~/.local/bin/ntl, plus the plugin for your normal OpenCode
```

In a project of your own:

```sh
ntl init --test 'unit=python3 -m unittest discover -s tests'
ntl open
```

Then, inside OpenCode:

1. `/ntl --think Fix the add function in calc.py`. Name a file or a function, or paste a compiler error. The first time, `ntl` lists the files it would share and why, and asks for `--yes`.
2. Open chatgpt.com, pick Think yourself, paste and send.
3. Press Copy on the JSON block, return and type `/ntl-apply`.
4. If tests are still red, the next packet is already on the clipboard. The limit is 3 rounds.
5. If ChatGPT says code is missing, `/ntl-more src/a.rs:100-200` and paste again in the same chat.
6. `/ntl-follow Which line did you change?` asks a follow-up. `/ntl-report` shows the diff, the real test results and the `git apply` command for your repository.

Each round takes four actions from you: paste, send, copy, `/ntl-apply`.

| Command | Purpose |
| --- | --- |
| `/ntl [--think\|--auto] [--file path] [--yes] request` | Create a task and its packet |
| `/ntl-mcp …` | Create a task for ChatGPT to carry out over MCP |
| `/ntl-apply` | Apply the clipboard reply and run the tests |
| `/ntl-more path[:first-last]` | Add files or lines to the packet you are working with |
| `/ntl-follow [--full] question` | Continue a finished task. `--full` resends every file for a new chat |
| `/ntl-modes [auto\|think]` | Show the state of each part and why it is blocked, and choose a mode for this session |
| `/ntl-approve hash` | Approve a patch proposed over MCP |
| `/ntl-status` | State. For an MCP task it updates itself step by step |
| `/ntl-report`, `/ntl-cancel`, `/ntl-resume [rollback]`, `/ntl-doctor` | State, evidence, control, checks |

Every command has a CLI form with `--json`. See `ntl --help`.

## Cost

- `ntl` calls no inference API.
- `ntl open --web` uses your ChatGPT Free allowance: each request is one message. Session titles, `/compact` and OpenCode subagents cost none, because `ntl` answers or refuses them itself. When the allowance runs out the turn stops. It is not resent and the mode is not changed. OpenCode still has no outside network. OpenAI's documentation states no price for the tunnel, so `ntl` reports UNKNOWN.
- `ntl open` starts OpenCode in its own profile, with every provider denied and its processes in a network namespace that has only loopback. If that isolation cannot be set up, it exits with `COST_GUARD_UNVERIFIED` before OpenCode sees anything. Your own OpenCode settings, sign-ins and sessions are neither used nor changed, so your theme and history do not appear there either.
- This covers only what `ntl open` starts. Plain `opencode` still sends an ordinary prompt to whichever model you have selected.
- `ntl open --chatgpt` is separate, uses the network, and is never a fallback. It calls the Responses API on your ChatGPT plan. OpenCode documents this route for Plus and Pro, and a Free user reported error 400. Sign in with `ntl auth login`. Then turn off credit use for apps in ChatGPT under Settings → Usage, and start with `ntl open --chatgpt --credits-off`. That flag records your word, because `ntl` cannot read the setting.
- `ntl` does not measure network requests and cannot see your invoice. `ntl cost` prints the latest start, the isolation that was in place, and the reason if it was refused. The charge stays `UNKNOWN`.

If `ntl open --chatgpt` reports an API key in its profile:

```sh
ntl auth status                                   # kinds and IDs, never keys or e-mail addresses
ntl auth logout --profile chatgpt --dry-run
ntl auth logout --profile chatgpt --credential cred_…
```

This touches only `ntl`'s own profile. Your normal OpenCode sign-ins stay as they are.

## WEB_MCP

This needs an account that shows **Add custom MCP server** and an OpenAI tunnel. OpenAI's Help Center lists only Business, Enterprise and Edu for this feature. The owner's Free account showed it on 2026-12-30; another account may not. Setup, checks and removal are in [docs/tunnel.vi.md](docs/tunnel.vi.md) (Vietnamese). `ntl probe start` creates a disposable repository so you can test without risking a project. You paste the prompt once, and `/ntl-status` then shows each step as ChatGPT takes it. ChatGPT's own answer stays in ChatGPT.

To try Auto and Think on your own account, `scripts/live_test.py` walks you through seven turns and records the result. It does not open a browser.

## Risks

- A packet contains your source code, and OpenAI's data policy applies to it once you paste it. Secrets are filtered by file name and pattern, and an unusual format can slip through. Check the file list before you agree.
- The packet stays on your clipboard until you copy something else.
- With `--web`, ChatGPT may read parts of the committed, non-sensitive files of the open project. `ntl` shows that scope and asks before the first time.
- An MCP prompt contains a token. It works for one task, for one hour and for 300 calls. `/ntl-cancel` revokes it.
- Patches land in a worktree under `~/.local/state/ntl`, never in your checkout.

More in [docs/security.md](docs/security.md).

## Problems

| Message | What to do |
| --- | --- |
| `NOT_TRUSTED` | Run `ntl init` in the project |
| `COST_GUARD_UNVERIFIED` | Install bubblewrap. If the message names a model, check `/etc/opencode`. If it names a sign-in, see Cost |
| `NO_SANDBOX` | Tests stay locked until bubblewrap works. Run `ntl doctor` |
| `STALE` | The reply belongs to an older turn. Send the newest packet |
| `RECOVERY` | A write was interrupted. Run `ntl resume`, or `ntl resume --rollback` |
| `MODE_UNVERIFIED` | That mode has had no real turn yet. Run `ntl open --web --trial auto` |
| `MODE_UNAVAILABLE` | You reported that mode missing. Choose the other one, or run `ntl modes --available think` |

## Remove or roll back

```sh
ntl uninstall --dry-run
ntl uninstall            # keeps files you edited. --purge also deletes state, settings, the tunnel key and worktrees
ntl browser forget       # the only command that deletes the ChatGPT sign-in
```

Use `ntl update list` to check the previous version. Only use `ntl update rollback --yes` after the current session has finished and the previous bundle has been verified.

## Documentation

[Architecture](docs/architecture.md) · [Security](docs/security.md) · [Audit](docs/audit.md) · [Lineage](docs/v5-lineage.md) · [Acceptance](docs/acceptance.md) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

MIT, see [LICENSE](LICENSE). The design learned from miuuyy/codex-chatgpt-web, phishbacon/opencode-chatgpt-web and ristiisa/opencode-chatgpt-web. No code was copied: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
