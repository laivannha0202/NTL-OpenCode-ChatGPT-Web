# NTL-OpenCode-ChatGPT-Web

`ntl` takes patches written by ChatGPT Web, checks them, applies them in a separate Git worktree and runs your tests in a sandbox. You drive it from OpenCode 2.x with `/ntl…` commands, or from the command line. Author: Lại Văn Nhã. [Tiếng Việt](README.vi.md)

## Read this first: "GPT Web Free Auto" and "Think" appear only after you have tried them

Version 0.5 adds `ntl open --web`: type a request once in OpenCode and get the answer back there. It has run end to end against a fake host. What has run against the real ChatGPT: [docs/v5-1-matrix.md](docs/v5-1-matrix.md) (Vietnamese). Neither mode is in `/models` by default. Each one is added only after a real turn in that mode has gone out and come back on your own account and you confirmed the mode you saw.

It needs an account that shows **Add custom MCP server** and **Tunnel** at chatgpt.com/plugins. `ntl` does not read the ChatGPT page and cannot pick a mode for you. How it works and what is still untested: [docs/v5-transport.md](docs/v5-transport.md) (Vietnamese).

| | Auto | Think |
| --- | --- | --- |
| `ntl open --web`: type once, no pasting back | Fake host: works. Real ChatGPT: see the V5.1 matrix | Same |
| MANUAL: paste a packet, copy the reply | Works in the OpenCode TUI, tested with sample replies | Same |
| WEB_MCP: ChatGPT calls `ntl` through a tunnel | Real tunnel connected. Calls from ChatGPT: see the V5.1 matrix | Same |
| Mode confirmed | Only by what you say you saw | Same |
| Streaming | No. The answer arrives in one piece | No |

Tested on CaramOS 1.7 (Ubuntu 24.04 base, x86_64), OpenCode 2.7.0, Brave 159, bubblewrap 0.9.0. Per-item status: [docs/v5-1-matrix.md](docs/v5-1-matrix.md).

## First time with ChatGPT Web

```sh
ntl setup                            # opens a separate window; you sign in to ChatGPT Free yourself
ntl tunnel setup tunnel_…            # after creating the tunnel and its key
cd project
ntl init --test 'unit=python3 -m unittest discover -s tests'
ntl open --web --trial auto
```

Follow [docs/tunnel.vi.md](docs/tunnel.vi.md) (Vietnamese) step by step. Each project and mode is paired with one chat, once, by pasting one line.

## From the second time on

```sh
cd project
ntl go auto                          # or: ntl go think. Plain ntl go repeats the mode that last worked here
```

Type your request and wait for the answer right there. While the paired chat stays open in `ntl`'s ChatGPT window, there is nothing to paste or press. Other windows may cover it, but do not minimise it: the card stops after about 5 minutes.

- `ntl go` turns the tunnel on. If the NTL card is gone it reopens the window with last time's tabs. ChatGPT only runs a card that is on screen, so you may have to bring the chat to the front and scroll to the card; OpenCode tells you when.
- `ntl go auto --save-chat` stores the chat's address once, so `ntl` can reopen exactly that chat. In a long chat you still scroll up to the card once.
- `ntl go auto --new` opens a clean session and needs a new chat. A new session is never joined to an old conversation. `--pick` lists the paired sessions.
- Your word about the mode expires after 7 days. `ntl go` prints how to renew it, without pairing again.

What was measured against the real ChatGPT: [docs/v5-2-matrix.md](docs/v5-2-matrix.md) (Vietnamese).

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

To return to version 0.4.0, run `ntl tunnel stop`, check out `1c7e0b2` and run `target/release/ntl install` from that build. It reads tasks written by this version.

## Documentation

[Architecture](docs/architecture.md) · [Security](docs/security.md) · [Audit](docs/audit.md) · [Lineage](docs/v5-lineage.md) · [Acceptance](docs/acceptance.md) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

MIT, see [LICENSE](LICENSE). The design learned from miuuyy/codex-chatgpt-web, phishbacon/opencode-chatgpt-web and ristiisa/opencode-chatgpt-web. No code was copied: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
