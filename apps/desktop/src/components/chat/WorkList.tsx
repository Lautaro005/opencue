import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Brain, ChevronRight } from "lucide-react";
import { cx, plainText } from "../../lib/format";
import type { Work } from "../../lib/runs";
import type { ToolCall } from "../../lib/types";
import { Spinner } from "../ui";
import { Markdown } from "./Markdown";
import { describe, ToolCard } from "./ToolCard";

/**
 * Everything an agent did on the way to its answer, in one folded line above it: its reasoning,
 * what it said between tools, the tools and the changes to its plan. While it works, the line says
 * what is happening right now.
 */
export function WorkList({ items, calls, live, plan, agentName, isGroup }: { items: Work[]; calls: Record<string, ToolCall>; live: boolean; plan: { done: number; total: number } | null; agentName: string; isGroup: boolean }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const tools = items.filter((x) => x.kind === "tool");
  const failed = tools.filter((x) => x.m.status === "error" || x.m.status === "denied").length;
  const last = items[items.length - 1];

  let label: string;
  let detail = "";
  if (live) {
    if (last?.kind === "tool" && last.m.status === "running") {
      const d = describe(last.m.tool_name ?? "tool", calls[last.m.tool_call_id ?? ""]?.arguments, t);
      label = d.title;
      detail = d.detail;
    } else if (last?.kind === "say") label = plainText(last.text);
    else label = t("chat.thinking");
  } else if (!tools.length) label = t("chat.thought");
  else label = t("chat.work", { count: tools.length });

  return (
    <div className="flex min-w-0 max-w-full flex-col items-start">
      <button onClick={() => setOpen((v) => !v)} aria-expanded={open} data-work-list className="inline-flex max-w-full items-center gap-1.5 text-note text-faint transition-colors hover:text-muted">
        {live && <Spinner size={11} />}
        <span className="max-w-[420px] truncate">{label}</span>
        {detail && <span className="max-w-[240px] min-w-0 truncate opacity-80">{detail}</span>}
        {live && tools.length > 1 && <span className="shrink-0 tabular-nums">· {tools.length}</span>}
        {plan && <span className="shrink-0 tabular-nums">· {t("chat.workPlan", plan)}</span>}
        {failed > 0 && <span className="shrink-0 text-danger">· {t("chat.workFailed", { count: failed })}</span>}
        <ChevronRight size={12} className={cx("shrink-0 transition-transform", open && "rotate-90")} />
      </button>
      {open && (
        <div className="animate-fade mt-1.5 mb-1.5 w-full max-w-[560px] space-y-1.5 border-l-2 border-line pl-3">
          {items.map((x, i) =>
            x.kind === "tool" ? (
              <ToolCard key={x.m.id} message={x.m} call={x.m.tool_call_id ? calls[x.m.tool_call_id] : undefined} agentName={agentName} agentId={x.m.agent_id} isGroup={isGroup} listed />
            ) : x.kind === "think" ? (
              <div key={`${x.m.id}-${i}`} className="flex items-start gap-1.5 text-note text-muted">
                <Brain size={13} className="mt-[3px] shrink-0 text-faint" aria-label={t("chat.thought")} />
                <div className="selectable max-h-72 min-w-0 overflow-y-auto leading-relaxed break-words whitespace-pre-wrap">{x.text}</div>
              </div>
            ) : (
              <div key={`${x.m.id}-${i}`} className="selectable min-w-0 text-note leading-relaxed break-words text-ink/90">
                <Markdown text={x.text} />
              </div>
            ),
          )}
        </div>
      )}
    </div>
  );
}
