import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, CircleHelp, Eye, EyeOff, KeyRound, Lock, Pencil, Send, ShieldAlert, TriangleAlert, X } from "lucide-react";
import { AvatarView } from "../AvatarView";
import { useStore } from "../../lib/store";
import { api } from "../../lib/api";
import { cx, plainText } from "../../lib/format";
import type { Question } from "../../lib/types";

type Option = { title: string; description: string };

/**
 * What an agent shows when it is waiting for the user. A permission is a yellow, animated frame with
 * Accept / Reject. A question is a card: the question, a line under it, up to three answers (a title
 * and what choosing it means) and an "Other" field to write your own.
 */
export function AskCard({
  title,
  body,
  permission,
  options = [],
  onAccept,
  onReject,
  onAnswer,
}: {
  title: string;
  body: string;
  permission: boolean;
  options?: Option[];
  onAccept?: () => void;
  onReject?: () => void;
  onAnswer?: (text: string) => void;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState("");
  const [other, setOther] = useState(options.length === 0);
  const submit = (v: string) => {
    const a = v.trim();
    if (a) onAnswer?.(a);
  };
  if (permission) {
    return (
      <div role="alertdialog" aria-label={title} className="ask-card animate-pop w-full max-w-[520px] px-5 py-4 text-ui">
        <div className="flex items-center gap-2 text-read font-bold">
          <ShieldAlert size={18} className="shrink-0" />
          <span className="min-w-0">{title}</span>
        </div>
        <p className="selectable mt-1.5 whitespace-pre-wrap break-words leading-relaxed">{body}</p>
        <div className="mt-3 flex gap-2">
          <button onClick={onAccept} className="inline-flex items-center gap-1 rounded-full press bg-white px-4 py-2 text-ui font-semibold text-[#111]">
            <Check size={14} /> {t("ask.accept")}
          </button>
          <button onClick={onReject} className="inline-flex items-center gap-1 press rounded-full border-[1.5px] border-white px-4 py-2 text-ui font-semibold hover:bg-white/15">
            <X size={14} /> {t("ask.reject")}
          </button>
        </div>
      </div>
    );
  }
  return (
    <div role="alertdialog" aria-label={title} className="ask-card animate-pop w-full max-w-[560px] px-5 py-4.5 text-ui">
      <div className="flex items-start gap-2.5">
        <CircleHelp size={18} className="mt-0.5 shrink-0" />
        <div className="min-w-0">
          <p className="selectable text-lead leading-snug font-bold tracking-[-0.01em]">{title}</p>
          {body && <p className="selectable mt-1 whitespace-pre-wrap break-words text-ui leading-relaxed">{body}</p>}
        </div>
      </div>
      <div className="mt-3.5 space-y-1.5">
        {options.slice(0, 3).map((o, i) => (
          <button key={o.title} onClick={() => submit(o.title)} className="group/opt flex w-full items-start gap-3 press rounded-xl bg-white px-3.5 py-2.5 text-left text-[#111] hover:bg-[#ececea]">
            <span className="mt-px flex size-5 shrink-0 items-center justify-center rounded-full bg-[#111] text-micro font-semibold text-white">{i + 1}</span>
            <span className="min-w-0">
              <span className="block text-ui font-semibold">{o.title}</span>
              {o.description && <span className="mt-0.5 block text-note leading-snug text-[#5a5a58]">{o.description}</span>}
            </span>
          </button>
        ))}
        {other ? (
          <div className="flex items-end gap-2 pt-0.5">
            <textarea
              value={text}
              rows={1}
              autoFocus={options.length > 0}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  submit(text);
                }
              }}
              placeholder={t("ask.other")}
              className="min-h-9 flex-1 resize-none rounded-2xl bg-white px-3.5 py-2 text-ui text-[#111] outline-none placeholder:text-[#5a5a58]"
            />
            <button onClick={() => submit(text)} disabled={!text.trim()} className="inline-flex h-9 items-center gap-1 press rounded-full bg-[#111] px-4 text-ui font-semibold text-white disabled:opacity-50">
              <Send size={14} /> {t("ask.send")}
            </button>
          </div>
        ) : (
          <button onClick={() => setOther(true)} className="flex w-full items-center gap-3 rounded-xl border-[1.5px] border-dashed border-white px-3.5 py-2.5 text-left text-ui hover:bg-white/15">
            <Pencil size={14} className="shrink-0" /> {t("ask.other")}
          </button>
        )}
      </div>
    </div>
  );
}

/**
 * What a page wants to know about the user (a name, a password, a code). It goes from here to the
 * page: the agent only learns that it was filled in. The fields and the site come from the page
 * itself, so an agent can't ask for one thing and show another.
 */
function CredentialsCard({ q, name }: { q: Question; name: string }) {
  const { t } = useTranslation();
  const showToast = useStore((s) => s.showToast);
  const fields = q.fields ?? [];
  const [values, setValues] = useState<string[]>(() => fields.map(() => ""));
  const [shown, setShown] = useState<Record<number, boolean>>({});
  const [sending, setSending] = useState(false);
  const site = q.site ?? "";
  const ready = values.every(Boolean) && !sending;
  const submit = async () => {
    if (!ready) return;
    setSending(true);
    try {
      await api.submitCredentials(q.id, values);
      setValues(fields.map(() => ""));
    } catch (e) {
      showToast(String(e));
    }
    setSending(false);
  };
  return (
    <form
      role="alertdialog"
      aria-label={t("ask.credentialsTitle", { site })}
      autoComplete="off"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
      className="ask-card animate-pop w-full max-w-[520px] px-5 py-4.5 text-ui"
    >
      <div className="flex items-start gap-2.5">
        <KeyRound size={18} className="mt-0.5 shrink-0" />
        <div className="min-w-0">
          <p className="text-lead leading-snug font-bold tracking-[-0.01em] break-words">{t("ask.credentialsTitle", { site })}</p>
          {q.body && <p className="selectable mt-1 break-words text-ui leading-relaxed">{plainText(q.body)}</p>}
        </div>
      </div>
      {site.startsWith("http://") && (
        <p className="mt-3 flex items-start gap-2 rounded-xl border-[1.5px] border-white px-3 py-2 text-note font-medium">
          <TriangleAlert size={15} className="mt-0.5 shrink-0" /> {t("ask.credentialsInsecure")}
        </p>
      )}
      <div className="mt-3.5 space-y-2.5">
        {fields.map((f, i) => (
          <label key={i} className="block">
            <span className="mb-1 block text-note font-semibold">{f.label}</span>
            <span className="relative block">
              <input
                type={f.secret && !shown[i] ? "password" : "text"}
                value={values[i]}
                autoFocus={i === 0}
                autoComplete="off"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
                onChange={(e) => setValues((v) => v.map((x, j) => (j === i ? e.target.value : x)))}
                className={cx("h-10 w-full rounded-xl bg-white px-3.5 text-ui text-[#111] outline-none focus:ring-2 focus:ring-[#111]", f.secret && "pr-11")}
              />
              {f.secret && (
                <button type="button" onClick={() => setShown((s) => ({ ...s, [i]: !s[i] }))} aria-label={t(shown[i] ? "ask.hide" : "ask.show")} className="absolute inset-y-0 right-1 flex w-9 items-center justify-center text-[#5a5a58] hover:text-[#111]">
                  {shown[i] ? <EyeOff size={16} /> : <Eye size={16} />}
                </button>
              )}
            </span>
          </label>
        ))}
      </div>
      <p className="mt-3 flex items-start gap-1.5 text-note leading-snug">
        <Lock size={13} className="mt-[3px] shrink-0" /> {t("ask.credentialsPrivate", { name, site })}
      </p>
      <div className="mt-3 flex gap-2">
        <button type="submit" disabled={!ready} className="inline-flex items-center gap-1 rounded-full press bg-white px-4 py-2 text-ui font-semibold text-[#111] disabled:opacity-60">
          <Check size={14} /> {t("ask.fillIn")}
        </button>
        <button type="button" onClick={() => void api.answerQuestion(q.id, "rejected")} className="inline-flex items-center gap-1 press rounded-full border-[1.5px] border-white px-4 py-2 text-ui font-semibold hover:bg-white/15">
          <X size={14} /> {t("ask.notNow")}
        </button>
      </div>
    </form>
  );
}

/** The questions agents are waiting on in this thread. */
export function QuestionCards({ threadId, isGroup }: { threadId: string; isGroup: boolean }) {
  const { t } = useTranslation();
  const questions = useStore((s) => s.questions);
  const agents = useStore((s) => s.agents);
  const working = useStore((s) => s.working[threadId]);
  const members = useStore((s) => s.groups[threadId]?.members);
  // An agent working in this group may ask from its own chat id (a CLI agent's own tools do not
  // say where they are running): its card belongs here, where the work is.
  const mine = Object.values(questions).filter(
    (q) => q.thread_id === threadId || (isGroup && q.thread_id === q.agent_id && !!members?.some((m) => m.agent_id === q.agent_id) && !!working?.includes(q.agent_id)),
  );
  if (mine.length === 0) return null;
  return (
    <div className="mt-3 flex flex-col gap-3">
      {mine.map((q) => {
        const name = agents[q.agent_id]?.name ?? "";
        const permission = q.kind === "permission";
        const asker = agents[q.agent_id];
        const card =
          q.kind === "credentials" ? (
            <CredentialsCard q={q} name={name} />
          ) : (
            <AskCard
              permission={permission}
              title={q.title || (permission ? t("ask.permissionTitle", { name }) : t("ask.questionTitle", { name }))}
              body={q.body}
              options={q.options}
              onAccept={() => void api.answerQuestion(q.id, "approved")}
              onReject={() => void api.answerQuestion(q.id, "rejected")}
              onAnswer={(text) => void api.answerQuestion(q.id, text)}
            />
          );
        return (
          // Lined up with the agent's replies: under their avatar column in groups, not starting at it.
          <div key={q.id} className="flex items-start gap-2.5">
            {isGroup && <div className="w-8 shrink-0">{asker && <AvatarView avatar={asker.avatar} name={asker.name} size={32} mood="waiting" />}</div>}
            <div className="min-w-0 max-w-[85%] flex-1">
              {card}
            </div>
          </div>
        );
      })}
    </div>
  );
}
