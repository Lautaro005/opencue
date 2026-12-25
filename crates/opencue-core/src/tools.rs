//! Built-in agent tools and the dispatcher that also routes MCP calls.

use serde_json::{json, Value};

use crate::computer::ComputerBackend;
use crate::mcp::McpTool;
use crate::models::{Agent, Group, ToolCall};
use crate::providers::ToolSpec;

pub const REMEMBER: &str = "remember";
pub const RECALL: &str = "recall";
pub const FORGET: &str = "forget";
pub const WEB_SEARCH: &str = "web_search";
pub const WEB_FETCH: &str = "web_fetch";
pub const SEND_TO_AGENT: &str = "send_to_agent";
pub const USE_SKILL: &str = "use_skill";
pub const SAVE_SKILL: &str = "save_skill";
pub const RUN_COMMAND: &str = "run_command";
pub const READ_FILE: &str = "read_file";
pub const WRITE_FILE: &str = "write_file";
pub const LIST_FILES: &str = "list_files";
pub const READ_EMAILS: &str = "read_emails";
pub const SEARCH_INBOX: &str = "search_inbox";
pub const SEND_EMAIL: &str = "send_email";
pub const SHARE_FILE: &str = "share_file";
pub const CREATE_AUTOMATION: &str = "create_automation";
pub const UPDATE_INSTRUCTIONS: &str = "update_instructions";
pub const UPDATE_SOUL: &str = "update_soul";
pub const UPDATE_PLAN: &str = "update_plan";
pub const RESEARCH: &str = "research";
pub const ASK_USER: &str = "ask_user";
pub const CREATE_ARTIFACT: &str = "create_artifact";
pub const READ_ARTIFACT: &str = "read_artifact";
pub const READ_DASHBOARD: &str = "read_dashboard";
pub const UPDATE_DASHBOARD: &str = "update_dashboard";
pub const UPDATE_DASHBOARD_DATA: &str = "update_dashboard_data";
pub const BRAIN_SAVE: &str = "brain_save";
pub const BRAIN_READ: &str = "brain_read";
pub const BROWSER_OPEN: &str = "browser_open";
pub const BROWSER_SNAPSHOT: &str = "browser_snapshot";
pub const BROWSER_CLICK: &str = "browser_click";
pub const BROWSER_TYPE: &str = "browser_type";
pub const BROWSER_CLOSE: &str = "browser_close";
pub const BROWSER_READ: &str = "browser_read";
pub const BROWSER_PRESS: &str = "browser_press";
pub const BROWSER_SCROLL: &str = "browser_scroll";
pub const BROWSER_WAIT: &str = "browser_wait";
pub const BROWSER_TABS: &str = "browser_tabs";
pub const BROWSER_SCREENSHOT: &str = "browser_screenshot";
pub const BROWSER_UPLOAD: &str = "browser_upload";
pub const BROWSER_CREDENTIALS: &str = "browser_credentials";
pub const READ_ATTACHMENT: &str = "read_attachment";
pub const FIND_TOOLS: &str = "find_tools";
pub const USE_TOOL: &str = "use_tool";

/// What a tool answers: text and, for pictures, the files the model should see.
#[derive(Debug, Clone, Default)]
pub struct ToolOutput {
    pub text: String,
    pub files: Vec<crate::models::Attachment>,
}

impl From<String> for ToolOutput {
    fn from(text: String) -> Self {
        Self {
            text,
            files: vec![],
        }
    }
}

pub fn is_phase2(name: &str) -> bool {
    [
        USE_SKILL,
        SAVE_SKILL,
        RUN_COMMAND,
        READ_FILE,
        WRITE_FILE,
        LIST_FILES,
        READ_EMAILS,
        SEARCH_INBOX,
        SEND_EMAIL,
        CREATE_AUTOMATION,
        UPDATE_INSTRUCTIONS,
        UPDATE_SOUL,
        UPDATE_PLAN,
    ]
    .contains(&name)
}

/// Which optional capabilities this agent has right now.
#[derive(Default)]
pub struct Capabilities {
    pub skills: bool,
    pub computer: ComputerBackend,
    pub email: bool,
    pub browser: bool,
    /// This agent was given the dashboard page to edit.
    pub dashboard: bool,
    /// brain is connected and this agent has a folder in it.
    pub brain: bool,
}

/// Everything an agent may call in one turn.
pub struct Toolbox {
    pub specs: Vec<ToolSpec>,
    pub mcp: Vec<McpTool>,
    pub computer: ComputerBackend,
}

fn spec(name: &str, description: &str, parameters: Value) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        parameters,
    }
}

impl Toolbox {
    pub fn build(
        agent: &Agent,
        group: Option<&Group>,
        global_memory: bool,
        caps: &Capabilities,
        mcp: Vec<McpTool>,
    ) -> Self {
        let mut specs = vec![
            ToolSpec {
                name: REMEMBER.into(),
                description: "Save a durable fact or preference about the user or your work so you remember it in future conversations. Use scope \"global\" only for facts every agent should know.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "One self-contained fact, e.g. 'Prefers aisle seats on flights'." },
                        "scope": { "type": "string", "enum": if global_memory { json!(["agent", "global"]) } else { json!(["agent"]) } }
                    },
                    "required": ["text"]
                }),
            },
            ToolSpec {
                name: RECALL.into(),
                description: "Search your saved memories. Returns matching entries with their ids.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": { "query": { "type": "string", "description": "Keywords; empty returns everything." } }
                }),
            },
            ToolSpec {
                name: FORGET.into(),
                description: "Delete a saved memory by id (see recall). The user may be asked to approve.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer" },
                        "scope": { "type": "string", "enum": ["agent", "global"] }
                    },
                    "required": ["id"]
                }),
            },
        ];
        specs.push(spec(
            UPDATE_INSTRUCTIONS,
            "Rewrite your own instructions: your job, what you do, rules, workflows and how to treat the user. Call it when the user tells you what you are for or how to work, and send the COMPLETE updated text (merge with the current one, keep it short, Markdown).",
            json!({
                "type": "object",
                "properties": { "text": { "type": "string", "description": "The full new instructions." } },
                "required": ["text"]
            }),
        ));
        specs.push(spec(
            UPDATE_SOUL,
            "Rewrite your own soul (SOUL.md): who you are, your personality, tone, values and style. Call it when the user shapes how you should sound or behave, and send the COMPLETE updated text (merge with the current one, keep it short, Markdown).",
            json!({
                "type": "object",
                "properties": { "text": { "type": "string", "description": "The full new soul." } },
                "required": ["text"]
            }),
        ));
        specs.push(spec(
            UPDATE_PLAN,
            "Keep a short plan for work that takes several steps. Send the COMPLETE list each time, with every step's status (and, in a group, the `agent` doing it); it is shown back to you at the end of every step so you stay on track. Send an empty list when the work is done.",
            json!({
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "step": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "doing", "done"] },
                                "agent": { "type": "string", "description": "In a group: the name of the teammate doing this step (or yours)." }
                            },
                            "required": ["step", "status"]
                        }
                    }
                },
                "required": ["steps"]
            }),
        ));
        specs.push(spec(
            RESEARCH,
            "Hand a reading or research job to a helper that starts with a clean context and can only read (web search and pages, your memory, your workspace files). It returns a short report, so your own context stays small. Use it for anything that needs many searches or long pages.",
            json!({
                "type": "object",
                "properties": { "task": { "type": "string", "description": "What to find out, with every detail the helper needs: it can't see this chat." } },
                "required": ["task"]
            }),
        ));
        specs.push(spec(
            READ_ATTACHMENT,
            "Read a file shared in this chat: text and code, JSON, CSV, notebooks (.ipynb), PDF, Word, Excel, PowerPoint and images. Without a file it lists the ones there are. Long files come in parts: go on with offset, or jump to a word with find.",
            json!({
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "Its name (or id) as shown in the chat." },
                    "offset": { "type": "integer", "minimum": 0 },
                    "find": { "type": "string", "description": "Start where this text appears (after offset)." }
                }
            }),
        ));
        if agent.settings.web_access {
            specs.push(ToolSpec {
                name: WEB_SEARCH.into(),
                description:
                    "Search the web (DuckDuckGo/Wikipedia). Returns titles, URLs and snippets."
                        .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "max_results": { "type": "integer", "minimum": 1, "maximum": 20 }
                    },
                    "required": ["query"]
                }),
            });
            specs.push(ToolSpec {
                name: WEB_FETCH.into(),
                description: "Download a web page and return its main content as Markdown. Use offset to read further in long pages.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string" },
                        "offset": { "type": "integer", "minimum": 0 }
                    },
                    "required": ["url"]
                }),
            });
        }
        specs.push(spec(
            ASK_USER,
            "Ask the user something and wait for the answer: a question you need answered before going on, a choice between options, or permission for something sensitive. The user sees a highlighted card in the chat and answers there. Use it instead of guessing; don't use it for things you can find out yourself. For a question, give up to three concrete options (each with a title and a line saying what it means, the one you recommend first); the card always adds an \"Other\" field for an answer of their own.",
            json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "The question itself (for permission: what you want to do and why)." },
                    "subtitle": { "type": "string", "description": "Optional line under the question with the context that helps to answer." },
                    "title": { "type": "string", "description": "Optional short heading for a permission card." },
                    "kind": { "type": "string", "enum": ["question", "permission"], "description": "\"permission\" shows Accept / Reject buttons; \"question\" shows the options and a text field." },
                    "options": {
                        "type": "array",
                        "maxItems": 3,
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": { "type": "string", "description": "Short answer." },
                                "description": { "type": "string", "description": "One line: what happens if they pick it." }
                            },
                            "required": ["title"]
                        },
                        "description": "Up to three answers to offer."
                    }
                },
                "required": ["question"]
            }),
        ));
        if group.is_none() {
            specs.push(spec(
                SEND_TO_AGENT,
                "Talk to another agent and get their reply as the result, without a group chat. Ask them for what you need with every detail: they can't see your conversation with the user. The user can open the exchange from the tool card.",
                json!({
                    "type": "object",
                    "properties": {
                        "agent": { "type": "string", "description": "The other agent's name." },
                        "message": { "type": "string", "description": "What you need from them." }
                    },
                    "required": ["agent", "message"]
                }),
            ));
        }
        if group.is_some() {
            specs.push(ToolSpec {
                name: SEND_TO_AGENT.into(),
                description: "Hand work to another agent in this group chat. They will reply in the group after you finish.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "agent": { "type": "string", "description": "The other agent's name." },
                        "message": { "type": "string", "description": "What you need from them." }
                    },
                    "required": ["agent", "message"]
                }),
            });
        }
        specs.push(spec(
            CREATE_AUTOMATION,
            "Create an automation for yourself: a prompt that runs by itself on a schedule or when an email arrives. Use it when the user asks for something recurring or event-driven (or runs /create-automation).",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Short title, e.g. 'Morning briefing'." },
                    "prompt": { "type": "string", "description": "What you should do each time it runs, written as an instruction to yourself." },
                    "trigger": { "type": "string", "enum": ["schedule", "email"] },
                    "cron": { "type": "string", "description": "For schedule: 5-field cron in the user's local time, e.g. '0 9 * * 1-5' for weekdays at 9:00." },
                    "filter": { "type": "string", "description": "For email: only emails matching this text (e.g. 'from:boss@example.com'). Empty means every new email." },
                    "poll_minutes": { "type": "integer", "minimum": 1, "maximum": 1440, "description": "For email: how often to check. Default 5." }
                },
                "required": ["name", "prompt", "trigger"]
            }),
        ));
        if caps.skills {
            specs.push(spec(USE_SKILL, "Load a skill's full instructions by name (see the Skills list in your prompt) before doing a task it covers.", json!({
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"]
            })));
            specs.push(spec(SAVE_SKILL, "Create or update a reusable skill (Markdown instructions) so you or other agents can follow it next time. Use when the user teaches you a procedure worth keeping.", json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Short kebab-case name, e.g. 'weekly-report'." },
                    "description": { "type": "string", "description": "When to use this skill, in one or two sentences." },
                    "body": { "type": "string", "description": "Step-by-step Markdown instructions." }
                },
                "required": ["name", "description", "body"]
            })));
        }
        if caps.computer != ComputerBackend::None {
            let place = match caps.computer {
                ComputerBackend::Host => "on the user's computer, in your workspace folder",
                ComputerBackend::Docker => "in your Linux container (workspace at /workspace)",
                ComputerBackend::Wsl => "in Windows Subsystem for Linux",
                _ => "in your Linux sandbox VM",
            };
            specs.push(spec(
                RUN_COMMAND,
                &format!("Run a shell command {place}. Returns output and exit code."),
                json!({
                    "type": "object",
                    "properties": {
                        "command": { "type": "string" },
                        "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 1800 }
                    },
                    "required": ["command"]
                }),
            ));
            specs.push(spec(READ_FILE, "Read a text file from your workspace.", json!({
                "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"]
            })));
            specs.push(spec(
                WRITE_FILE,
                "Create or overwrite a text file in your workspace.",
                json!({
                    "type": "object",
                    "properties": { "path": { "type": "string" }, "content": { "type": "string" } },
                    "required": ["path", "content"]
                }),
            ));
            specs.push(spec(
                LIST_FILES,
                "List a folder in your workspace (empty path = workspace root).",
                json!({
                    "type": "object", "properties": { "path": { "type": "string" } }
                }),
            ));
            specs.push(spec(
                SHARE_FILE,
                "Send a file from your workspace to the chat so the user can open or save it (reports, images, spreadsheets…). Files the user shares appear in your workspace under files/.",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "caption": { "type": "string", "description": "Optional short message shown with the file." }
                    },
                    "required": ["path"]
                }),
            ));
        }
        specs.push(spec(
            CREATE_ARTIFACT,
            "Show the user something you made as an artifact: a side panel opens next to the chat and the file is kept in your Files. Use it for substantial, standalone content they will keep, edit or reuse (a page, a diagram, a document, a spreadsheet, a deck), not for short answers. \
             Types and what `content` must be: html (a complete page with inline CSS and JS; no network except cdnjs, jsDelivr and unpkg scripts), svg (an <svg> image), markdown (a formatted text), mermaid (diagram source: flowchart, sequence, gantt…), code (source code; set `language`), text, json, csv, \
             xlsx (JSON {\"sheets\":[{\"name\":\"Sales\",\"rows\":[[\"Item\",\"Qty\"],[\"Pen\",3],[\"Total\",\"=SUM(B2:B2)\"]]}]}; strings starting with = are formulas; the first row is the header), \
             docx and pdf (Markdown: # headings, **bold**, lists, | tables |, ``` code), pptx (Markdown, slides separated by a line of ---: # title, - bullets, Notes: speaker notes). \
             To change an artifact you made, call it again with its `artifact_id` and the COMPLETE new content: it becomes a new version.",
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short name shown on the card and used for the file name." },
                    "type": { "type": "string", "enum": crate::artifacts::KINDS, "description": "Required for a new artifact." },
                    "content": { "type": "string", "description": "The complete content, in the format of the type." },
                    "language": { "type": "string", "description": "For type code: python, javascript, rust…" },
                    "artifact_id": { "type": "string", "description": "Update this artifact (new version) instead of creating one." },
                    "canvas": { "type": "boolean", "description": "Make it a canvas the user can edit in the side panel (use it when they ran /canvas or want to write or build something together with you)." }
                },
                "required": ["content"]
            }),
        ));
        specs.push(spec(
            READ_ARTIFACT,
            "Read the latest text of an artifact or canvas you made, including anything the user edited by hand. Call it before changing a canvas.",
            json!({
                "type": "object",
                "properties": { "artifact_id": { "type": "string" } },
                "required": ["artifact_id"]
            }),
        ));
        if caps.dashboard {
            specs.push(spec(
                READ_DASHBOARD,
                "Read the user's dashboard (the home screen page you were given) and how it receives live data. Call it before changing it.",
                json!({ "type": "object", "properties": {} }),
            ));
            specs.push(spec(
                UPDATE_DASHBOARD,
                "Replace the user's dashboard with a new complete HTML page. Read it first with read_dashboard and keep what the user liked. Pass the full page.",
                json!({
                    "type": "object",
                    "properties": { "html": { "type": "string", "description": "The complete HTML document." } },
                    "required": ["html"]
                }),
            ));
            specs.push(spec(
                UPDATE_DASHBOARD_DATA,
                "Save data for the dashboard that OpenCue does not have by itself: numbers and lists you extracted from the user's connected apps (email, calendar, CRM, Notion, GitHub, brain, meetings…), the web or files. It reaches the page as data.custom[key] on every refresh. Save the summary the page shows, not raw dumps. Pass a null value to remove a key.",
                json!({
                    "type": "object",
                    "properties": {
                        "key": { "type": "string", "description": "Short id, e.g. inbox, pipeline, calendar_today" },
                        "title": { "type": "string", "description": "What it is, for people reading the data" },
                        "source": { "type": "string", "description": "Where it came from, e.g. Gmail, Notion" },
                        "value": { "description": "Any JSON: a number, a list of rows, an object" }
                    },
                    "required": ["key", "value"]
                }),
            ));
        }
        if caps.brain {
            specs.push(spec(
                BRAIN_SAVE,
                "Save an insight to the user's brain (their second brain): decisions, conclusions, takeaways, how something works, what was learned. One note per topic: saving the same title again updates it. Save insights, never raw data or long dumps. Your memory and profile are copied there by OpenCue, don't save those.",
                json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "content": { "type": "string", "description": "Short Markdown" },
                        "description": { "type": "string", "description": "One sentence on what the note is about (shown in the folder index)" },
                        "scope": { "type": "string", "enum": ["agent", "group", "shared"], "description": "Your folder (default), this group's, or the one shared by every agent" }
                    },
                    "required": ["title", "content"]
                }),
            ));
            specs.push(spec(
                BRAIN_READ,
                "Read from the user's brain. Without a path: your folders and the notes in each, one line each. With a path (relative to the vault, e.g. projects/x/notes.md or a folder for its index): that note. Read the index first and open only what the task needs.",
                json!({
                    "type": "object",
                    "properties": { "path": { "type": "string" } }
                }),
            ));
        }
        if caps.browser {
            specs.push(spec(
                BROWSER_OPEN,
                "Open a web page in your browser pane (the user watches it). Use it for sites that need real browsing: logins, forms, dashboards, pages built with JavaScript. For plain reading prefer web_fetch. The user may be asked to approve a new site.",
                json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string" },
                        "new_tab": { "type": "boolean", "description": "Open it in a new tab instead of the current one" }
                    },
                    "required": ["url"]
                }),
            ));
            specs.push(spec(
                BROWSER_SNAPSHOT,
                "Look at the page in your browser: address, title, the start of its text (code editors and frames included) and a numbered list of what you can click or type into. Call it after anything that changes the page.",
                json!({
                    "type": "object",
                    "properties": {
                        "elements_from": { "type": "integer", "minimum": 0, "description": "On pages with many elements: list from this number on." }
                    }
                }),
            ));
            specs.push(spec(
                BROWSER_READ,
                "Read the page's whole text in parts, editors, notebook cells and frames included. Pass offset to go on, or find to jump to a word or phrase.",
                json!({
                    "type": "object",
                    "properties": {
                        "offset": { "type": "integer", "minimum": 0 },
                        "find": { "type": "string", "description": "Start where this text appears (after offset)." },
                        "limit": { "type": "integer", "minimum": 500, "maximum": 12000 }
                    }
                }),
            ));
            specs.push(spec(
                BROWSER_CLICK,
                "Click an element from the last snapshot by its number. Only when it has no number (a drawing, a map), click a point: x and y in pixels from the top left of the page on screen.",
                json!({
                    "type": "object",
                    "properties": {
                        "index": { "type": "integer", "minimum": 0 },
                        "x": { "type": "number" },
                        "y": { "type": "number" },
                        "double": { "type": "boolean" }
                    }
                }),
            ));
            specs.push(spec(
                BROWSER_TYPE,
                "Write in a field, a code editor or a list of choices from the last snapshot by its number. It replaces what is there unless append is true; submit presses Enter afterwards. Fields marked private (passwords, codes, cards) are refused: use browser_credentials.",
                json!({
                    "type": "object",
                    "properties": {
                        "index": { "type": "integer", "minimum": 0 },
                        "text": { "type": "string" },
                        "append": { "type": "boolean" },
                        "submit": { "type": "boolean" }
                    },
                    "required": ["index", "text"]
                }),
            ));
            specs.push(spec(
                BROWSER_CREDENTIALS,
                "Have the user sign in, or give any private detail a page asks for (user name, password, code, card). They get a secure form in the chat and what they write goes straight into the page: you never see it. Pass the numbers of those fields from the last snapshot; afterwards press the page's own button. Never ask for these details in the chat.",
                json!({
                    "type": "object",
                    "properties": {
                        "fields": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "minItems": 1, "maxItems": 8, "description": "The numbers of the fields, like the email and the password." },
                        "reason": { "type": "string", "description": "In a few words, what signing in is for." }
                    },
                    "required": ["fields"]
                }),
            ));
            specs.push(spec(
                BROWSER_UPLOAD,
                "Give files to the page: to its file field, or to the button or area that asks for them, by its number. Take them from this chat (their name) or from your workspace (their path). The user may be asked to approve it.",
                json!({
                    "type": "object",
                    "properties": {
                        "files": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 10 },
                        "index": { "type": "integer", "minimum": 0, "description": "Leave it out when the page has a single place for files." }
                    },
                    "required": ["files"]
                }),
            ));
            specs.push(spec(
                BROWSER_PRESS,
                "Press a key or a combination, like Enter, Escape, Tab, ArrowDown, Shift+Enter (runs a notebook cell) or Control+a. It goes to what has the focus, or to an element by its number.",
                json!({
                    "type": "object",
                    "properties": {
                        "key": { "type": "string" },
                        "index": { "type": "integer", "minimum": 0 },
                        "times": { "type": "integer", "minimum": 1, "maximum": 50 }
                    },
                    "required": ["key"]
                }),
            ));
            specs.push(spec(
                BROWSER_SCROLL,
                "Scroll the page, or the list or panel an element is in. Some pages load more as you scroll.",
                json!({
                    "type": "object",
                    "properties": {
                        "direction": { "type": "string", "enum": ["down", "up"] },
                        "pages": { "type": "number", "description": "How many screens. Default 1." },
                        "to": { "type": "string", "enum": ["top", "bottom"] },
                        "index": { "type": "integer", "minimum": 0, "description": "Scroll what this element is in; alone, bring the element into view." }
                    }
                }),
            ));
            specs.push(spec(
                BROWSER_WAIT,
                "Wait until a text appears on the page (or goes away, with gone), or just some seconds. For pages that take time: a job, a loading message.",
                json!({
                    "type": "object",
                    "properties": {
                        "text": { "type": "string" },
                        "gone": { "type": "boolean" },
                        "seconds": { "type": "number", "minimum": 0, "maximum": 60, "description": "At most this long. Default 20 for a text." }
                    }
                }),
            ));
            specs.push(spec(
                BROWSER_TABS,
                "List your open tabs, or go to or close one by its number.",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "select", "close"] },
                        "tab": { "type": "integer" }
                    }
                }),
            ));
            specs.push(spec(
                BROWSER_SCREENSHOT,
                "Take a picture of the page as the user sees it. Only if you can see images, and when the text is not enough: charts, maps, layout.",
                json!({ "type": "object", "properties": {} }),
            ));
            specs.push(spec(
                BROWSER_CLOSE,
                "Close the current tab when you are done.",
                json!({ "type": "object", "properties": {} }),
            ));
        }
        if caps.email {
            specs.push(spec(
                READ_EMAILS,
                "List the newest emails in your inbox.",
                json!({
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 30 },
                        "unread_only": { "type": "boolean" }
                    }
                }),
            ));
            specs.push(spec(SEARCH_INBOX, "Search your inbox. Plain words search the full text; prefix with from: or subject: to narrow.", json!({
                "type": "object",
                "properties": { "query": { "type": "string" }, "limit": { "type": "integer", "minimum": 1, "maximum": 30 } },
                "required": ["query"]
            })));
            specs.push(spec(SEND_EMAIL, "Send an email from your address. The user may be asked to approve it first.", json!({
                "type": "object",
                "properties": {
                    "to": { "type": "string", "description": "Comma-separated addresses." },
                    "subject": { "type": "string" },
                    "body": { "type": "string", "description": "Plain text." },
                    "cc": { "type": "string" },
                    "in_reply_to": { "type": "string", "description": "Message-ID of the email you are answering, if any." }
                },
                "required": ["to", "subject", "body"]
            })));
        }
        for t in &mcp {
            specs.push(ToolSpec {
                name: t.qualified_name(),
                description: t
                    .tool
                    .description
                    .as_deref()
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        format!("{} tool from MCP server {}", t.tool.name, t.server_name)
                    }),
                parameters: Value::Object((*t.tool.input_schema).clone()),
            });
        }
        Self {
            specs,
            mcp,
            computer: caps.computer.clone(),
        }
    }

    pub fn empty() -> Self {
        Self {
            specs: vec![],
            mcp: vec![],
            computer: ComputerBackend::None,
        }
    }

    /// With many connected apps their tools alone can be longer than the conversation. Past `max`
    /// tokens the biggest apps are left out of the list: `find_tools` shows how to call their
    /// tools and `use_tool` calls them, with the same permissions as before.
    pub fn defer(&mut self, max: usize) {
        let sizes: std::collections::HashMap<&str, usize> = self
            .specs
            .iter()
            .map(|t| (t.name.as_str(), crate::context::tool_size(t)))
            .collect();
        // (server id, name, its tools, their size), in the order they came.
        let mut apps: Vec<(&str, &str, Vec<String>, usize)> = vec![];
        for t in &self.mcp {
            // Their instructions name the tools one by one.
            if crate::vmpal::is_vmpal_id(&t.server_id) {
                continue;
            }
            let name = t.qualified_name();
            let size = sizes.get(name.as_str()).copied().unwrap_or(0);
            match apps.iter_mut().find(|a| a.0 == t.server_id) {
                Some(a) => {
                    a.2.push(name);
                    a.3 += size;
                }
                None => apps.push((&t.server_id, &t.server_name, vec![name], size)),
            }
        }
        let mut left: usize = apps.iter().map(|a| a.3).sum();
        if left <= max {
            return;
        }
        apps.sort_by_key(|a| std::cmp::Reverse(a.3));
        let mut out: Vec<(String, Vec<String>)> = vec![];
        for (_, app, names, size) in apps {
            if left <= max {
                break;
            }
            left -= size;
            out.push((app.to_string(), names));
        }
        let gone: std::collections::HashSet<&String> = out.iter().flat_map(|a| &a.1).collect();
        self.specs.retain(|t| !gone.contains(&t.name));
        // The names alone usually say enough to know what to look for.
        let room = 3_000 / out.len();
        let list = out
            .iter()
            .map(|(app, names)| {
                let mut s = format!("{app} ({} tools): ", names.len());
                for (i, n) in names.iter().enumerate() {
                    if s.len() + n.len() > room {
                        s.push('…');
                        break;
                    }
                    if i > 0 {
                        s.push_str(", ");
                    }
                    s.push_str(n);
                }
                s
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.specs.push(spec(
            FIND_TOOLS,
            &format!("Look up tools of the user's connected apps that are not in your list, with their parameters. Then call them with `use_tool`. These apps are connected:\n{list}"),
            json!({
                "type": "object",
                "properties": { "query": { "type": "string", "description": "The app, the tool's name or what you want to do, in a few words." } },
                "required": ["query"]
            }),
        ));
        self.specs.push(spec(
            USE_TOOL,
            "Call a tool of a connected app that is not in your list. Look up its parameters with `find_tools` first.",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "The full name, as `find_tools` gives it." },
                    "arguments": { "type": "object", "description": "The tool's own parameters." }
                },
                "required": ["name", "arguments"]
            }),
        ));
    }

    /// The call behind a `use_tool`: from here on it is checked, shown and run as any other.
    pub fn resolve(&self, call: ToolCall) -> ToolCall {
        if call.name != USE_TOOL {
            return call;
        }
        let Some(tool) = arg_str(&call.arguments, "name").and_then(|n| self.mcp_tool(n)) else {
            return call;
        };
        let arguments = match &call.arguments["arguments"] {
            Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
            Value::Null => json!({}),
            v => v.clone(),
        };
        ToolCall {
            id: call.id,
            name: tool.qualified_name(),
            arguments,
        }
    }

    /// `find_tools`: the tools of connected apps that match, with their parameters.
    pub fn find(&self, query: &str) -> String {
        const MOST: usize = 8;
        let words: Vec<String> = query
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() > 1)
            .map(str::to_string)
            .collect();
        let asked = query.trim().to_lowercase();
        let mut found: Vec<(usize, &McpTool)> = self
            .mcp
            .iter()
            .filter_map(|t| {
                let name = t.qualified_name().to_lowercase();
                let about = t.tool.description.as_deref().unwrap_or("").to_lowercase();
                let score = words
                    .iter()
                    .map(|w| {
                        3 * usize::from(name.contains(w.as_str()))
                            + usize::from(about.contains(w.as_str()))
                    })
                    .sum::<usize>()
                    + 100 * usize::from(name == asked);
                (score > 0).then_some((score, t))
            })
            .collect();
        if found.is_empty() {
            return "No connected app has a tool like that. Try other words, or the app's name."
                .into();
        }
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        let more = found.len().saturating_sub(MOST);
        let mut s = found
            .iter()
            .take(MOST)
            .map(|(_, t)| {
                let about: String = t
                    .tool
                    .description
                    .as_deref()
                    .unwrap_or("")
                    .chars()
                    .take(700)
                    .collect();
                format!(
                    "## {}\n{about}\nParameters: {}",
                    t.qualified_name(),
                    Value::Object((*t.tool.input_schema).clone())
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        if more > 0 {
            s.push_str(&format!(
                "\n\n…and {more} more: be more specific to see them."
            ));
        }
        s
    }

    pub fn mcp_tool(&self, name: &str) -> Option<&McpTool> {
        self.mcp.iter().find(|t| t.qualified_name() == name)
    }

    /// What to do with this call under the agent's permission mode: run it, ask first, or refuse.
    /// The reason is what the card (or the refusal) says.
    pub fn check(
        &self,
        call: &ToolCall,
        mode: &crate::models::ApprovalMode,
    ) -> (crate::models::Verdict, String) {
        use crate::models::Verdict;
        let reason = self.approval_reason(call);
        // Anything that runs or writes is blocked in the "nothing executes" mode, even in a sandbox.
        let runs = matches!(call.name.as_str(), RUN_COMMAND | WRITE_FILE) || reason.is_some();
        let critical = match call.name.as_str() {
            FORGET | SEND_EMAIL | CREATE_AUTOMATION => true,
            RUN_COMMAND => {
                crate::models::dangerous_command(arg_str(&call.arguments, "command").unwrap_or(""))
            }
            _ => reason.is_some() && self.mcp_tool(&call.name).is_some(),
        };
        let v = if reason.is_none() && !runs {
            Verdict::Allow
        } else {
            mode.verdict(critical, runs)
        };
        // Ask only has something to ask about when there is a reason.
        let v = if v == Verdict::Ask && reason.is_none() {
            Verdict::Allow
        } else {
            v
        };
        (v, reason.unwrap_or_else(|| "Runs something".into()))
    }

    /// Why this call needs the user's OK in "ask" mode, if it does.
    pub fn approval_reason(&self, call: &ToolCall) -> Option<String> {
        match call.name.as_str() {
            FORGET => return Some("Deletes a saved memory".into()),
            CREATE_AUTOMATION => {
                return Some(format!(
                    "Creates the automation “{}” that will run on its own",
                    arg_str(&call.arguments, "name").unwrap_or("untitled")
                ))
            }
            SEND_EMAIL => {
                return Some(format!(
                    "Sends an email to {}",
                    arg_str(&call.arguments, "to").unwrap_or("someone")
                ))
            }
            RUN_COMMAND if self.computer.touches_host() => {
                return Some("Runs a command on your computer".into())
            }
            WRITE_FILE if self.computer.touches_host() => {
                return Some("Writes a file on your computer".into())
            }
            _ => {}
        }
        let t = self.mcp_tool(&call.name)?;
        t.is_destructive().then(|| {
            format!(
                "{} on {} may change or delete data",
                t.tool.name, t.server_name
            )
        })
    }
}

pub fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn arg_u64(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ApprovalMode, Verdict};

    fn app(server: &str, tools: usize) -> Vec<McpTool> {
        (0..tools)
            .map(|i| {
                let schema = json!({"type":"object","properties":{"text":{"type":"string","description":"x".repeat(300)}}});
                McpTool {
                    server_id: server.to_lowercase(),
                    server_name: server.into(),
                    tool: rmcp::model::Tool::new(
                        format!("tool_{i}"),
                        format!("Does thing {i} with invoices"),
                        std::sync::Arc::new(schema.as_object().unwrap().clone()),
                    ),
                }
            })
            .collect()
    }

    fn toolbox() -> Toolbox {
        let mcp: Vec<McpTool> = app("Big", 60).into_iter().chain(app("Small", 3)).collect();
        let specs = mcp
            .iter()
            .map(|t| {
                spec(
                    &t.qualified_name(),
                    t.tool.description.as_deref().unwrap_or(""),
                    Value::Object((*t.tool.input_schema).clone()),
                )
            })
            .collect();
        Toolbox {
            specs,
            mcp,
            computer: Default::default(),
        }
    }

    #[test]
    fn the_tools_of_big_apps_are_looked_up_when_needed() {
        let mut t = toolbox();
        let all = t.specs.len();
        t.defer(1_000_000);
        assert_eq!(t.specs.len(), all, "there is room for all of them");

        t.defer(2_000);
        let names: Vec<&str> = t.specs.iter().map(|s| s.name.as_str()).collect();
        let small = t.mcp.last().unwrap().qualified_name();
        assert_eq!(names.len(), 5, "{names:?}");
        assert!(names.contains(&small.as_str()) && names.contains(&FIND_TOOLS));
        let find = t.specs.iter().find(|s| s.name == FIND_TOOLS).unwrap();
        assert!(find.description.contains("Big (60 tools)"));

        let big = t.mcp[59].qualified_name();
        let found = t.find(&big);
        assert!(found.starts_with(&format!("## {big}\n")), "{found}");
        assert!(found.contains("Parameters: {"));
        assert!(t.find("invoices").contains("more: be more specific"));
        assert!(t.find("zzz").starts_with("No connected app"));
    }

    #[test]
    fn a_call_through_use_tool_needs_the_same_permission() {
        let t = toolbox();
        let name = t.mcp[0].qualified_name();
        let call = |name: &str, arguments: Value| ToolCall {
            id: "1".into(),
            name: USE_TOOL.into(),
            arguments: json!({"name": name, "arguments": arguments}),
        };
        let direct = ToolCall {
            id: "1".into(),
            name: name.clone(),
            arguments: json!({"text":"hi"}),
        };
        for args in [json!({"text":"hi"}), json!(r#"{"text":"hi"}"#)] {
            let got = t.resolve(call(&name, args));
            assert_eq!((&got.name, &got.arguments), (&name, &direct.arguments));
            for mode in [ApprovalMode::Ask, ApprovalMode::Autonomous] {
                assert_eq!(t.check(&got, &mode), t.check(&direct, &mode));
            }
            assert_eq!(t.check(&got, &ApprovalMode::Ask).0, Verdict::Ask);
        }
        // Only for connected apps: a tool of OpenCue isn't reached this way.
        assert_eq!(t.resolve(call(RUN_COMMAND, json!({}))).name, USE_TOOL);
    }
}
