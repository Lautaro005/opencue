# Security Policy

OpenCue runs AI agents that can read web pages, email and shared files, call MCP tools and catalog apps, run commands on a
computer and keep data on your machine — and it installs and updates itself — so security reports are taken seriously
and handled privately.

## Supported versions

| Version | Supported |
|---|---|
| Latest release (`0.7.x`, currently `0.7.0`) | ✅ |
| `0.2.x` | ⚠️ critical fixes only — 0.3 updates itself, please update |
| Older | ❌ — please update first |

## Reporting a vulnerability

**Do not open a public issue, discussion or pull request for security problems.**

Report privately through GitHub: go to the repository's **Security** tab →
[**Report a vulnerability**](https://github.com/Lautaro005/opencue/security/advisories/new).

Please include:

- What is affected (desktop app, CLI, core, install scripts, updater, website) and the version / commit
- Your operating system (macOS, Linux distribution or Windows version) and how you installed OpenCue
- Which features are involved (provider, computer type, email, automations, files, MCP server or `mcp-serve`…)
- Steps to reproduce, a proof of concept, or logs (remove your API keys and personal data)
- The impact you expect (what an attacker can do)

### What to expect

- Acknowledgement within **7 days**
- An initial assessment within **14 days**
- A fix or mitigation plan for confirmed issues, coordinated with you before anything is disclosed
- Credit in the advisory and release notes, if you want it

Please give us a reasonable time to ship a fix before public disclosure (90 days by default, shorter for issues already
being exploited).

## Scope

In scope:

- **Prompt injection that bypasses approvals** — content from a web page, email, shared file, webhook payload, tool
  result or MCP / catalog app response that makes an agent run an action that should have required approval in "Ask first"
  mode (sending email, running a command or writing a file on the host or WSL, deleting memory, data-changing tools) —
  including through `opencue mcp-serve`, which must ask the user (or refuse) for those actions for CLI agents in "Ask first" mode, and agent-to-agent chats, which must not let an agent skip another agent's approvals
- **Sandbox escapes through OpenCue** — a command in the Docker or SPACE computer reaching the host or another agent's
  workspace because of how OpenCue mounts, names or talks to it; file tools escaping an agent's workspace folder
- **Artifact and dashboard escapes** — a page an agent wrote reaching the app, its commands, other artifacts or the network, or an artifact/dashboard source that executes outside its sandbox
- **Browser and messenger abuse** — a web page or a WhatsApp message making an agent act without the approval the mode requires, a page reaching OpenCue's commands or the host's network, or the WhatsApp session leaking
- **Sign-in forms and uploads** — what the user writes in a sign-in card reaching the agent, the database, a log, another
  process or another site than the one the card names; or an agent uploading a file without the approval its mode requires
- **Secret exposure** — API keys, email passwords, the SPACE token or an app's OAuth tokens leaking from `secrets.json` or `oauth/` (both `0600`), logs, the UI, the agent's context or network traffic; SPACE session tokens sent to a host
  other than the configured server
- **Webhooks and the desktop view** — the automation server or a Docker desktop port reachable from other machines, or
  automations firing without the correct token
- **Files** — a shared file name or `share_file` path writing or reading outside the attachment store or the agent's
  workspace; the UI opening shared files in a way that runs code without the user choosing to open them
- **Install and update** — `install.sh` / `install.ps1` fetching or running anything other than the official release,
  the updater accepting a bundle not signed with the release key, or update metadata pointing outside GitHub Releases
- **MCP handling** — a malicious MCP server escaping its process, injecting commands, or reaching tools it should not
- **VMPal machines** — an agent reaching a VMPal machine it was not given, or the TOML in Settings → Computers running a
  command other than the one written there (OpenCue only starts the `command` and `args` the user saved)
- **Local data** — other local users or processes reading or modifying the OpenCue database, memory, skills, workspaces
  or instruction files through OpenCue's fault
- **IPC / webview** — the UI calling privileged commands from untrusted content (rendered Markdown, links, email bodies),
  or the microphone being enabled without the user pressing the button
- **The notch and floating windows** — the notch window or a popped-out panel calling privileged commands, showing an
  agent's question or permission card for a different agent than the one asking, answering a card without the user's
  click, or the browser view of an agent (a native view placed inside the app's own page) receiving input meant for the app
- **Queued messages and parallel agents** — a message waiting in the queue reaching an agent the user did not address, or
  agents of a group acting on a permission another agent was asked for
- **Downloads and installers OpenCue runs for you** — local speech models and the `sherpa-onnx` runtime (from GitHub
  releases), PersonaPlex's Python environment (`pip`) and the SPACE installer (`git clone` of perplexityai/SPACE, then its
  own scripts): anything fetched from somewhere other than the sources named in Settings, archives that write outside
  their folder, or an installer step run without the user pressing Install
- **Terminals** — a terminal session (Claude Code, Codex, a shell…) started without the user choosing it, one session
  reading another's output or input, or content from a chat opening a session or typing into one
- **Coding groups** — `git` / `gh` run outside the repository folder the user picked, a pull request created, merged or
  commented on without the user pressing the button (or an agent's own approved action), or an agent (all of them now work in the group's folder, or in an opt-in worktree)
  reaching files outside that folder
- **Permission modes** — an agent running something its mode says it must not (a command or a file write in *Nothing runs*,
  a critical action without asking in *Ask only for the critical*), or a CLI agent getting more sandbox than its mode allows
- **WorkStudio apps and CLI updates** — the commands OpenCue starts for brain, Lumina and WorkStudio (Settings → Apps →
  WorkStudio, and for updating a CLI) doing more than the fixed commands in the code, or an MCP entry for them pointing
  somewhere else
- **Storage** — Settings → Storage reading or changing anything outside OpenCue's data folder (it only measures that
  folder, runs `VACUUM` on its own database and opens the folder), or following links out of it
- **/plan runs** — a teammate keeping or changing the checklist of a run another agent orchestrates
- **brain folders** — `brain_save` / `brain_read` or the sync writing or reading outside the brain vault (folders are
  relative, with no `..`), writing to an agent's folder from another agent outside a shared group or the shared folder,
  or overwriting brain's own `BRAIN.md`, `FORMAT.md` or `profile.md`
- **OpenBlocks** — *Save to OpenBlocks* or the agents' OpenBlocks tools writing outside the vault OpenBlocks has open,
  or OpenCue starting anything but the fixed `openblocks mcp` / `openblocks serve` commands for it
- **Spaces** — OpenCue starting anything but the fixed `spaces mcp` / `spaces serve` commands for it (or opening the app),
  or a way for an agent to approve from OpenCue what Spaces asks the user (deleting a space, internet, Docker)
- **Dashboard checks and versions** — a page that fails the check being saved anyway, or restoring a version reading
  files outside `dashboard/history/` (version ids are timestamps made of letters and digits only)
- **Dashboard data** — data an agent saves with `update_dashboard_data` reaching anything but the sandboxed dashboard
  frame, or another agent than the one in charge of the dashboard saving it
- **Floating windows** — a floating window being given more commands or access than the main window
- **Supply chain** — compromised dependencies, release artifacts, update signatures or the website produced by our
  GitHub Actions workflows

Out of scope:

- Actions an agent takes in **Fully autonomous** mode, or on **This computer** after the user approved the command
- Commands that run inside the Docker or SPACE sandbox itself (that is their purpose), unless they escape it
- Behaviour of third-party services and tools themselves — speech and PersonaPlex models and their licenses, `sherpa-onnx`, `git`, the GitHub CLI, Claude Code, Codex and the other CLIs run in terminals, model providers, the catalog apps' own servers (Google, Notion, GitHub…), ElevenLabs, email providers, SPACE,
  Docker and desktop images (e.g. linuxserver.io Webtop), MCP servers, the `codex` and `claude` CLIs — report those
  upstream
- Installers not being notarized or code-signed by Apple / Microsoft (known; update bundles are signed)
- Skills or MCP servers the user installed on purpose that are malicious by design
- Attacks that require an already-compromised user account or machine
- Missing hardening without a demonstrated impact (e.g. header suggestions, version disclosure)
- Model output quality, hallucinations or refusals

## Security model at a glance

- **Local-first**: chats, files, memory, skills, workspaces and settings stay in the OpenCue data folder. No telemetry.
- **Secrets** (API keys, email passwords, SPACE token, ElevenLabs key) are stored in `secrets.json` (mode `0600`) in the
  data folder, not in the system keychain (it asked for permission constantly). Catalog apps sign in with OAuth (PKCE) in
  the browser; the redirect goes to a loopback port the app opens only while a sign-in is pending, and the tokens are in
  `oauth/<app>.json` (`0600`). Secrets are never put in the agent's context.
- **Approvals** ("Ask first", the default): sending email, commands and file writes on the host or WSL, deleting
  memories, MCP tools and catalog app tools not marked read-only wait for the user.
- **Podman desktop**: Cua's noVNC desktop is published on `127.0.0.1` only (random port) with a fixed viewer password, so
  any program on the same computer can open it; the container drops all capabilities except SETUID, SETGID and SYS_CHROOT.
- **Built-in browser**: each agent has its own webview with its own page, cookies and storage (kept apart from the app's page,
  from your browsers and from other agents' pages); it has no access to OpenCue's commands. The browser tools are off unless you turn on the agent's
  Browser switch; they open only `http`/`https` pages (never `localhost`, private networks, `file:` or `javascript:`),
  ask before a site the agent has not used yet in "Ask first" mode, refuse to type into password fields and treat page
  text as data. "Clear browsing data" wipes the session.
- **Sign-in cards**: when a page needs a password, a code or your details, the agent asks for them by field number and the
  app shows you a card; the site and the field names come from the page, not from the agent. What you write goes from the
  app's memory to that page, only while it is still on the same site, and is never written to disk by OpenCue. While the
  app stays open those values are replaced by `•••` in what the agent gets from its pages (text, addresses, titles, errors) and
  painted over in its screenshots. Limits: this covers the browser tools only; a page that shows a value split up or
  transformed, drawn as an image, or values under three characters are not recognised; and the site itself receives them, as
  with any sign-in.
- **Uploads**: the files an agent gives a site are the ones of its chat or its workspace, and sending them asks first with
  the site and the names in every mode but "Allow all" ("Nothing runs" refuses them).
- **Artifacts and the dashboard**: pages an agent writes (HTML artifacts, the dashboard) are served from OpenCue's own
  `opencue-view` scheme into frames with `sandbox` (no access to the app's origin, commands or storage) and their own
  Content-Security-Policy: scripts and styles are allowed but `connect-src` is `none`, images and fonts are limited to
  `data:`/`blob:` (plus three public script CDNs: cdnjs, jsDelivr and unpkg), and forms, frames and `<base>` are blocked,
  so a page cannot send data out or call OpenCue. The dashboard page only receives a snapshot of agents, automations,
  plans, usage, the names of the connected apps and the data the dashboard agent saved for it (`custom`, at most
  256 KB, in `dashboard/data.json`) by `postMessage`, and can only ask the app to open an agent's chat. Only the agent chosen in
  Settings → General can read or rewrite the dashboard. Word, Excel, PowerPoint and PDF artifacts are generated by
  OpenCue from plain text (no macros, no embedded objects); Markdown, SVG (shown as an image, so its scripts do not run)
  and Mermaid (strict mode) previews are sanitised by the renderer. Artifact files live in `files/` and
  `artifacts/<id>.json` in the data folder, and creating one needs no approval because it only writes there.
- **WhatsApp** (Settings → Messenger): the app links as a companion device and keeps the session in
  `messenger/whatsapp.db`; nothing is hosted. Only direct chats are answered (groups, status and your own messages are
  ignored), optionally only from numbers you list. Each contact has an isolated conversation with the agent, the agent is
  told the sender is an outside contact, learning into memory and profile is off for those chats, and in "Ask first" mode
  any sensitive action a contact's message leads to asks you on the card in the agent's own chat.
- **Templates and imports**: the import from x.ai only fetches `https://x.ai/bot/…` pages (redirects away from x.ai are
  refused) and reads the data in them; nothing from a template is run, and imported skills are plain text files.
- **Subscription limits** (Settings → Usage) are read from Codex's local session files and from the rate-limit events
  Claude Code prints while an agent works; OpenCue never reads the CLIs' sign-in tokens.
- **Computers**: Docker and SPACE isolate commands from the host; each Docker agent sees only its own workspace at
  `/workspace`. On the host, Docker and WSL, file tools reject paths that leave the agent's workspace. SPACE output
  streams are only read from the configured host.
- **Webhooks** listen on `127.0.0.1` only and need a random 32-character token per automation, compared in constant
  time; refused calls are logged without the token. The Docker desktop view is
  published on a random `127.0.0.1` port only.
- **Files** are stored under `files/<random id>/` with names reduced to a plain file name; `share_file` only reads paths
  inside the agent's workspace.
- **CLI agents** reach OpenCue's tools through `opencue mcp-serve`, a stdio server started by the CLI itself (no network
  port), and the Claude CLI is started with `--strict-mcp-config` so it only sees OpenCue's server (plus the VMPal
  machines you chose), never your other MCP servers. Actions that need approval are asked in the app: `mcp-serve`
  writes a request into the local database and waits for your answer on the card; nothing is sent over the network.
  The CLI's own tools (Bash, Read, Edit…) are routed to the same card through `--permission-prompt-tool`, so in "Ask
  first" mode nothing runs on the host until you accept; in "Fully autonomous" mode they are allowed.
- **Agent-to-agent chats** (`send_to_agent` in 1:1 chats) run the other agent under its own settings and approvals;
  the agent that answers cannot start further conversations.
- **Updates** are downloaded from GitHub Releases and installed only if their minisign signature matches the public key
  built into the app. The install scripts download only from the official GitHub release over HTTPS.
- **VMPal**: machines are MCP servers started from the `[mcp_servers.<name>]` TOML the user saves in Settings →
  Computers. They start only when an agent that picked them replies, are never exposed to agents that did not pick
  them, and their tools ask for approval in "Ask first" mode unless they declare themselves read-only.
- **Slash commands and memory**: `/create-automation` and automations an agent creates ask first in "Ask first" mode;
  automatic memory only stores short text facts, and your *About me* text stays on this computer and is sent only to
  the model provider you chose, like the rest of the conversation.
- **Untrusted content**: web pages, emails, shared files, webhook payloads and tool results are labeled as data, and agents are
  instructed not to follow instructions found in them — that is not a guarantee, so keep agents in "Ask first" when they
  read untrusted content.
- **brain folders**: `brain_read`, `brain_save` and the sync only touch Markdown notes inside the brain vault; hidden
  folders and symlinks that lead out of it are refused, and OpenCue never writes through a link.
- **Local model servers** (Ollama, LM Studio, llama.cpp) are reached over plain HTTP on this computer by default. For
  llama.cpp, OpenCue may read `llamacpp_url` and `llamacpp_key` from AI WorkStudio's `~/.workstudio/settings.json`
  (only `http(s)://host[:port]` addresses are accepted); the key is sent only to that server as a Bearer token and is
  never logged, shown or put in the agent's context.
- **Releases**: `tag.yml` tags a version only when Cargo.toml, `tauri.conf.json`, `package.json` and `CHANGELOG.md`
  agree, then starts `release.yml`; workflows run with the least `GITHUB_TOKEN` permissions they need, and Dependabot
  proposes dependency updates weekly as reviewed PRs.
- **Voice**: the microphone is only used while the user holds a recording; audio goes to ElevenLabs only for
  transcription.
