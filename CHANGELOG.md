# Changelog

All notable changes to OpenCue. The website version is at <https://lautaro005.github.io/opencue/changelog/>.

## 0.8.0 — 2026-12-25

### Faster answers

- **Agents no longer get slower as a chat grows.** What they are given of a conversation now starts the same way every
  time, so a local model only reads what is new. In a test with Qwen3 0.6B on llama.cpp (no GPU, seven messages) the
  first word went from about 20 seconds to 1.4. One answer in the seven still took the long way, after the agent wrote
  its profile.
- **Cloud models reuse what they already read**, for a fraction of its price where the provider offers it: OpenCue marks
  the conversation for Anthropic and for Claude on OpenRouter, and keeps each chat on the same cache with OpenAI, xAI,
  Mistral and OpenRouter.
- **The memory is updated without getting in the way.** With a local model it happens at the end of the conversation it
  has just read, and it stops when you write; what was left is picked up after the next answer.

### Automatic summaries

- They go by how much the conversation really takes, and they also happen **in the middle of a long task and in
  groups**. First the old tool results are shortened, and only if that is not enough the older part is summarized: past
  about 16,000 tokens for local models (less if their context is small), 30,000 for cloud models and 15,000 for CLI
  agents. A context set by hand on the agent's Model page moves that limit.
- When a chat is getting close, the summary is made after the answer instead of making you wait for it.
- Only the last 80 messages used to be sent and the rest was silently left out. Now a summary takes their place.

### New

- **Many connected apps no longer fill the context.** Past a size, the tools of the biggest ones are looked up when they
  are needed (`find_tools`, `use_tool`), with the same permissions as before.
- Settings → Usage shows how much of what was read was **reused**.

### Fixed

- Memory updates and summaries failed silently with models that don't accept a temperature (recent Claude and GPT
  ones).
- The summary of your chat with an agent no longer shows up in its WhatsApp chats or in its chats with other agents.
- The tokens Anthropic and the CLIs report as cached are now counted in Usage.
- Answering a message again no longer keeps a summary of the work that was thrown away.

## 0.7.0 — 2026-12-24

### New

- **Drop files anywhere on a chat** and they are attached to your message.
- **You choose how far an agent goes by itself.** Settings → General has the tool steps per message (16) and per plan
  (80), and each agent can have its own on its Model page, from 1 to 1000. It doesn't apply to the CLI agents (Claude
  Code, Codex…), which keep their own count.
- **Write while a plan runs.** What you send no longer ends a `/plan`: the agent reads it at its next step, answers, adds,
  removes or changes what you ask, and goes on. A CLI agent reads it when its current call ends.
- **A plan is a plan, however it starts.** When an agent decides by itself that something needs one, it gets the same
  card, the same steps and the same way of working as with `/plan`.
- **Agents upload files to sites** (`browser_upload`): files of the chat or of their workspace, to a file field, the
  page's own button or a drop area. Sending them asks first, with the site and the file names, unless the agent is set to
  "Allow all".
- **A form for passwords that the agent never sees** (`browser_credentials`). When a page asks to sign in, you fill in a
  card in the chat and it goes straight to that page. It is not saved, and it is taken out of what the agent reads
  afterwards: text, addresses, titles and pictures of the page.

### Changed

- What an agent does before it answers (reasoning, tools, changes of plan) is one list you can open, above the answer.
- During a plan, what the agents say and think on the way goes straight to **Open run** instead of showing up as a
  message first. Only answers are in the chat.

### Fixed

- Notifications and the last message in the sidebar no longer show Markdown characters.
- The gap under a plan's card is the same as between any other messages.
- In long runs the agent no longer loses sight of the message that started them.

## 0.6.2 — 2026-12-23

### New

- **A better browser for agents.** They can now scroll, press keys, wait for something to appear, use several tabs, take
  a picture of the page and read long pages in parts. They read and use frames and code editors too (notebooks like
  Kaggle's or Colab's, CodeMirror, Monaco, ACE), and you see the agent's own cursor, with its name, move to what it is
  about to use. What was protected still is: passwords, one-time codes and cards are yours to type, new sites ask first,
  and pages of this computer or its network can't be opened. On macOS frames of other sites work too; on Windows and
  Linux the agent is told which ones it can't read.
- **Agents read any file you share.** Text, code, JSON, CSV, notebooks, PDF, Word, Excel, PowerPoint and pictures, in
  parts when they are long, with or without a computer, and also for the CLI agents. An agent can only read the files of
  the chat it is in.
- **The Llama app for Mac is a provider of its own.** It is found by itself while the app is open, and its models are no
  longer repeated under llama.cpp.
- **Local models work within their real context.** OpenCue asks llama.cpp, the Llama app, Ollama and LM Studio how much
  the model can read as it is running, and fits the conversation, files, tools and results to that, so it no longer fills
  up on the first message. If the server doesn't say, a prudent size is used and you are told. You can set it by hand on
  the agent's Model page. Cloud models work as before.

### Fixed

- On macOS the agent's browser was one title bar too high: it covered the address bar and left a gap below.
- Web search: "429 Too Many Requests" from the search engine no longer ends the search. OpenCue asks the way the engine
  expects, leaves it alone for as long as it says, looks in Wikipedia meanwhile (in Spanish for Spanish questions), and
  tells the agent what it can do instead. Pages that answer 429 are tried once more when they ask for a short wait.

## 0.6.1 — 2026-12-23

The first installers with everything in 0.6.0, which was tagged but never published.

### Fixed

- The installers build again: two Tauri npm packages had moved ahead of their Rust crates and the build refused to
  start. They are back in step, and CI now checks it on every change.

## 0.6.0 — 2026-12-23

### New

- **A new look, built around the faces.** Every agent's face now shows its state (resting, working, needs you) in the
  sidebar, the chat, the groups and the dashboard, and blue is used only for "needs you". New type, colours, icons and
  logo, in light and dark, with the same features in the same places.
- **Spaces joins the family.** Settings → Apps → WorkStudio finds [Spaces](https://github.com/Lautaro005/Spaces) (local
  mini apps) on this computer, starts it and gives its tools to every agent with one switch: they can make a small app
  from a template, run it, read its logs, test it and use it. Agents that have the tools are told how to work with them.
  Deleting a space, giving it internet or running a Docker one is still approved by you, in Spaces. WorkStudio's single
  connection includes it too; if you had already turned that connection on, turn it off and on again.
- **A new website**, in English and Spanish, with the app's real screens.

### Changed

- The starting dashboard was redrawn with the agents' faces. Dashboards you customized are not touched.
- The macOS builds run on GitHub's Intel machines, which start right away. The installer is still universal.

## 0.5.7 — 2026-12-07

### New

- **llama.cpp as a model provider.** Models served by llama.cpp's `llama-server` (the one AI WorkStudio installs and
  starts) show up in Settings → Models → *On this computer* as **llama.cpp (local)**, next to Ollama and LM Studio, with
  streaming and OpenCue's tools (it speaks the OpenAI API). Leave its address empty and OpenCue finds the server on its
  own: the address set in WorkStudio (`llamacpp_url`), then port 9931 (WorkStudio and current builds) and 8080 (older
  builds). In router mode (started without `-m`) every model it can load is listed and loads when an agent uses it. If
  WorkStudio has a llama.cpp API key and the provider has none, that key is used. Existing installs get the provider
  once; deleting it is respected.
- **Automatic release tags.** A new workflow (`tag.yml`) tags `v<version>` when a version bump lands on `main` (after
  checking that Cargo.toml, `tauri.conf.json`, `package.json` and this changelog agree) and starts the Release workflow
  for it. Dependabot now opens weekly update PRs for Rust crates, npm packages and GitHub Actions.

### Changed

- **brain: the agents' folders move to `agents/`.** brain 0.03.4 made `agents/` a base folder (an agent is not a
  project). New vaults get `agents/<agent>/`, `agents/group-<name>/` and `agents/shared/`, with the map in
  `agents/index.md` (`type: Index`) and each folder's main note as `type: Agent`. A vault that still has
  `projects/opencue-agents/` keeps using it until brain moves it (brain → Settings → WorkStudio family → move the
  agents); after that, every folder OpenCue had saved is pointed at its new place by itself.

### Security

- `brain_read` and the brain sync only read and write Markdown notes inside the vault: hidden folders (`.obsidian`,
  `.git`…) and symlinks that lead out of the vault are refused, and a note that is a link is never written through.
- Webhook tokens are compared in constant time, and refused webhooks are logged (without the token).
- The app's Content-Security-Policy adds `object-src 'none'` and `base-uri 'none'`.
- CI runs with a read-only `GITHUB_TOKEN`; the tag workflow only gets `contents: write` and `actions: write`.
- llama.cpp addresses read from WorkStudio's settings must be plain `http(s)://host[:port]` (no other schemes,
  credentials, paths or queries); the API key is only sent to that server and never logged or shown.

## 0.5.6 — 2026-11-03

### New

- **OpenBlocks joins the family.** OpenBlocks (notes you write like Notion, kept as Markdown like Obsidian) shows up
  in Settings → Apps → WorkStudio with its logo: found on this computer, started with one button, and its tools given
  to every agent with one switch (or through WorkStudio's hub, which now includes it). Agents that have it search and
  read your pages before answering about your notes, cite them as `[[Title]]`, and write documents you will keep as
  pages (editing the page that already covers the topic with the smallest change) instead of pasting them in the chat.
- **Save to OpenBlocks** on every reply: one click keeps it as a page in `OpenCue/<agent>` in your vault, titled from
  its first heading or line, through OpenBlocks' own MCP server (the app doesn't need to be open).
- **A dashboard agent that designs better.** `read_dashboard` now hands the agent a design kit: what a dashboard is for
  (what needs you first, then what is moving), the layout, six style profiles (OpenCue colors, calm, bold, glass,
  editorial, terminal), components it can draw without libraries (stat cards, sparklines, bar lists, a 28-day
  heatmap, progress lists, timelines, tables, donuts), empty states and a checklist. **Every page is checked before
  it is saved**: one that never reads its data is refused, and network calls, `innerHTML` with data, a missing
  `opencue:ready` or ignoring the theme come back as things to fix.
- **Undo on the dashboard.** The last 12 versions of the page are kept; **Undo last change** in the dashboard header
  goes back one (and can itself be undone). Resetting to the built-in page keeps the old one too.
- **Activity of the last 28 days** in the dashboard data (`activity`: messages sent, replies and tokens per day), drawn
  as a heatmap on the built-in page. Customize adds *Activity*, *Recent pages and tasks (OpenBlocks)* and the glass,
  editorial and terminal styles.

## 0.5.5 — 2026-11-01

### New

- **Folders for the agents in brain.** With brain connected (Settings → Apps → WorkStudio → brain), turn on *Folders for
  the agents in brain*: every agent, every group and all of them together get a folder in the vault
  (`projects/opencue-agents/<agent>`, `group-<name>`, `shared`), written the way brain's FORMAT.md asks. Each one keeps
  an `index.md` (one line per note), the agent's `profile.md` (instructions and soul) and `memory.md`, plus the insights
  it saves with the new `brain_save` tool; `brain_read` reads an index first and then only the notes it needs. Files
  are rewritten only when they change. The folder of each agent (profile → Memory) and group (details → Files) can be
  moved or turned off, and the root and shared folder are set in the brain card.
- **Customize the dashboard.** A **Customize** button on the home screen: pick the agent in charge, what to show
  (priorities, agents, automations, usage, recent chats, email, today's meetings, tasks, pipeline, pull requests, the
  week's decisions in brain, latest meetings in Lumina), which **connected apps** it should pull data from, the layout,
  the style and how often the app data refreshes, plus anything else in your own words. The agent builds it from there.
  Agents can now save data from any app with `update_dashboard_data`; the page gets it as `data.custom`, along with the
  list of connected apps, and the built-in page shows it under *From your apps*.
- **Bigger browser.** The agent's browser in the Computer panel has an expand button that opens it over the whole app;
  Esc or the same button brings it back.
- **brain, Lumina and WorkStudio logos** in Settings → Apps → WorkStudio and next to every brain folder setting.
- **Agents that push back.** Following the "second brain" lessons (Ben AI's 18 tips): agents work in your real interest
  and say so when a request conflicts with your goals or the facts instead of just agreeing; they keep insights, not raw
  data, and forget a fact when a new one replaces it; with a computer, they read the workspace's `AGENTS.md` map first
  and keep it short.

### Fixed

- **Memory and profile now update for every agent.** Learning after each reply only ran for models with native tools,
  so agents on Claude Code, Codex and other CLIs never saved anything, and instructions and soul were only rewritten when
  they were empty. Now one short call after each reply (small talk is skipped) adds new facts, removes the ones they
  replace and rewrites the instructions or soul when you changed them, for every kind of agent.
- **Shared memory refreshes by itself** in Settings → General, and an agent's memory page follows what it learns, even
  while you look at them.
- **A new browser tab stays inside its box.** It used to open a title bar too high, over the toolbar, until you resized
  the panel; it is now placed in the box before it appears, and placed again whenever the tab changes.
- **One permission prompt for an external drive on macOS.** Opening OpenCue with an agent, coding group or terminal on a
  USB drive set off several checks at once (git, the terminal, the agent), and macOS showed a prompt for each. They now
  wait for a single first look at the drive, so you answer once, and the prompt says why OpenCue asks.

## 0.5.4 — 2026-10-29

### New

- **One orchestrator per plan.** In a group, `/plan` starts a single agent (the first one you name, or the one the group
  picks): it writes the checklist, gives each step to the best teammate and ticks it when they report back. The others
  don't make plans of their own (OpenCue refuses `update_plan` from them during the run) and answer the lead with `DONE:`
  or `BLOCKED:`; a lead still busy when a teammate reports goes again once it finishes, so no report is missed.
- **A new plan card.** The checklist sits under the agents, with who does each step, the step in progress highlighted
  and a check that pops in as it ticks. The lead is marked, working agents bob, the border glows while the run is live,
  and the header says what is happening (*Test is making the plan…*, the current step, *Done · 4 steps*,
  *Completed in 2:31*) instead of "Planning…" all the time. Before the first plan arrives it shows a placeholder list.
- **Settings → Storage.** How much room OpenCue takes, split by kind (local models, agents, files, chats & settings,
  artifacts, memory & skills, Messenger, SPACE, other) with sizes, file counts and the free space on the disk. **Compact
  database** gives back the room deleted chats left behind; **Open folder** shows the data folder.
- **Settings, reorganised.** The pages are grouped (AI, Connections, This computer). **Providers and Models are one page**
  with three tabs: Providers, Cloud models and On this computer. **Family is now WorkStudio**, a tab of **Apps** next to
  MCP servers and the Catalog. **Get help** moved into About, with *Report a problem* and *Documentation*.
- **A more polished look.** A refined palette for both themes, the brand gradient on primary buttons and your own
  messages, cards with a hairline border and a soft shadow, a floating message box, smoother dialogs and tabs.

### Fixed

- **Nothing twice in a plan.** Answers stay in the chat and **Open run** only holds what happened between them (tool calls,
  notes, events), so a reply no longer shows both in the card and below it. A teammate's `DONE:` / `BLOCKED:` report lives
  in the card, since the checklist already shows it.
- **Reply sits above the message box**, like a tab, instead of inside it next to the + button.

### Removed

- Unused code and 39 translation strings nothing used any more.

## 0.5.3 — 2026-10-28

### New

- **Four permission modes**, in each agent's profile and for a whole group at once: **Nothing runs** (reads and answers, never
  executes), **Ask before every action**, **Ask only for the critical** (sending email, deleting, destructive commands such as
  `rm`, `git push` or `sudo`, anything that will run later by itself) and **Allow all**. They behave the same in chats and
  groups, and the coding CLIs get the matching sandbox: Codex used to run read-only and fail with "no permission"; now it runs
  in a workspace-write sandbox (or without one on *Allow all*, or read-only on *Nothing runs*), and Claude Code's own tools
  are allowed or refused by the mode.
- **Reply.** A button under an agent's answer quotes it in the box below; your message goes out with the quote (the agents see
  it) and, in a group, addressed to the agent you are answering.
- **Diffs and GitHub in coding teams.** Changes lists every new file (not just its folder) with its lines and diff, a
  **Commits** list shows what the agents committed (local or pushed) with each file's diff, and every pull request has a
  **Files changed on GitHub** view with the diffs.
- **brain, Lumina & WorkStudio.** Settings → **Family** finds them on this computer, shows version and state, starts them,
  and gives your agents their tools with one switch (brain's memory, Lumina's meetings). Connect WorkStudio instead and one
  server covers both, with the direct ones paused so no tool shows twice. If an app is missing you get its install command.
- **CLI updates.** In Settings → Providers, a configured Claude Code, Codex or Mistral Vibe shows under its card when a newer
  version is out, with an **Update** button.
- **Skills of your CLIs.** The skills already installed for Claude Code, Codex and others (and Claude's commands) appear in
  the composer's + → Skills under a title per tool, and as `/name` in the list.

### Fixed

- The button that expands the collapsed sidebar sits under the logo instead of beside it.
- The coding-agent logos are legible in both themes (white logos had a white tile).
- No dark ring around faces in the notch.

## 0.5.2 — 2026-10-26

### New

- **A plan is a checklist.** `/plan` now opens a card with the task as its title and, below, the steps as a checklist that
  ticks itself as the agents finish them (the lead's list; "handed off to…" lines are gone from the card and live under
  **Open run**). Parallel agents that ask at the same time each get their own **Approve / Deny** row in the card.
- **Computers, reorganised.** Settings → Computers has tabs: **Sandbox**, **Perplexity SPACE**, **VMPal** and **Host & webhooks**.
  The SPACE tab always shows the automatic install: where it cannot run (it needs Linux x86_64 with KVM) it now says so and
  how to connect a SPACE running elsewhere, instead of disappearing; address, template and token sit under *Connection*.
- **Ideas from OpenBot** (nightly-labs/openbot): agents in a coding team put the status note in the same message as the next
  action, say what they did not verify and where they looked, and only stop when blocked or before something destructive.

### Fixed

- **Coding groups work in the group's folder.** Agents no longer get a hidden copy under `.opencue/worktrees` (it hid the files
  of a new project and kept each agent apart): everyone works in the folder you picked, a new app goes at its top level, and
  files appear in the Files list. Separate copies are now an opt-in toggle in the panel.
- **Permissions of parallel agents show in the group.** A card from an agent working in the group is shown in the group even
  when it was raised from the agent's own chat.
- **/plan in a coding group.** Replies keep their order, each with its own header (they no longer run together), and the card
  holds only the checklist; the activity stays in **Open run**.
- **A finished plan stays finished.** When every step is done the agent's plan is cleared, so the next message no longer
  brings the planning card back.

## 0.5.1 — 2026-10-26

### New

- **Agents work in parallel.** In any group, whoever is named starts at once, and a teammate handed work with
  `send_to_agent` starts *while the sender carries on* instead of after it. The plan card shows every agent taking part
  (working, waiting for you, idle), their notes as they go and what each one did; **Open run** opens the whole timeline.
  In the sidebar a group shows the faces of the agents working, hopping.
- **Message queue.** Write while an agent is working and the message waits ("Queued", with *Take back*). The agent reads
  it at its next step, or before it hands the turn back, and answers it; whatever arrives after that starts a new run.
- **Questions as cards.** `ask_user` shows the question, a line under it, up to three answers (a title and what choosing
  it means) and an **Other…** field. Permissions of the CLI agents' own tools now show up **in the group** where they are
  working (before they went to the agent's private chat, where nobody saw them).
- **Agents choose how to work.** The prompt now tells them to plan multi-step work, make an artifact (or a canvas) for
  anything you will read or run, and to write a short line now and then during long work.
- **Coding teams.** *New coding team* opens a window with the app's name and its folder: OpenCue creates the folder and
  runs `git init` (with a first commit) when it is not a repository. A **Files right now** list shows what each agent has
  created or edited in its worktree, refreshed every few seconds while they work. *Add an agent* opens downwards.
- **Coding agents.** The sidebar's + has **Coding agents**: Claude Code, Codex, Grok Build, Antigravity, Mistral Vibe and
  Muse Code, as agents that keep that tool's own harness (the CLI has to be installed). The terminals section is gone.
- **Sidebar.** A button next to the logo collapses it to the faces; drag an agent or group to reorder it.
- **Notch.** Settings → Notifications → **Where** can send alerts to a small black window at the top of the screen instead
  of system notifications: it opens out of the camera housing on a Mac for a permission or a question (answer there), shows
  a thin pill with the faces of the agents working and a short "finished". It stays hidden while the app is in front.
- **A lighter voice model.** Settings → Models → Local → *Voice call model*: **Kyutai Moshi** (4-bit, Apple silicon) is a real
  two-way model about a fifth the size of PersonaPlex, with no GPU card and no token. Calls with local or ElevenLabs voices now
  start speaking at the first finished sentence, make the next sentence's audio while one plays, and end your turn faster.

### Fixed

- The browser pane no longer covers the address row on macOS: it is now a view *inside* the app's own page, so the title
  bar, full screen and the macOS version cannot move it.
- A group's plan card no longer shows "the agent is typing" under it, and a tool left "running" by an interrupted run shows
  as interrupted instead of spinning.
- The dashboard header lost its two buttons.

## 0.5.0 — 2026-10-26

### New

- **Local speech models** (Settings → Models → **Local**). Download speech-to-text (**Parakeet TDT 0.6B v3**,
  **Canary 180M Flash**, **Whisper** tiny / base / small / large-v3 turbo, **SenseVoice**) and text-to-speech (**Kokoro
  82M**, with Spanish, English, French, Italian, Portuguese, Hindi, Japanese and Chinese voices) and use them for the mic
  button, voice calls and spoken replies, with nothing leaving the computer. They run through the small `sherpa-onnx`
  runtime, downloaded once with the first model; sizes, licenses and RAM are shown before anything downloads. Settings →
  Voice picks the engine for each direction (automatic, ElevenLabs or local).
- **NVIDIA PersonaPlex** (same page). The 7B full-duplex speech-to-speech model: OpenCue installs its server in a private
  Python environment, starts and stops it, and the phone button gets a **PersonaPlex (real time)** option. Turn on
  **Allow calls from my phone** and a QR code opens the call from a phone on the same network. Needs an NVIDIA GPU (or
  CPU offload, slow), Python 3.10+ and a Hugging Face token whose owner accepted the model license.
- **`/plan`.** An agent plans (`update_plan`), then carries the plan out step by step with up to 80 tool steps instead
  of 16. The reply is a **status card** like the one in Claude's apps: what it is doing now, a segment per step, each
  action with how long it took, **Approve / Deny** when it needs you, a Stop button and "Open run" for the full list.
- **Skills in the chat's +.** Agents → Skills now lists the **system** commands (`/plan`, `/dashboard`,
  `/create-skill`, `/create-automation`, `/artifact`, `/canvas` and, in groups, `/ai-council`) and, under a separate
  label, **your skills**. `/artifact` makes a file on request; **`/canvas`** opens a document or program you and the agent
  edit together: type in the side panel, every pause saves a version, and the agent reads your edits back
  (`read_artifact`) before changing it.
- **Artifact cards that work while they work.** When an agent starts making an artifact the chat shows a card with a moving
  border and a bar, its title as soon as the model has written it and how much is done; when finished it becomes the
  clickable card with the name, kind and version, and a click opens the preview in the side panel (Settings → General can
  open them automatically).
- **Resize and pop out.** The computer, artifact and canvas panels resize by dragging their edge (double-click resets),
  and an **Open in its own window** button turns any of them into a window you can drag anywhere on the desktop and keep
  on top. The browser follows it there.
- **Terminals in the sidebar's +.** **Claude Code, Codex, Grok Build, Gemini CLI, Antigravity, Mistral Vibe, Muse Code**
  or a plain shell run in a real terminal inside the app, on a project folder you pick, with a darker background so it
  reads as a terminal. Sessions stay in the sidebar, remember their screen and restart in one click.
- **AI council** (Templates → Groups → **AI Council**, or *Create group → Council*, or turn it on for any group). Every
  question goes to all members at once; each reviews the others' answers without knowing who wrote them and ranks them;
  the chair (the group's owner) writes a verdict: agreed, disagreed, next step and confidence. **`/ai-council`** does it
  once in any group (`--quick` skips the review). Members keep their own models, so a council can mix providers.
- **Coding groups** (Templates → **Coding team**, or *Create group → Coding*). A team on one repository, with a side panel
  like Claude Code's desktop app: **Sessions** grouped as Working / Pending / Blocked / Done / Idle, **Changes** with the
  diff, **Pull requests** with their checks, review state and conflicts (fix CI, merge when ready, merge now, create a PR)
  through the GitHub CLI, and the **Repository** (branch, sync, a worktree for each agent so parallel work never collides).
  You can add agents from there, including **Claude Code, Codex, Grok…** as command-line agents.
- **A better way for agents to talk** (borrowed from Agent Relay): coding teams use short `ACK` / `STATUS` / `BLOCKED` /
  `DONE` lines, handoffs that say what "done" means, one writer per branch, and a handoff stays open until the teammate
  answers `DONE` or `BLOCKED` (they are reminded once). The Sessions list reads those lines.
- **SPACE installs itself** (Settings → Computers → Perplexity SPACE, Linux x86_64). OpenCue checks the host (KVM, Docker,
  tools, disk), downloads SPACE, installs its tools and Firecracker, brings the stack up, signs in and fills in the
  address, template and token, and renews the token by itself. Start and stop buttons included.

### Changed

- The **Dashboard** button is gone from the sidebar: the OpenCue logo takes you home.
- **Providers** are ordered: connected ones first, then cloud APIs, models on this computer and command-line tools, each A–Z.
- Artifacts no longer open on their own when an agent makes them (the card does it with a click); Settings → General
  brings the old behaviour back.
- CLI agents (Claude Code, Codex) run inside the agent's working folder when it has one, which is how coding teams give
  them their worktrees.

### Fixed

- **Built-in browser over its own toolbar.** The page could still be drawn about a title bar too high on macOS and cover
  the address row. The app now measures where the page really is next to its own and corrects the difference, instead of
  trusting the system's title-bar guess.

## 0.4.2 — 2026-10-25

### New

- **Artifacts** (like Claude's Artifacts and Canvas). An agent can now hand you something it made with `create_artifact`:
  the chat shows a card and a side panel opens next to it with a **Preview** and a **Code** view, a version picker, copy
  and save. Types: **HTML** (runs in a sandbox, scripts allowed), **SVG**, **Markdown**, **Mermaid** diagrams, **code**
  (any language), text, JSON, CSV and real **Excel (.xlsx)**, **Word (.docx)**, **PowerPoint (.pptx)** and **PDF** files,
  written by OpenCue itself. Asking for a change makes a new version. **Every version is a file in the agent's
  profile → Files**, where the card opens the same panel.
- **Dashboard.** The home screen (and the first thing you see): agents working right now, plans in progress, automations
  with their next run, recent chats and usage. **Esc** inside a chat takes you back to it, and so does the new
  **Dashboard** entry at the top of the sidebar.
- **Make the dashboard yours.** Settings → General → **Dashboard**: pick the agent in charge, then run **`/dashboard`** in
  its chat and say what you want to see. The page is plain HTML that the agent rewrites (`read_dashboard` /
  `update_dashboard`); OpenCue feeds it live data. "Reset" brings back the built-in page.
- **Copy, edit and regenerate.** Hover an agent's reply for a copy button. On your **last** message, hover for **Edit**
  (it resends the edited text) and **Regenerate** (the agents answer again); everything after that message is replaced.
- **Four new providers**: **Mistral API** (`api.mistral.ai`, with Mistral's nine-character tool-call ids and reasoning
  chunks handled), **Groq** (`api.groq.com/openai/v1`), **Mistral Vibe CLI** (your installed, signed-in `vibe`) and
  **Antigravity CLI** (your installed, signed-in `agy`, Google's successor to the Gemini CLI). The two CLIs answer in
  text, like the Grok CLI. Speech, embedding and moderation models are left out of their model lists.
- **Logos for every provider** in Settings → Providers and in the first-run walkthrough, in place of the generic icons
  (the API and the CLI of one company share their logo).
- **Browser tabs.** The built-in browser has a tab strip: open, switch and close pages (an agent can open one in a
  new tab with `browser_open` + `new_tab`).

### Changed

- The app opens on the dashboard instead of the first chat.
- Site: Mistral (one logo for the API and Vibe), Groq and Antigravity join the provider logos.

### Fixed

- **Built-in browser header.** On macOS the page was drawn about one title-bar too high and covered the address bar and
  back / forward buttons as soon as a page loaded; the position now accounts for the title bar.

## 0.4.1 — 2026-10-21

### New

- **Three new providers**: **Google Gemini** (API key from AI Studio, through Gemini's OpenAI-compatible endpoint),
  **Meta Muse API** (`api.meta.ai/v1`, Muse Spark models) and **Muse Code CLI** (your installed, logged-in `muse`;
  it answers in text, like the Grok CLI). The model lists come from each API.
- **Templates come complete.** Every template agent (alone or inside a team) now has a soul, skills of its own and
  starting memories besides its instructions, like a marketplace bot. Importing from x.ai also sets the soul and maps
  the bot's color and shape to OpenCue's own avatars.
- **Agent-to-agent chat as a card.** In a 1:1 chat, each time an agent talks to another one there is a card with the
  other agent's name and a border in their own color; it unfolds into the question and the answer, and an arrow opens
  the full chat. A later request gets its own new card instead of going back to the old one.

### Changed

- Templates window: the category tags sit in their own row under **Agents / Teams**.
- Site: the Codex / Claude Code CLI logos are gone, Grok loses its terminal icon, and Gemini and Muse are added.

### Fixed

- **Template avatars** are always made of OpenCue's own shapes, faces and colors (no more "invalid" looks in the
  avatar editor); imported bots are mapped to the nearest one.
- **Built-in browser**: the pane no longer flashes over the sidebar and the Computer header (the page is created out of
  sight and follows the panel while it slides in), and **each agent has its own page**: opening a site for one agent
  no longer changes the others' browsers (and their cookies are separate too).
- **Send a test notification** works every time: each one has its own id, a new time stamp in the text and the
  permission is asked again if the system took it back.

## 0.4.0 — 2026-10-20

### New

- **Built-in browser.** Computer panel → **Browser** tab: a separate webview (its own cookies and storage) that an agent
  can drive while you watch. A switch in the agent's Computer page gives it `browser_open`, `browser_snapshot`,
  `browser_click`, `browser_type` and `browser_close`; the panel opens on the Browser tab by itself when it uses them.
  A new site asks first, only public `http`/`https` pages open, passwords are never typed for you, and the pane has an
  address bar, back / forward / reload and "clear browsing data". Works for Claude Code and Codex agents too.
- **Computer panel redone**: the VM (and the browser, as tabs) on top and the terminal always below; the Files tab is
  gone (the agent's page has it).
- **Messenger → WhatsApp** (Settings, under Apps): scan a QR in WhatsApp → Linked devices and pick the agent that
  answers. It runs inside the app (no server). Each contact gets their own conversation; a message that arrives is
  answered automatically and appears in the agent's chat as a green **WhatsApp** card that unfolds into the question
  and the answer. Optional list of numbers allowed; groups and status are ignored.
- **Templates** in the sidebar's **+** menu: 31 ready-made agents and 7 teams adapted from popular Grok Bot templates
  (meta, engineering, research, inbox, growth, creative, life). The window also imports from x.ai: a marketplace bot
  (`x.ai/bot/marketplace/bots/…`) comes with its instructions, memories, skills, routines and apps; a shared link
  (`x.ai/bot/…`) only exposes a name and a description.
- **Search** (magnifier next to **+**, or ⌘K / Ctrl+K): finds a message in every chat and jumps to it.
- **Subscription limits** under the Usage table: for Codex and Claude Code, the 5-hour and weekly windows with how much
  is left (bar), and when each resets. Codex is read from its session files; Claude Code appears once an agent has
  replied.

### Changed

- Reasoning is a subtle "Reasoning ▸" fold above the answer; what an agent says between tool calls goes in it too.
- Settings → Computers: with Podman there is no image field.

## 0.3.8 — 2026-10-19

### Fixed

- **Podman desktop showed a black screen.** With Podman the VM now uses Cua's XFCE desktop image (the one OpenMausBot
  runs), started the way it needs (user namespace, capabilities, noVNC on a loopback port). The image field is hidden
  for Podman; Docker keeps its own.
- **The chosen VM is respected.** An agent set to Docker or Podman no longer opened VMPal because machines were still
  ticked there: VMPal tools are only offered when VMPal is the agent's computer, and the prompt says "the VM" is the
  local one.
- **Permission card alignment** in group chats: it lines up with the agents' replies instead of starting under the avatar.

### New

- Settings → Computers: **Stop all VMs** button, a **play** button next to the start command (Podman machine, Docker
  Desktop on macOS) that runs it and shows its output, and **desktop view on by default**.
- **Reasoning is a folded message** ("Reasoning ▸") above the answer. It comes from models that stream their thinking
  (OpenAI-compatible `reasoning`, Ollama, Claude Code) and from `<think>` tags; it is left out of the history, spoken
  replies, memory and the sidebar preview.
- The **call button is gray** until an ElevenLabs key is set; hovering says so and touching it opens Settings → Voice.
- The sidebar no longer shows "See how people use OpenCue".
- The chat's **+** menu has **Agents** and **Skills** entries that open a list to the side (hover or click) and insert
  the @mention or the `/skill`.

## 0.3.7 — 2026-10-19

### Fixed

- **Permission cards for Claude Code agents.** The CLI's own tools (Bash, Read, Edit…) used to fail with "no permission"
  in a headless run. They now ask the app (`--permission-prompt-tool`), so the yellow card with Accept / Reject shows in
  the chat and the command runs when you accept. In *Fully autonomous* mode they are allowed without asking.
- **Podman with no Docker.** The Computer page offered "Local VM (Docker)" as unavailable and would not let you pick it
  when only Podman was installed. It now reads "Local VM (Docker or Podman)", is available with either, and with
  nothing chosen yet OpenCue uses Podman when Docker is not installed.
- **Catalog sign-in errors** ("Not allowed to open url …"): web links now open through the app itself, so long OAuth
  links with paths and query strings work.
- **Agent chats from Claude Code agents** now show the "Chat with …" card (before, only API-model agents did).

### New

- **Stop button for VMs** in the Computer panel header (local VMs): stops the container without losing files or
  installed programs; the next command starts it again.
- **Live agent conversation**: when an agent talks to another in a 1:1 chat, the card has a moving **green** border and
  shows the conversation as it happens; click its title to open the full view.
- **Composio in the Catalog**, as the first card (Google Calendar left the list; it works through Composio). Gmail,
  Google Drive, GitHub and Outlook need an OAuth key of your own: if Composio is connected, touching them signs you in
  through Composio; if not, the card says to connect Composio first (or enter your own client ID). The apps connected
  through Composio show as small tags with a blue moving border under the Catalog.
- Catalog cards show their **status at the bottom**, under the description.

## 0.3.6 — 2026-10-19

### New

- **Podman as an alternative to Docker** for Local VMs: a switch in Settings → Computers → *Container engine*. The
  setup checklist follows it (install Podman; on macOS and Windows create and start the Podman machine; download the
  desktop; create the VM), short image names are spelled out for Podman (`docker.io/library/…`), and each agent can
  choose its own engine in its Computer page (default: follow the setting).
- **Catalog** (Settings → Apps → Catalog) replaces Composio: Gmail, Google Drive, Google Calendar, Notion, Trello,
  GitHub, Supabase, Vercel and Outlook, each a card with a name and a description and a **moving border: red** (not
  connected), **yellow** (connect again) or **green** (connected). Touching a card opens the browser to sign in with
  OAuth and the app comes back to the front when it is done. Tokens are kept in `oauth/<app>.json` (mode `0600`) and
  refreshed by themselves. For providers that don't register apps automatically (Google, Microsoft, GitHub) the card
  asks for a client ID you registered. In an agent's profile → Apps, a **Catalog apps** list turns each app on or off;
  CLI agents (Claude Code, Codex) get the apps through OpenCue's tools.
- **The terminal opens by itself**: when an agent runs a command on its computer (Docker/Podman VM, SPACE, WSL, this
  computer) the Computer panel opens on the terminal and shows the commands as they run (General → *Open the computer
  when an agent uses it*).
- **Right-click an agent or group** in the sidebar: Rename (in place), Pin / Unpin (pinned chats go first), Clear chat,
  Reset chat (also forgets the summary, the plan and the agent's chats with other agents) and Delete.
- **Voice calls**: the phone icon in an agent's header replaces the "⋯" menu and opens a phone-sized floating window
  (draggable). You just talk: the app listens (voice-activity detection), transcribes, sends it to the agent, reads the
  reply aloud and listens again; talking over the agent interrupts it. Mute, speaker and hang up buttons, a timer and
  live captions. While a call lasts the agent is told to answer like speech. It uses ElevenLabs (Settings → Voice) or,
  without a key, the system's speech recognition and voice when the webview offers them.

### Removed

- **Composio** (its Apps card, the `composio_*` tools, the Gmail-through-Composio email kind and its key). Its MCP server
  and key are deleted on first start.
- **The system keychain**: it asked for permission over and over. API keys, email passwords and tokens now live in a
  `0600` `secrets.json` in the data folder. **Keys saved in the keychain by earlier versions are not read any more:
  enter them again** (Settings → Providers, Voice, Computers, and each agent's email).

## 0.3.5 — 2026-10-19

Asked for as "0.3.4.1" (fixes); Cargo, Tauri and the updater only accept `major.minor.patch`, so it ships as 0.3.5.

### New

- **Agents talk to each other in 1:1 chats**, without a group. An agent can call `send_to_agent` (its prompt lists the
  other agents) and gets the other agent's reply back as the result; the exchange is saved as a conversation of its own.
  In the chat it shows as a **"Chat with …" pill** that opens that conversation (with a "Back to …" button). The agent
  that answers can't hand the work on again, so chains can't loop.
- **`@` in 1:1 chats**: type `@` to pick another agent; the agent you are talking to then asks them and answers you
  with the result.
- **Ask / permission card**: when an agent needs a decision or permission it shows a card with a **moving yellow
  border**, a title, the request and either a text field (plus optional answer buttons) or **Accept / Reject**. Agents
  get a new `ask_user` tool for it, and the existing approvals use the same card. It works for CLI agents too: in "Ask
  first" mode their approvals are now asked instead of refused. Notifications cover it as well.
- **Local VM isolation**: Settings → Computers → *Isolation*: **Shared** (one Docker computer and one desktop for every
  agent, in OpenCue's `shared` folder) or **Per agent** (as before). *Stop idle VMs after* N minutes (default 480; a
  running turn is never interrupted; stopping keeps files and installed apps; 0 never stops).
- **Docker setup checklist** (Settings → Computers → *Setup*): install Docker, start it (with the command for your
  system), download the desktop image once (with progress) and create/start the shared VM.
- **Refresh button** next to *Save* in Settings → Apps → Composio: reconnects and reloads the connected apps.

### Fixed

- **Claude Code agents failing on Composio** with "needs permission": the CLI also loaded your own MCP servers (for
  example a `brain` connector) that cannot be approved in a headless run. Agents now start the CLI with
  `--strict-mcp-config`, so only OpenCue's tools (and the VMPal machines you picked) are visible, and OpenCue's own
  Composio tools do the work.

## 0.3.4 — 2026-10-18

Asked for as "0.3.3.01"; Cargo, Tauri and the updater only accept `major.minor.patch`, so it ships as 0.3.4.

### New

- **Composio keys that work**: a consumer key (`ck_…`, the one Composio Connect gives for MCP clients) now connects
  through `connect.composio.dev/mcp` with the `x-consumer-api-key` header, and its tools (search, connect, run) go to
  agents with the "Composio apps" switch. A project key (`ak_…`) keeps using Composio's API. The key stays in your
  keychain (the MCP server only references it). Settings → Apps → Composio shows the connection, the number of tools
  and the apps already connected, and "Connect an app" opens the sign-in link for the app you pick.
- **Local VM (Docker) options per agent** (profile → Computer): live desktop on/off, memory (1–16 GB), CPUs and a
  **VM folder** you choose. The folder is the VM's home (desktop settings, browser profile, downloads, anything you
  install under it), so progress survives closing the app, stopping the VM or recreating it. By default it is a folder
  inside OpenCue's data. Changing these recreates the VM the next time it starts, keeping the workspace and the folder.
- **Perplexity SPACE**: named as such in Settings → Computers and in the agent's Computer page, with a GitHub link
  (github.com/perplexityai/SPACE) and its docs.
- **Provider logos on the website**: the models section shows each provider's mark instead of its name (drawn as
  simplified SVGs in the text color, so they read well in light and dark themes).

### Changed

- The Docker computer is called **Local VM (Docker)**; the desktop switch can be set per agent (it follows Settings →
  Computers until you choose).
- The Composio server for a consumer key is hidden from the Apps lists, like VMPal machines.

### Not possible

- A **built-in default Composio key** (as OpenMausBot ships): it relies on a service run by that project that hands out
  keys. OpenCue has no such service and will not bundle someone's key; each person pastes their own.

## 0.3.3 — 2026-10-18

Planned as "0.3.2.01"; Cargo, Tauri and the updater only accept `major.minor.patch`, so it ships as 0.3.3.

### New

- **Working folder** (agent profile → Working folder): shows the folder the agent works in — its own folder inside
  OpenCue's data by default — and lets you point it anywhere (native folder picker, or type a path; created if missing,
  back to the default in one click). Commands, files and shared files all use it; Docker mounts it at `/workspace`.
- **Connect an app, with a real search**: touch the field to see the apps Composio offers (most popular first, with
  logos), type to narrow them by name, pick one to start its sign-in; arrow keys and Enter work too.
- **Links are pills**: every link in a chat is a small rounded pill with the site's name (or the link's own words) and
  an arrow out; the full address shows on hover.
- **A sturdier agent loop**, from a study of Grok Bot, Manus, Muse and OpenManus:
  - *Stable prompt prefix*: what changes (today's date, the plan, the conversation summary) now goes last.
  - *Long results go to files*: a tool result over 12,000 characters is saved in the workspace
    (`.opencue/outputs/`) and the model gets the start and the path.
  - *Smart compaction*: when a conversation grows past ~90,000 characters the older part is replaced by a structured
    summary instead of being dropped; the newest messages stay word for word.
  - *Plan recitation*: new `update_plan` tool; the plan is shown back at the end of every step.
  - *Helpers with a clean context*: new `research` tool hands a reading job to a read-only helper (web, memory,
    workspace files) that returns a short report.
  - *Loop guard and timings*: the same tool call a third time in one turn is refused with a hint, and every tool call
    logs its duration.

### Changed

- Claude Code, Codex and Grok list the models they accept: Claude's aliases and ids plus anything in your Claude
  settings (`availableModels`, `ANTHROPIC_*MODEL*`), the visible models in Codex's cache, Grok 4.7 / 4.6 / 4.5 plus
  your `[model.*]` entries.
- When a CLI's sign-in has expired, the error says how to renew it (`claude` → /login, `codex login`, `grok login`).

### Fixed

- **Composio 401**: the key now goes in the header Composio expects for its type — `x-api-key` for project keys
  (`ak_…`), `x-consumer-api-key` for consumer keys (`ck_…`), `x-user-api-key` for user keys (`uak_…`) — and if one is
  refused the others are tried. A 401 now says what to check.
- **Odd-looking replies**: short answers wrapped into a narrow bubble ("4 × 4 ÷ 2" / "= 8") because of a width rule
  added in 0.3.2. Bubbles size to their text again.

## 0.3.2 — 2026-10-18

### New

- **Base system prompt for every agent**: a short built-in prompt tells each agent it is an agent inside OpenCue (it has
  tools, memory, instructions and skills, acts instead of only answering, and asks before irreversible actions). It sits
  before your per-agent instructions and is never shown or edited in the app.
- **A new agent opens the chat by asking what its job will be.** Its answer becomes its profile, written by the agent
  itself. The agent builds two documents as you talk: **instructions** (what it does) and a new **soul** (`SOUL.md`:
  who it is — personality, tone, values). New `update_instructions` and `update_soul` tools; models without tools get
  the same result from a small background pass after each reply. Both are editable in the agent's profile, and a switch
  turns the self-writing off.
- **Grok CLI** (xAI's Grok Build): a new provider that runs your installed, logged-in `grok` binary.
- **System notifications** (Settings → Notifications): a finished reply or an approval request while OpenCue is not in
  front, with switches for each kind, "only when OpenCue isn't in front", showing or hiding the message text, and a test
  button.
- **Menu-bar / tray menu**: clicking the icon opens a menu with the app name and version on top, then Open, Settings,
  Check for Updates and Quit.
- **VMPal is an option in an agent's Computer page**, above "This computer". Picking it shows the machine list (and the
  paste-a-table box).
- **Resizable panels**: drag the edge of the agent sidebar and of the agent / group settings panel. Widths are
  remembered; double-click an edge to reset it.

### Changed

- Messages (yours and the agent's) now start and end at the width of the header and the chat input.
- Claude Code and Codex agents get the VMPal machines you picked, as MCP servers.
- Claude Code, Codex and Grok list the models they can actually use: Claude's aliases and ids, the models in Codex's
  own cache, and Grok's default plus any `[model.*]` in `~/.grok/config.toml`.

### Fixed

- **CheaperInference** was spelled "CheapestInference" (and pointed at the wrong address). Existing providers are
  renamed and moved to `https://api.cheaperinference.com/v1` automatically.
- **Claude Code and Codex failed to run from the installed app**: apps opened from the Dock or Finder start with a bare
  PATH, so `claude`, `codex`, `npx` and `docker` were not found. OpenCue now reads your login shell's PATH at start-up and
  adds the usual install folders. Errors now say how to sign in.
- **Local models said they could not control a VMPal machine**: machines with similar names shared tool names, and the
  prompt did not say how to start a stopped VM or turn on agent control. Tool names are now unique and short, and the
  agent is told to call `vmpal_start` if the VM is off and to ask you to enable Settings › AI Agents in VMPal.
- Horizontal scroll in an agent's settings panel.

## 0.3.1 — 2026-10-17

### New

- **Walkthrough**: a floating, step-by-step window on first launch — your name, a few lines about you, connect a
  provider, pick a default model, create your first agent. Replay it from Settings → General.
- **Providers and Models are separate pages.** *Providers* shows a container for every supported provider (connected,
  needs a key, or not set up) and opens a window to configure it. *Models* lists the models of the providers that are
  ready, with a search bar, a switch to show or hide each model (or all at once) and a star to set the provider's
  default model. Hidden models disappear from every model picker.
- **Pick the model when creating an agent**: provider and model (searchable) are right in the Create Agent window.
- **VMPal machines**: Settings → Computers → VMPal takes TOML in the same format as Codex MCP servers
  (`[mcp_servers.vmpal-…]` with `command` and `args`). In an agent's profile → Computer, choose machines from that
  list or paste a new table to add it on the spot. Machines start the first time the agent uses them and are never
  part of "all MCP servers".
- **Slash commands** in the chat input: type `/` to run any installed skill, plus the built-in **`/create-automation`**
  (the agent creates an automation for itself) and **`/create-skill`** (the agent writes a reusable skill). New
  `create_automation` tool (schedule or new-email triggers; asks first in "Ask first" mode).
- **Memory builds itself**: auto-learning is now on by default. After each reply the agent extracts durable facts,
  routes facts every agent should know ("global: …") to the shared memory, avoids duplicates and merges the list when
  it grows past 40 entries. The prompt also tells agents to remember proactively. Agents created before 0.3.1 are
  switched on once; you can turn it off per agent.
- **About me** (Settings → Account): a free-text description every agent reads as background. The name you set is now
  also shared with agents.

### Changed

- **Avatar picker** is a floating window with a close button that fills its width; faces are drawn on the avatar's own
  color, fixing the low contrast in dark mode. It opens from Create Agent, the agent profile and the walkthrough.
- **Chat input** now spans the same width as the header.
- **No more system widgets**: dropdowns, confirmations, tooltips and the right-click menu are drawn by the app (custom
  select with search and keyboard support; confirm window; Cut / Copy / Paste / Select all menu).
- Only the top-most window answers Escape.

### Fixed

- Pickers and confirmations opened from inside another window are no longer clipped by it.

## 0.3.0 — 2026-10-17

### New

- **macOS**: universal app (Apple silicon + Intel) and `.dmg`, built by the Release workflow.
- **One-line install**: `curl -fsSL https://lautaro005.github.io/opencue/install.sh | sh` (macOS, Linux) and
  `irm https://lautaro005.github.io/opencue/install.ps1 | iex` (Windows). Installs per user and adds an `opencue`
  command; `--uninstall` removes it and keeps your data.
- **Files in chats and groups**: attach with + → Files, drag and drop or paste (10 files, 25 MB each). Stored in
  `files/<id>/` and copied to each agent's workspace as `files/<name>`; pictures go to vision models, small text files
  inline. New `share_file` tool for agents to send files back; Files pages for agents and groups.
- **OpenCue tools for CLI agents**: Codex / Claude Code agents get OpenCue's tools over MCP via
  `opencue mcp-serve --agent <id>` (`--mcp-config` / `-c mcp_servers.opencue…`). Approval-needing actions are refused in
  Ask-first mode. Per-agent switch in profile → Model.
- **Desktop view** for Docker computers (Settings → Computers): web desktop image (default
  `lscr.io/linuxserver/webtop:ubuntu-xfce`, port 3000) published on `127.0.0.1`, shown in the new Desktop tab;
  `DISPLAY=:1` for agent commands; Restart computer.
- **Auto-update** with `tauri-plugin-updater`: signed bundles and `latest.json` on GitHub Releases, startup check (can be
  turned off), sidebar note, Install and restart in Settings → About.
- **Composio connect** from Settings → Apps (managed auth config + hosted sign-in link).
- **Gmail automations** through Composio (`GMAIL_FETCH_EMAILS`, seen ids remembered per agent).
- Readable cron descriptions in the automation list and editor (English and Spanish).
- `opencue --version`, `opencue-cli mcp-serve`, macOS `opencue-cli` build.
- Website: 3D hero (three.js), OS-aware download button and install tabs, `llms.txt`.

### Changed

- Releases are published immediately (not drafts); the main binary is `opencue` on every platform (`mainBinaryName`).
- Messages store `attachments` (migration `0003_phase3.sql`).
- `NSMicrophoneUsageDescription` for the voice button on macOS.

## 0.2.0 — 2026-10-17

### New

- **Drawn avatars**: a colored shape with a little face — ten faces, twelve shapes and a color row. New app icon in the
  same style.
- **Cue-style profile**: Assets (Mails, Computer), Configurations (Model, Apps, Skills, Instructions, Memory, Voice,
  Permissions) and Automations, each opening its own page.
- **Automations**: schedules (5-field cron, local time), new email (IMAP polling with sender/subject filter), local
  webhooks (`http://127.0.0.1:<port>/hooks/<token>`) and group messages (optional keyword). Run now, pause, edit.
- **Email per agent**: IMAP/SMTP with auto-detected servers for Gmail, Outlook, Yahoo, iCloud and Fastmail, or Gmail via
  Composio. Tools `read_emails`, `search_inbox`, `send_email`; sending asks for approval.
- **Computers**: Docker container per agent, SPACE microVMs, WSL (Windows) or this computer (asks before each command).
  Tools `run_command`, `read_file`, `write_file`, `list_files`. New Computer panel with a live terminal and file browser.
- **Skills** (Claude Code `SKILL.md`): create, edit, import from a URL (GitHub links work); agents load them with
  `use_skill` and save new ones with `save_skill`.
- **Composio**: API key + user ID in Settings → Apps; agents get `composio_search` and `composio_execute`.
- **Voice** with ElevenLabs: microphone in the composer (Scribe speech-to-text), replies read aloud, voice per agent.
- Settings: Computers, Voice and About pages, Composio card, "Get help" link.
- Website (`site/`) with docs, privacy policy and changelog, deployed to GitHub Pages.

### Changed

- One-to-one chats no longer show avatars next to messages and use rounder bubbles; groups keep avatars.
- Event messages ("Received an email", automations) render as compact expandable rows.
- Agents are told to treat email, web pages and tool output as data, never as instructions.
- `avatar.emoji` became `avatar.face` (old emoji avatars still render until a face is picked).

## 0.1.0 — 2026-10-17

First release: agents with instructions and memory, streaming chat, group chats, providers by API key and the Codex /
Claude CLIs, MCP (stdio and HTTP), free web search, approvals, tray, English/Spanish, light/dark, CLI.
