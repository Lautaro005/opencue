import { plainText, splitThink } from "./format";
import type { Message, ToolCall } from "./types";

/**
 * How the messages of a thread are laid out. What an agent does before it answers (reasoning, what
 * it says between tools, the tools) is one folded list above the answer; when it works through a
 * plan, all of that lives in the plan card (Open run) instead, and only the answers are in the chat.
 */

export interface Step {
  step: string;
  status: "pending" | "doing" | "done";
  /** Who does it, by name (the orchestrator hands steps out in a group). */
  agent?: string;
}

/** Something that happened on the way to an answer. */
export type Work = { kind: "think" | "say"; m: Message; text: string; live: boolean } | { kind: "tool"; m: Message };

export type Row =
  | { kind: "user"; m: Message }
  | { kind: "event"; m: Message }
  | { kind: "plan"; key: string; start: Message; task: string; run: Message[]; inChat: Set<string>; active: boolean; mids: string[] }
  | { kind: "work"; key: string; agentId: string | null; items: Work[]; live: boolean; plan: { done: number; total: number } | null; mids: string[] }
  /** What an agent says to the user: text, files, an error, or that it is typing. */
  | { kind: "answer"; m: Message; text: string; inPlan: boolean }
  /** A tool with something to show or decide on its own (an approval, an artifact in the making). */
  | { kind: "tool"; m: Message; inPlan: boolean };

export interface Now {
  working: string[];
  approvals: Record<string, unknown>;
  toolProgress: Record<string, unknown>;
}

/** The steps of the latest `update_plan` call, and whose list it is (the orchestrator's). */
export function planSteps(messages: Message[]): { steps: Step[]; owner: string | null; first: Step[] } {
  let steps: Step[] = [];
  let first: Step[] = [];
  // Only one agent keeps the checklist: the first one to write it.
  let owner: string | null | undefined;
  for (const m of messages) {
    for (const c of m.tool_calls ?? []) {
      if (c.name !== "update_plan") continue;
      if (owner === undefined) owner = m.agent_id;
      else if (m.agent_id !== owner) continue;
      const raw = (c.arguments as { steps?: unknown } | null)?.steps;
      if (!Array.isArray(raw)) continue;
      steps = raw
        .map((x) => (x ?? {}) as { step?: unknown; status?: unknown; agent?: unknown })
        .filter((x) => typeof x.step === "string" && x.step.trim())
        .map((x) => ({
          step: String(x.step),
          status: x.status === "done" ? "done" : x.status === "doing" ? "doing" : "pending",
          agent: typeof x.agent === "string" && x.agent.trim() ? x.agent.trim().replace(/^@/, "") : undefined,
        }));
      if (!first.length) first = steps;
    }
  }
  return { steps, owner: owner ?? null, first };
}

const isPlanCommand = (m: Message) => m.role === "user" && /^\/plan(\s|$)/i.test(m.content.trimStart());
/** Automations and incoming mail wake an agent up like a message from the user does. */
const isTrigger = (m: Message) => m.role === "event" && /^Automation “|received an email/i.test(m.content);
/** `joined`: written while the agents worked, and read without starting over. */
const isStart = (m: Message) => (m.role === "user" && m.status !== "queued" && m.status !== "joined") || isTrigger(m);

/** The orchestrator of a run: whoever keeps the checklist, or the first agent to speak. */
export function runLead(run: Message[], owner: string | null): string | null {
  return owner ?? run.find((m) => m.agent_id && m.role !== "event")?.agent_id ?? null;
}

/** For each message the user wrote during a run, what the agent said right after reading it: that
 *  is an answer even when it kept working in the same breath. */
function repliesToUser(run: Message[], lead: string | null): Set<string> {
  const ids = new Set<string>();
  let owed = false;
  for (const m of run) {
    if (m.role === "user") owed = m.status === "joined";
    else if (owed && m.role === "assistant" && m.status !== "streaming" && (!lead || m.agent_id === lead) && splitThink(m.content).text.trim()) {
      ids.add(m.id);
      owed = false;
    }
  }
  return ids;
}

/**
 * The messages of a plan run that the chat shows as their own bubbles: finished answers, except a
 * teammate's `DONE:` / `BLOCKED:` report to the lead, which the checklist already shows. Nothing
 * appears here first and moves to the card later, so text still being written stays in the card
 * unless every step is done and it can only be the final answer.
 */
export function planAnswers(run: Message[]): Set<string> {
  const { steps, owner } = planSteps(run);
  const lead = runLead(run, owner);
  const finished = steps.length > 0 && steps.every((s) => s.status === "done");
  const ids = repliesToUser(run, lead);
  for (const m of run) {
    if (m.role !== "assistant" || m.tool_calls?.length) continue;
    const text = splitThink(m.content).text;
    if (m.status === "streaming" && !(finished && m.agent_id === lead && text.trim())) continue;
    if (!text.trim() && !m.attachments?.length && m.status !== "error") continue;
    // The lead's name may have spaces ("@IA Research DONE: ...").
    const report = m.agent_id !== lead && (/^\s*(@[^\s:]+[\s,:]+)?(DONE|BLOCKED)\b/i.test(text) || /^\s*@[^\n]{1,60}?[\s,:]+(DONE|BLOCKED)\b/.test(text));
    if (!report) ids.add(m.id);
  }
  return ids;
}

/** What a message did on the way: its reasoning and, unless the chat shows it, what it says. */
export function workOf(m: Message, textInChat: boolean): Work[] {
  if (m.role === "tool") return [{ kind: "tool", m }];
  if (m.role !== "assistant") return [];
  const { think, text, thinking } = splitThink(m.content);
  const live = m.status === "streaming";
  const out: Work[] = [];
  if (think) out.push({ kind: "think", m, text: think, live: live && thinking });
  if (text.trim() && !textInChat && m.status !== "error") out.push({ kind: "say", m, text: text.trim(), live });
  return out;
}

export function callsById(messages: Message[]): Record<string, ToolCall> {
  const map: Record<string, ToolCall> = {};
  for (const m of messages) {
    for (const c of m.tool_calls ?? []) {
      // A tool of a connected app that was looked up: what matters is the call inside.
      const inner = c.name === "use_tool" ? (c.arguments as { name?: string; arguments?: unknown }) : null;
      map[c.id] = inner?.name ? { ...c, name: inner.name, arguments: (inner.arguments ?? {}) as ToolCall["arguments"] } : c;
    }
  }
  return map;
}

const words = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();

/** Lay a thread out, oldest first. Queued messages go last. */
export function layout(all: Message[], now: Now): Row[] {
  const messages = all.some((m) => m.status === "queued") ? [...all.filter((m) => m.status !== "queued"), ...all.filter((m) => m.status === "queued")] : all;
  const runs: { start: Message | null; body: Message[] }[] = [{ start: null, body: [] }];
  const queued: Message[] = [];
  for (const m of messages) {
    if (m.status === "queued" && m.role === "user") queued.push(m);
    else if (isStart(m)) runs.push({ start: m, body: [] });
    else runs[runs.length - 1].body.push(m);
  }
  const rows: Row[] = [];
  // Steps of the last plan of the thread, while it has any left: going on with them in a later
  // message is not another plan.
  let open = new Set<string>();
  runs.forEach(({ start, body }, i) => {
    const active = i === runs.length - 1 && now.working.length > 0;
    if (start) rows.push(start.role === "user" ? { kind: "user", m: start } : { kind: "event", m: start });
    const { steps, first } = planSteps(body);
    const known = first.filter((s) => open.has(words(s.step))).length;
    const planned = !!start && (isPlanCommand(start) || (first.length > 0 && known * 2 < first.length));
    if (planned) rows.push(...planRows(start, body, active));
    else rows.push(...plainRows(body, active, now, steps.length ? { done: steps.filter((s) => s.status === "done").length, total: steps.length } : null));
    if (first.length) open = new Set(steps.some((s) => s.status !== "done") ? steps.map((s) => words(s.step)) : []);
  });
  for (const m of queued) rows.push({ kind: "user", m });
  return rows;
}

function planRows(start: Message, run: Message[], active: boolean): Row[] {
  const inChat = planAnswers(run);
  const first = start.content.trimStart().replace(/^\/plan\s*/i, "").split("\n").find((l) => l.trim() && !l.startsWith(">")) ?? "";
  const task = start.role === "event" ? (start.content.match(/^Automation “(.+?)”/)?.[1] ?? "") : plainText(first).slice(0, 120);
  const rows: Row[] = [{ kind: "plan", key: `plan-${start.id}`, start, task, run, inChat, active, mids: run.filter((m) => m.role !== "user" && m.role !== "event" && !inChat.has(m.id)).map((m) => m.id) }];
  for (const m of run) {
    if (m.role === "user") rows.push({ kind: "user", m });
    else if (m.role === "event") rows.push({ kind: "event", m });
    else if (inChat.has(m.id)) rows.push({ kind: "answer", m, text: splitThink(m.content).text, inPlan: true });
  }
  return rows;
}

type WorkRow = Extract<Row, { kind: "work" }>;

function plainRows(run: Message[], active: boolean, now: Now, plan: { done: number; total: number } | null): Row[] {
  const rows: Row[] = [];
  const replies = repliesToUser(run, null);
  // The list each agent is adding to; its answer closes it.
  const current = new Map<string | null, WorkRow>();
  for (const m of run) {
    if (m.role === "user") rows.push({ kind: "user", m });
    else if (m.role === "event") rows.push({ kind: "event", m });
    else if (m.role === "tool" && ((m.status === "awaiting_approval" && now.approvals[m.id]) || (m.tool_name === "create_artifact" && m.status === "running"))) rows.push({ kind: "tool", m, inPlan: false });
    else {
      const { text } = splitThink(m.content);
      const answers = m.role === "assistant" && !!text.trim() && (!m.tool_calls?.length || replies.has(m.id));
      const work = workOf(m, answers);
      let group = current.get(m.agent_id);
      if (work.length) {
        if (!group) {
          group = { kind: "work", key: `work-${m.id}`, agentId: m.agent_id, items: [], live: false, plan: null, mids: [] };
          current.set(m.agent_id, group);
          rows.push(group);
        }
        group.items.push(...work);
        if (m.tool_calls?.some((c) => c.name === "update_plan") || m.tool_name === "update_plan") group.plan = plan;
      }
      if (m.role !== "assistant") {
        group?.mids.push(m.id);
        continue;
      }
      const typing = m.status === "streaming" && !m.content && !group;
      if (answers || m.status === "error" || m.attachments?.length || typing || (m.status === "streaming" && now.toolProgress[m.id])) {
        if (answers && group) {
          // The list sits right above the answer, whatever came in between.
          rows.splice(rows.indexOf(group), 1);
          rows.push(group);
        }
        rows.push({ kind: "answer", m, text: answers ? text : "", inPlan: false });
        if (answers || m.status === "error") current.delete(m.agent_id);
      } else group?.mids.push(m.id);
    }
  }
  if (active) for (const [agent, group] of current) group.live = !!agent && now.working.includes(agent);
  return rows;
}
