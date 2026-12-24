import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, ChevronDown, CircleAlert, Crown, Square } from "lucide-react";
import { api } from "../../lib/api";
import { cx, plainText } from "../../lib/format";
import { callsById, planSteps, runLead, workOf, type Work } from "../../lib/runs";
import { useStore } from "../../lib/store";
import type { Agent, Message } from "../../lib/types";
import { AvatarView } from "../AvatarView";
import { describe } from "./ToolCard";

const NO_IDS: string[] = [];

function clock(ms: number) {
  const s = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

type Phase = "planning" | "working" | "waiting" | "done" | "failed" | "stopped";

/**
 * The card a `/plan` run lives in. One agent orchestrates: it writes the checklist and hands the
 * steps out; the card shows who takes part, the checklist ticking itself (with who does each step),
 * what is happening right now, and Approve / Deny rows when someone is waiting on you. Answers stay
 * in the chat as their own messages; **Open run** holds only what happened between them.
 */
export function PlanCard({ threadId, started, task, run, inChat, active }: { threadId: string; started: string; task: string; run: Message[]; inChat: Set<string>; active: boolean }) {
  const { t } = useTranslation();
  const approvals = useStore((s) => s.approvals);
  const questions = useStore((s) => s.questions);
  const agents = useStore((s) => s.agents);
  const workingIds = useStore((s) => s.working[threadId]) ?? NO_IDS;
  const [open, setOpen] = useState(false);
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!active) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [active]);

  const { steps, owner } = useMemo(() => planSteps(run), [run]);
  const calls = useMemo(() => callsById(run), [run]);
  const tools = run.filter((m) => m.role === "tool" && m.tool_name !== "update_plan");
  // Every agent waiting on you, not just the first: parallel agents ask at the same time.
  const waiting = run.filter((m) => m.role === "tool" && m.status === "awaiting_approval" && approvals[m.id]);
  const lastReply = [...run].reverse().find((m) => m.role === "assistant");
  const failed = !active && lastReply?.status === "error";
  const stopped = !active && !failed && (lastReply?.status === "stopped" || run.some((m) => m.status === "stopped"));
  const done = steps.filter((s) => s.status === "done").length;
  const doing = steps.find((s) => s.status === "doing");
  const phase: Phase = waiting.length ? "waiting" : failed ? "failed" : stopped ? "stopped" : !active ? "done" : steps.length === 0 ? "planning" : "working";

  // The orchestrator; before anyone has spoken, whoever started working.
  const leadId = runLead(run, owner) ?? workingIds[0] ?? null;
  const lead = leadId ? agents[leadId] : undefined;
  const byName = useMemo(() => {
    const map: Record<string, Agent> = {};
    for (const a of Object.values(agents)) map[a.name.toLowerCase()] = a;
    return map;
  }, [agents]);

  // Everyone taking part (the lead first, then whoever has a step or spoke), with what they are doing.
  const askers = useMemo(() => new Set(Object.values(questions).map((q) => q.agent_id)), [questions]);
  const team = useMemo(() => {
    const ids: string[] = leadId ? [leadId] : [];
    const add = (id?: string | null) => id && !ids.includes(id) && ids.push(id);
    for (const s of steps) add(s.agent ? byName[s.agent.toLowerCase()]?.id : null);
    for (const m of run) if (m.role !== "event") add(m.agent_id);
    return ids
      .map((id) => agents[id])
      .filter(Boolean)
      .map((a) => {
        const busy = workingIds.includes(a.id);
        const asking = askers.has(a.id) || waiting.some((m) => m.agent_id === a.id);
        return { agent: a, state: busy ? (asking ? "waiting" : "working") : "idle" } as const;
      });
  }, [leadId, steps, run, agents, byName, workingIds, askers, waiting]);
  const busyNames = team.filter((x) => x.state !== "idle").map((x) => x.agent.name);

  // What the agents think and say between tool calls (and teammates' reports); answers are in the chat.
  const log = useMemo(
    () =>
      run.flatMap((m): (Work | { kind: "event"; m: Message })[] =>
        m.role === "event" ? [{ kind: "event", m }] : m.role === "tool" && m.tool_name === "update_plan" ? [] : workOf(m, inChat.has(m.id)),
      ),
    [run, inChat],
  );
  const last = active ? [...log].reverse().find((x): x is Extract<Work, { text: string }> => x.kind === "say" || (x.kind === "think" && x.live)) : undefined;
  const lastNote = last ? { m: last.m, think: last.kind === "think", text: last.kind === "think" ? plainText(last.text.slice(-400)).slice(-160) : plainText(last.text) } : undefined;

  const startMs = new Date(started).getTime();
  const lastMs = run.length ? new Date(run[run.length - 1].created_at).getTime() : startMs;
  const elapsed = (active ? now : lastMs) - startMs;
  const pct = steps.length ? (done / steps.length) * 100 : phase === "done" ? 100 : 0;
  const action = (m: Message) => describe(m.tool_name ?? "tool", calls[m.tool_call_id ?? ""]?.arguments, t).title.toLowerCase();

  let status: string;
  if (phase === "waiting") status = t("plan.needsApproval", { action: action(waiting[0]) });
  else if (phase === "failed") status = t("plan.failed");
  else if (phase === "stopped") status = t("plan.stopped");
  else if (phase === "done") status = steps.length || tools.length ? t("plan.done", { n: steps.length || tools.length }) : t("plan.doneNoSteps");
  else if (phase === "planning") status = lead ? t("plan.planningBy", { name: lead.name }) : t("plan.planning");
  else if (busyNames.length > 1) status = t("plan.agentsWorking", { names: busyNames.join(", ") });
  else status = doing?.step ?? t("plan.working");
  const title = task || t("plan.untitled");
  const live = phase === "planning" || phase === "working";

  return (
    <div className="plan-card animate-pop w-full max-w-[560px]" data-phase={phase} data-plan-card>
      {/* Header: the task, how long it has taken, and a progress line that fills as steps tick. */}
      <div className="flex items-center gap-3 px-4 pt-4">
        <span className="relative flex size-9 shrink-0 items-center justify-center ">
          {lead ? <AvatarView avatar={lead.avatar} name={lead.name} size={36} mood={phase === "waiting" ? "waiting" : live ? "working" : undefined} /> : <span className="size-3 rounded-full bg-accent" />}
        </span>
        <div className="min-w-0 flex-1">
          <div className="truncate text-read font-bold tracking-[-0.01em]" title={title}>{title}</div>
          <div key={status} className={cx("animate-fade truncate text-note", phase === "waiting" ? "font-semibold text-ink" : phase === "failed" ? "text-danger" : "text-muted")}>
            {status}
          </div>
        </div>
        <div className="shrink-0 text-right">
          <div className="font-mono text-note text-muted tabular-nums">{clock(elapsed)}</div>
          {steps.length > 0 && <div className="text-micro text-faint tabular-nums">{t("plan.progress", { done, total: steps.length })}</div>}
        </div>
      </div>
      <div className="mx-4 mt-3 h-[5px] overflow-hidden rounded-full bg-hover" role="progressbar" aria-valuemin={0} aria-valuemax={steps.length || 1} aria-valuenow={done}>
        <div className={cx("plan-bar h-full rounded-full transition-[width] duration-300", live && "is-live", phase === "planning" && "is-planning")} style={{ width: phase === "planning" ? "100%" : `${Math.max(pct, live ? 4 : 0)}%` }} />
      </div>

      {/* Who is on the run; the orchestrator is marked. */}
      {team.length > 0 && (
        <div className="flex flex-wrap gap-1.5 px-4 pt-3" aria-label={t("plan.team")}>
          {team.map(({ agent: a, state }) => (
            <span
              key={a.id}
              title={a.id === leadId ? t("plan.leadHint") : undefined}
              className={cx(
                "inline-flex items-center gap-1.5 rounded-full border py-[3px] pr-2.5 pl-[3px] text-note transition-colors",
                state === "waiting" ? "border-brand bg-brand text-on-brand" : state === "working" ? "border-edge" : "border-line text-muted",
              )}
            >
              <span className="rounded-full">
                <AvatarView avatar={a.avatar} name={a.name} size={22} mood={state === "idle" ? undefined : state} />
              </span>
              {a.name}
              {a.id === leadId && team.length > 1 && (
                <span className="inline-flex items-center gap-0.5 rounded-full bg-ink/[0.06] px-1.5 text-micro font-semibold text-muted">
                  <Crown size={9} /> {t("plan.lead")}
                </span>
              )}
            </span>
          ))}
        </div>
      )}

      {/* The checklist, under the agents: it ticks itself as steps are done. */}
      {steps.length > 0 ? (
        <ol className="mx-4 mt-3 space-y-px rounded-xl bg-[var(--plan-inset)] p-1.5" aria-label={t("plan.checklist")}>
          {steps.map((st, i) => {
            const who = st.agent ? byName[st.agent.toLowerCase()] : undefined;
            const current = st.status === "doing" && live;
            return (
              <li
                key={i}
               
                className={cx("animate-rise flex items-center gap-2.5 rounded-lg px-2 py-[7px] text-ui transition-colors", current && "step-current")}
              >
                <span className="shrink-0">
                  {st.status === "done" ? (
                    <span className="check-pop flex size-[18px] items-center justify-center rounded-[6px] bg-success text-elevated">
                      <Check size={12} strokeWidth={3.5} />
                    </span>
                  ) : current ? (
                    <span className="step-ring block size-[18px] rounded-[6px]" />
                  ) : (
                    <span className="block size-[18px] rounded-[6px] border-[1.5px] border-line-strong" />
                  )}
                </span>
                <span className={cx("min-w-0 flex-1 leading-snug transition-colors", st.status === "done" ? "text-muted line-through decoration-faint/70" : current ? "font-medium text-ink" : "text-ink/85")}>{st.step}</span>
                {who ? (
                  <span className="flex shrink-0 items-center gap-1 text-micro text-muted" title={who.name}>
                    <AvatarView avatar={who.avatar} name={who.name} size={16} />
                    <span className="max-w-[84px] truncate">{who.name}</span>
                  </span>
                ) : st.agent ? (
                  <span className="max-w-[90px] shrink-0 truncate text-micro text-muted">{st.agent}</span>
                ) : null}
              </li>
            );
          })}
        </ol>
      ) : (
        phase === "planning" && (
          <div className="mx-4 mt-3 space-y-2 rounded-xl bg-[var(--plan-inset)] p-3" aria-label={t("plan.planning")}>
            {[78, 62, 70].map((w, i) => (
              <div key={i} className="flex items-center gap-2.5">
                <span className="skeleton size-[18px] rounded-[6px]" />
                <span className="skeleton h-2.5 rounded-full" style={{ width: `${w}%`, animationDelay: `${i * 120}ms` }} />
              </div>
            ))}
          </div>
        )
      )}

      {/* What is happening right now. */}
      {lastNote && (
        <p key={lastNote.m.id} className={cx("animate-fade mx-4 mt-3 line-clamp-2 border-l-2 border-line-strong pl-3 text-ui leading-snug text-muted", lastNote.think && "italic")}>
          {team.length > 1 && lastNote.m.agent_id && agents[lastNote.m.agent_id] && <span className="font-medium text-ink">{agents[lastNote.m.agent_id].name}: </span>}
          {lastNote.text}
        </p>
      )}

      {waiting.length > 0 && (
        <ul className="space-y-1.5 px-4 pt-3">
          {waiting.map((w) => {
            const who = w.agent_id ? agents[w.agent_id] : undefined;
            const ap = approvals[w.id];
            return (
              <li key={w.id} className="animate-rise flex items-center gap-2 rounded-xl bg-brand px-3 py-2 text-ui text-on-brand">
                {who && <AvatarView avatar={who.avatar} name={who.name} size={24} mood="waiting" />}
                <span className="min-w-0 flex-1 truncate">
                  {who && team.length > 1 && <span className="font-medium">{who.name}: </span>}
                  {t("plan.waiting", { action: action(w) })}
                </span>
                <button onClick={() => void api.resolveApproval(ap.id, true)} className="press rounded-full bg-white px-3.5 py-1.5 text-note font-semibold text-[#111]">{t("plan.approve")}</button>
                <button onClick={() => void api.resolveApproval(ap.id, false)} className="press rounded-full border-[1.5px] border-white px-3.5 py-1.5 text-note font-semibold hover:bg-white/15">{t("plan.deny")}</button>
              </li>
            );
          })}
        </ul>
      )}

      {/* Open run: the timeline of tool calls, notes and events (answers are in the chat). */}
      {open && (
        <div className="animate-rise mx-4 mt-3 max-h-80 overflow-y-auto rounded-xl bg-[var(--plan-inset)] px-3 py-2.5 text-note">
          <p className="mb-2 text-micro font-semibold text-faint">{t("plan.activity")}</p>
          {log.length === 0 && <p className="py-1 text-muted">{t("plan.noEvents")}</p>}
          <ul className="relative space-y-2 before:absolute before:top-1 before:bottom-1 before:left-[7.5px] before:w-px before:bg-line">
            {log.map((x, i) => {
              const m = x.m;
              const who = m.agent_id ? agents[m.agent_id] : undefined;
              const call = m.tool_call_id ? calls[m.tool_call_id] : undefined;
              const d = x.kind === "tool" ? describe(m.tool_name ?? call?.name ?? "tool", call?.arguments, t) : null;
              return (
                <li key={`${m.id}-${i}`} className="relative flex items-start gap-2.5">
                  <span className="relative mt-0.5 shrink-0 rounded-full bg-[var(--plan-inset)]">
                    {who ? <AvatarView avatar={who.avatar} name={who.name} size={16} /> : <span className="m-[4px] block size-2 rounded-full bg-faint" />}
                  </span>
                  <span className="selectable min-w-0 flex-1 whitespace-pre-wrap break-words">
                    {d ? (
                      <>
                        <span className={cx("text-ink", m.status === "error" && "text-danger")}>{d.title}</span>
                        {d.detail && <span className="ml-1.5 text-muted">{d.detail.slice(0, 300)}</span>}
                      </>
                    ) : x.kind === "think" ? (
                      <Reasoning text={x.text} live={x.live} />
                    ) : x.kind === "say" ? (
                      <span className="text-ink/90">{plainText(x.text).slice(0, 600)}</span>
                    ) : (
                      <span className="text-muted italic">{m.content.slice(0, 300)}</span>
                    )}
                  </span>
                  <span className="shrink-0 text-micro text-faint tabular-nums">{new Date(m.created_at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" })}</span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
      <div className="flex items-center gap-2.5 px-4 pt-3 pb-3.5">
        {active ? (
          <button onClick={() => void api.stopThread(threadId)} className="inline-flex items-center gap-1.5 rounded-full border-[1.5px] border-edge bg-[var(--plan-bg)] px-3.5 py-1.5 text-ui transition-colors hover:bg-hover">
            <Square size={10} fill="currentColor" /> {t("chat.stop")}
          </button>
        ) : failed ? (
          <span className="inline-flex items-center gap-1.5 text-ui text-danger">
            <CircleAlert size={14} /> {t("plan.failedHint")}
          </span>
        ) : phase === "done" ? (
          <span className="inline-flex items-center gap-1.5 text-note text-success">
            <Check size={14} strokeWidth={2.6} /> {t("plan.completedIn", { time: clock(elapsed) })}
          </span>
        ) : null}
        <button onClick={() => setOpen((v) => !v)} aria-expanded={open} className="ml-auto inline-flex items-center gap-1 rounded-full px-2 py-1 text-ui text-muted transition-colors hover:bg-hover hover:text-ink">
          {t("plan.openRun")}
          {log.length > 0 && <span className="rounded-full bg-hover px-1.5 text-micro tabular-nums">{log.length}</span>}
          <ChevronDown size={14} className={cx("transition-transform duration-200", open && "rotate-180")} />
        </button>
      </div>
    </div>
  );
}

/** An agent's reasoning in the timeline: two lines that unfold. */
function Reasoning({ text, live }: { text: string; live: boolean }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button onClick={() => setOpen((v) => !v)} aria-expanded={open} className="inline-flex items-center gap-1 text-muted hover:text-ink">
        {live ? t("chat.thinking") : t("chat.thought")}
        <ChevronDown size={12} className={cx("transition-transform", open && "rotate-180")} />
      </button>
      <span className={cx("block text-muted", !open && "line-clamp-2")}>{text}</span>
    </>
  );
}
