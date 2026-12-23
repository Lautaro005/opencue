import { useCallback, useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Blocks, Clock, Copy, FolderOpen, Mail, MonitorCog, Pencil, Play, Plus, Trash2, Webhook, Workflow } from "lucide-react";
import { GithubIcon } from "../ui/GithubIcon";
import { useStore } from "../../lib/store";
import { api, openUrl, pickFolder } from "../../lib/api";
import type { Agent, AgentSettings, Automation, ComputerBackend, ComputerSettings, EmailAccount, SkillSummary, Trigger, VmPalMachine, Voice } from "../../lib/types";
import { cx, describeCron, formatTime } from "../../lib/format";
import { Button, DialogHeader, Field, IconButton, Input, Modal, Select, Textarea, Toggle } from "../ui";
import { BACKENDS } from "./ComputerPanel";
import { SPACE_REPO, VMPAL_EXAMPLE } from "../settings/Phase2Sections";
import { Row } from "./Section";

function Page({ children }: { children: ReactNode }) {
  return <div className="space-y-3 px-5 pt-1 pb-5">{children}</div>;
}

function Hint({ children }: { children: ReactNode }) {
  return <p className="text-note leading-relaxed text-muted">{children}</p>;
}

// ---------- email ----------

const EMPTY_EMAIL = (agentId: string): EmailAccount => ({
  agent_id: agentId,
  kind: "imap",
  address: "",
  display_name: null,
  imap_host: null,
  imap_port: 993,
  smtp_host: null,
  smtp_port: 465,
  username: null,
  last_seen_uid: 0,
  has_password: false,
});

export function EmailPage({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const [acc, setAcc] = useState<EmailAccount | null>(null);
  const [exists, setExists] = useState(false);
  const [password, setPassword] = useState("");
  const [advanced, setAdvanced] = useState(false);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void api.getEmailAccount(agent.id).then((a) => {
      setExists(!!a);
      setAcc(a ?? { ...EMPTY_EMAIL(agent.id), display_name: agent.name });
    });
  }, [agent.id, agent.name]);

  if (!acc) return null;
  const set = (p: Partial<EmailAccount>) => setAcc({ ...acc, ...p });

  const save = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const saved = await api.saveEmailAccount(acc, password || undefined);
      setAcc(saved);
      setExists(true);
      setPassword("");
      await api.testEmail(agent.id);
      setStatus({ ok: true, text: t("email.connected") });
    } catch (e) {
      setStatus({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Page>
      <Hint>{t("email.hint", { name: agent.name })}</Hint>
      <Field label={t("email.address")}>
        <Input value={acc.address} onChange={(e) => set({ address: e.target.value })} placeholder="agent@example.com" />
      </Field>
      {(
        <>
          <Field label={t("email.password")} hint={acc.has_password ? t("email.passwordSaved") : t("email.passwordHint")}>
            <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder={acc.has_password ? "••••••••" : ""} />
          </Field>
          <button onClick={() => setAdvanced((v) => !v)} className="text-note text-muted hover:text-ink">
            {advanced ? t("email.hideServers") : t("email.showServers")}
          </button>
          {advanced && (
            <div className="space-y-2 rounded-xl border-[1.5px] border-edge p-3">
              <Field label={t("email.displayName")}>
                <Input value={acc.display_name ?? ""} onChange={(e) => set({ display_name: e.target.value || null })} />
              </Field>
              <div className="grid grid-cols-[1fr_76px] gap-2">
                <Field label="IMAP">
                  <Input value={acc.imap_host ?? ""} onChange={(e) => set({ imap_host: e.target.value || null })} placeholder={t("email.auto")} />
                </Field>
                <Field label={t("email.port")}>
                  <Input value={acc.imap_port} onChange={(e) => set({ imap_port: Number(e.target.value) || 993 })} />
                </Field>
                <Field label="SMTP">
                  <Input value={acc.smtp_host ?? ""} onChange={(e) => set({ smtp_host: e.target.value || null })} placeholder={t("email.auto")} />
                </Field>
                <Field label={t("email.port")}>
                  <Input value={acc.smtp_port} onChange={(e) => set({ smtp_port: Number(e.target.value) || 465 })} />
                </Field>
              </div>
              <Field label={t("email.username")}>
                <Input value={acc.username ?? ""} onChange={(e) => set({ username: e.target.value || null })} placeholder={acc.address} />
              </Field>
            </div>
          )}
        </>
      )}
      {status && <p className={cx("text-note", status.ok ? "text-success" : "text-danger")}>{status.text}</p>}
      <div className="flex gap-2">
        <Button variant="primary" onClick={() => void save()} disabled={busy || !acc.address.includes("@")}>
          {exists ? t("email.saveTest") : t("email.connect")}
        </Button>
        {exists && (
          <Button
            variant="danger"
            onClick={async () => {
              await api.deleteEmailAccount(agent.id);
              setExists(false);
              setAcc(EMPTY_EMAIL(agent.id));
              setStatus(null);
            }}
          >
            {t("common.remove")}
          </Button>
        )}
      </div>
      <Hint>{t("email.approvalNote")}</Hint>
    </Page>
  );
}

// ---------- computer ----------

export function ComputerPage({ agent, onChange }: { agent: Agent; onChange: (s: Partial<AgentSettings>) => void }) {
  const { t } = useTranslation();
  const openSettings = useStore((s) => s.openSettings);
  const setPanel = useStore((s) => s.setPanel);
  const [env, setEnv] = useState<ComputerSettings | null>(null);
  useEffect(() => void api.computerSettings().then(setEnv), []);
  // Machines chosen before VMPal had its own option: show it as selected.
  useEffect(() => {
    if (agent.settings.computer === "none" && (agent.settings.vmpal?.length ?? 0) > 0) onChange({ computer: "vmpal" });
  }, [agent.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const available = (b: ComputerBackend) => {
    if (!env) return true;
    if (b === "wsl") return env.wsl_available;
    if (b === "docker") return env.docker_available || env.podman_available;
    return true;
  };

  return (
    <Page>
      <Hint>{t("computer.pageHint")}</Hint>
      <div className="space-y-1.5">
        {BACKENDS.filter((b) => b !== "wsl" || env?.os === "windows").map((b) => {
          const on = agent.settings.computer === b;
          return (
            <button
              key={b}
              disabled={!available(b)}
              onClick={() => onChange({ computer: b })}
              className={cx("flex w-full items-start gap-2.5 rounded-xl border px-3 py-2 text-left transition-colors disabled:opacity-45", on ? "border-accent bg-accent-soft" : "border-line hover:bg-hover")}
            >
              <span className={cx("mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border-2", on ? "border-accent" : "border-line-strong")}>
                {on && <span className="size-1.5 rounded-full bg-accent" />}
              </span>
              <span className="min-w-0 flex-1">
                <span className="block text-ui font-medium">{t(`computer.backend.${b}`)}</span>
                <span className="block text-micro text-muted">{available(b) ? t(`computer.backendHint.${b}`) : t("computer.unavailable")}</span>
              </span>
              {b === "space" && (
                <span
                  role="link"
                  tabIndex={0}
                  onClick={(e) => {
                    e.stopPropagation();
                    void openUrl(SPACE_REPO);
                  }}
                  onKeyDown={(e) => e.key === "Enter" && (e.stopPropagation(), void openUrl(SPACE_REPO))}
                  className="mt-0.5 shrink-0 rounded-md p-1 text-muted hover:bg-hover hover:text-ink"
                  aria-label={t("computer.spaceRepo")}
                  data-tip={t("computer.spaceRepo")}
                >
                  <GithubIcon size={15} />
                </span>
              )}
            </button>
          );
        })}
      </div>
      {agent.settings.computer === "space" && !env?.space_url && (
        <button onClick={() => openSettings("computers")} className="text-note text-ink underline underline-offset-3">
          {t("computer.spaceMissing")}
        </button>
      )}
      {agent.settings.computer !== "none" && agent.settings.computer !== "vmpal" && (
        <Button onClick={() => setPanel("computer")} className="w-full">
          {t("computer.open")}
        </Button>
      )}
      <div className="border-t border-line pt-3">
        <Row label={t("computer.browser.switchLabel")} hint={t("computer.browser.switchHint")}>
          <Toggle checked={agent.settings.browser} onChange={(v) => onChange({ browser: v })} label={t("computer.browser.switchLabel")} />
        </Row>
      </div>
      {agent.settings.computer === "docker" && <LocalVmOptions agent={agent} />}
      {agent.settings.computer === "vmpal" && <VmPalPicker agent={agent} onChange={onChange} />}
    </Page>
  );
}

const MEMORY_CHOICES = [1024, 2048, 4096, 8192, 16384];
const CPU_CHOICES = [1, 2, 4, 8];

/** The local VM: live desktop, memory, CPUs and the folder that keeps its state. */
function LocalVmOptions({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const showToast = useStore((s) => s.showToast);
  const vm = agent.settings.vm ?? { desktop: null, memory_mb: null, cpus: null, data_dir: null, runtime: null };
  const [fallback, setFallback] = useState("");
  const [typed, setTyped] = useState(vm.data_dir ?? "");
  useEffect(() => void api.defaultVmFolder(agent.id).then(setFallback), [agent.id]);
  useEffect(() => setTyped(vm.data_dir ?? ""), [vm.data_dir]);

  const save = async (patch: Partial<typeof vm>) => {
    try {
      await api.updateAgent(agent.id, { settings: { ...agent.settings, vm: { ...vm, ...patch } } });
    } catch (e) {
      showToast(String(e));
    }
  };
  const choose = async () => {
    const dir = await pickFolder();
    if (dir) await save({ data_dir: dir });
  };

  return (
    <div className="space-y-3 border-t border-line pt-3">
      <div>
        <span className="text-note font-medium text-muted">{t("computer.vm.title")}</span>
        <Hint>{t("computer.vm.hint", { name: agent.name })}</Hint>
      </div>
      <Row label={t("computer.vm.runtime")} hint={t("computer.vm.runtimeHint")}>
        <Select
          value={vm.runtime ?? "default"}
          onChange={(v) => void save({ runtime: v === "default" ? null : (v as "docker" | "podman") })}
          options={[
            { value: "default", label: t("computer.vm.runtimeDefault") },
            { value: "docker", label: "Docker" },
            { value: "podman", label: "Podman" },
          ]}
          className="w-44"
        />
      </Row>
      <Row label={t("computer.vm.desktop")} hint={t("computer.vm.desktopHint")}>
        <Select
          value={vm.desktop === null ? "default" : vm.desktop ? "on" : "off"}
          onChange={(v) => void save({ desktop: v === "default" ? null : v === "on" })}
          options={[
            { value: "default", label: t("computer.vm.desktopDefault") },
            { value: "on", label: t("computer.vm.on") },
            { value: "off", label: t("computer.vm.off") },
          ]}
          className="w-44"
        />
      </Row>
      <div className="grid grid-cols-2 gap-2">
        <div>
          <div className="mb-1 text-note text-muted">{t("computer.vm.memory")}</div>
          <Select
            value={String(vm.memory_mb ?? 0)}
            onChange={(v) => void save({ memory_mb: Number(v) || null })}
            options={[{ value: "0", label: t("computer.vm.auto") }, ...MEMORY_CHOICES.map((mb) => ({ value: String(mb), label: `${mb / 1024} GB` }))]}
          />
        </div>
        <div>
          <div className="mb-1 text-note text-muted">{t("computer.vm.cpus")}</div>
          <Select
            value={String(vm.cpus ?? 0)}
            onChange={(v) => void save({ cpus: Number(v) || null })}
            options={[{ value: "0", label: t("computer.vm.auto") }, ...CPU_CHOICES.map((n) => ({ value: String(n), label: String(n) }))]}
          />
        </div>
      </div>
      <div className="rounded-xl border-[1.5px] border-edge px-3 py-2.5">
        <div className="mb-1 text-note text-muted">{vm.data_dir ? t("computer.vm.folderCustom") : t("computer.vm.folderDefault")}</div>
        <div className="selectable font-mono text-note break-all">{vm.data_dir || fallback}</div>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button onClick={() => void choose()}>
          <FolderOpen size={14} /> {t("computer.vm.choose")}
        </Button>
        {vm.data_dir && <Button onClick={() => void save({ data_dir: null })}>{t("computer.vm.useDefault")}</Button>}
      </div>
      <div className="flex gap-1.5">
        <Input value={typed} onChange={(e) => setTyped(e.target.value)} placeholder={fallback} spellCheck={false} className="h-8 font-mono text-note" onKeyDown={(e) => e.key === "Enter" && typed.trim() && void save({ data_dir: typed.trim() })} />
        <Button size="sm" onClick={() => void save({ data_dir: typed.trim() })} disabled={!typed.trim() || typed.trim() === (vm.data_dir ?? "")}>
          {t("common.save")}
        </Button>
      </div>
      <Hint>{t("computer.vm.folderHint")}</Hint>
      <Hint>{t("computer.vm.note")}</Hint>
    </div>
  );
}

/** Pick VMPal machines from the shared list, or paste a new [mcp_servers.…] table right here. */
function VmPalPicker({ agent, onChange }: { agent: Agent; onChange: (s: Partial<AgentSettings>) => void }) {
  const { t } = useTranslation();
  const [machines, setMachines] = useState<VmPalMachine[]>([]);
  const [adding, setAdding] = useState(false);
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const chosen = agent.settings.vmpal ?? [];

  useEffect(() => void api.vmpalGet().then((v) => setMachines(v.machines)), []);

  const toggle = (name: string, on: boolean) => onChange({ vmpal: on ? [...new Set([...chosen, name])] : chosen.filter((n) => n !== name) });

  const add = async () => {
    setError(null);
    try {
      const before = new Set(machines.map((m) => m.name));
      const v = await api.addVmpal(text);
      setMachines(v.machines);
      const fresh = v.machines.map((m) => m.name).filter((n) => !before.has(n));
      onChange({ vmpal: [...new Set([...chosen, ...fresh])] });
      setText("");
      setAdding(false);
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="space-y-2 border-t border-line pt-3">
      <div className="flex items-center justify-between">
        <span className="text-note font-medium text-muted">VMPal</span>
        <button onClick={() => setAdding((v) => !v)} className="flex items-center gap-1 text-note text-muted hover:text-ink">
          <Plus size={13} /> {t("vmpal.add")}
        </button>
      </div>
      <Hint>{t("vmpal.hint", { name: agent.name })}</Hint>
      <Hint>{t("vmpal.allowHint")}</Hint>
      {machines.length === 0 && !adding && <p className="text-note text-faint">{t("vmpal.none")}</p>}
      <ul className="space-y-1">
        {machines.map((m) => (
          <li key={m.name} className="flex items-center gap-2.5 rounded-xl border-[1.5px] border-edge px-3 py-2">
            <MonitorCog size={15} className="shrink-0 text-muted" />
            <span className="min-w-0 flex-1 truncate text-ui">{m.name}</span>
            <Toggle checked={chosen.includes(m.name)} onChange={(v) => toggle(m.name, v)} label={m.name} />
          </li>
        ))}
      </ul>
      {adding && (
        <div className="animate-pop space-y-2 rounded-xl border-[1.5px] border-edge p-3">
          <Textarea value={text} onChange={(e) => setText(e.target.value)} rows={6} spellCheck={false} placeholder={VMPAL_EXAMPLE} className="font-mono text-micro" />
          {error && <p className="selectable text-note text-danger">{error}</p>}
          <div className="flex justify-end gap-2">
            <Button size="sm" onClick={() => (setAdding(false), setError(null))}>
              {t("common.cancel")}
            </Button>
            <Button size="sm" variant="primary" onClick={() => void add()} disabled={!text.trim()}>
              {t("vmpal.addAndUse")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

// ---------- skills ----------

export function SkillsPage({ agent, onChange }: { agent: Agent; onChange: (s: Partial<AgentSettings>) => void }) {
  const { t } = useTranslation();
  const openSettings = useStore((s) => s.openSettings);
  const [skills, setSkills] = useState<SkillSummary[]>([]);
  useEffect(() => void api.listSkills().then(setSkills), []);
  return (
    <Page>
      <Row label={t("skills.enable")} hint={t("skills.enableHint")}>
        <Toggle checked={agent.settings.skills} onChange={(v) => onChange({ skills: v })} label={t("skills.enable")} />
      </Row>
      {skills.length === 0 ? (
        <Hint>{t("skills.none")}</Hint>
      ) : (
        <ul className="space-y-1.5">
          {skills.map((k) => (
            <li key={k.name} className="rounded-xl border-[1.5px] border-edge px-3 py-2">
              <div className="text-ui font-medium">{k.name}</div>
              <div className="line-clamp-2 text-micro text-muted">{k.description}</div>
            </li>
          ))}
        </ul>
      )}
      <Button onClick={() => openSettings("skills")} className="w-full">
        {t("skills.manage")}
      </Button>
    </Page>
  );
}

// ---------- voice ----------

export function VoicePage({ agent, onChange }: { agent: Agent; onChange: (s: Partial<AgentSettings>) => void }) {
  const { t } = useTranslation();
  const openSettings = useStore((s) => s.openSettings);
  const [voices, setVoices] = useState<Voice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.listVoices().then(setVoices).catch((e) => {
      setVoices([]);
      setError(String(e));
    });
  }, []);
  return (
    <Page>
      <Hint>{t("voice.agentHint", { name: agent.name })}</Hint>
      {error ? (
        <button onClick={() => openSettings("voice")} className="text-left text-note text-ink underline underline-offset-3">
          {t("voice.needKey")}
        </button>
      ) : (
        <Field label={t("voice.voice")}>
          <Select
            value={agent.settings.voice_id ?? ""}
            onChange={(v) => onChange({ voice_id: v || null })}
            options={[{ value: "", label: t("voice.appDefault") }, ...(voices ?? []).map((v) => ({ value: v.id, label: v.name }))]}
            disabled={voices === null}
          />
        </Field>
      )}
    </Page>
  );
}

// ---------- automations ----------

function describeTrigger(tr: Trigger, t: TFunction, groups: Record<string, { name: string }>) {
  switch (tr.kind) {
    case "schedule":
      return describeCron(tr.cron);
    case "email":
      return tr.filter ? t("automations.summary.emailFilter", { filter: tr.filter }) : t("automations.summary.email");
    case "webhook":
      return t("automations.summary.webhook");
    case "group_message":
      return t("automations.summary.group", { group: groups[tr.group_id]?.name ?? "?" });
  }
}

const TRIGGER_ICON: Record<Trigger["kind"], ReactNode> = {
  schedule: <Clock size={15} />,
  email: <Mail size={15} />,
  webhook: <Webhook size={15} />,
  group_message: <Blocks size={15} />,
};

export function AutomationsSection({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const groups = useStore((s) => s.groups);
  const [list, setList] = useState<Automation[]>([]);
  const [editing, setEditing] = useState<Automation | "new" | null>(null);

  const load = useCallback(() => void api.listAutomations(agent.id).then(setList), [agent.id]);
  useEffect(() => {
    load();
    window.addEventListener("opencue:automations-changed", load);
    return () => window.removeEventListener("opencue:automations-changed", load);
  }, [load]);

  return (
    <div className="px-5 pb-3">
      <div className="mb-1 flex items-center justify-between">
        <span className="text-note font-medium text-muted">{t("profile.automations")}</span>
        <IconButton label={t("automations.new")} onClick={() => setEditing("new")} className="size-7">
          <Plus size={15} />
        </IconButton>
      </div>
      {list.length === 0 ? (
        <button onClick={() => setEditing("new")} className="flex w-full flex-col items-center gap-2 rounded-xl py-6 text-center hover:bg-hover">
          <Workflow size={26} className="text-faint" strokeWidth={1.6} />
          <span className="text-ui text-muted">{t("profile.automationsEmpty")}</span>
        </button>
      ) : (
        <ul className="space-y-1.5">
          {list.map((a) => (
            <li key={a.id} className="group rounded-xl border-[1.5px] border-edge px-3 py-2.5">
              <div className="flex items-center gap-2">
                <span className="text-muted">{TRIGGER_ICON[a.trigger.kind]}</span>
                <span className="min-w-0 flex-1 truncate text-ui font-medium">{a.name}</span>
                <Toggle checked={a.enabled} onChange={(v) => void api.saveAutomation({ ...a, enabled: v })} label={a.name} />
              </div>
              <div className="mt-1 pl-6 text-micro text-muted">{describeTrigger(a.trigger, t, groups)}</div>
              <div className="flex items-center gap-1 pt-1 pl-6">
                <span className="flex-1 text-micro text-faint">
                  {a.next_run_at
                    ? t("automations.next", { when: formatTime(a.next_run_at) })
                    : a.last_run_at
                      ? t("automations.last", { when: formatTime(a.last_run_at) })
                      : ""}
                </span>
                <IconButton label={t("automations.runNow")} onClick={() => void api.runAutomation(a.id)} className="size-6 opacity-0 group-hover:opacity-100">
                  <Play size={12} />
                </IconButton>
                <IconButton label={t("common.edit")} onClick={() => setEditing(a)} className="size-6 opacity-0 group-hover:opacity-100">
                  <Pencil size={12} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}
      {editing && <AutomationEditor agent={agent} initial={editing === "new" ? null : editing} onClose={() => setEditing(null)} />}
    </div>
  );
}

const PRESETS: { label: string; cron: string }[] = [
  { label: "automations.presets.morning", cron: "0 9 * * *" },
  { label: "automations.presets.weekdays", cron: "0 9 * * 1-5" },
  { label: "automations.presets.monday", cron: "0 9 * * 1" },
  { label: "automations.presets.hourly", cron: "0 * * * *" },
];

function AutomationEditor({ agent, initial, onClose }: { agent: Agent; initial: Automation | null; onClose: () => void }) {
  const { t } = useTranslation();
  const groups = useStore((s) => s.groups);
  const [name, setName] = useState(initial?.name ?? "");
  const [prompt, setPrompt] = useState(initial?.prompt ?? "");
  const [trigger, setTrigger] = useState<Trigger>(initial?.trigger ?? { kind: "schedule", cron: "0 9 * * *" });
  const [port, setPort] = useState(7777);
  const [error, setError] = useState<string | null>(null);
  const groupList = Object.values(groups).filter((g) => g.members.some((m) => m.agent_id === agent.id));

  useEffect(() => void api.computerSettings().then((s) => setPort(s.webhook_port)), []);

  const setKind = async (kind: Trigger["kind"]) => {
    if (kind === trigger.kind) return;
    if (kind === "schedule") setTrigger({ kind, cron: "0 9 * * *" });
    if (kind === "email") setTrigger({ kind, filter: "", poll_minutes: 5 });
    if (kind === "webhook") setTrigger({ kind, token: await api.newWebhookToken() });
    if (kind === "group_message") setTrigger({ kind, group_id: groupList[0]?.id ?? "", keyword: "" });
  };

  const save = async () => {
    setError(null);
    try {
      await api.saveAutomation({ id: initial?.id ?? null, agent_id: agent.id, name, prompt, trigger, enabled: initial?.enabled ?? true });
      onClose();
    } catch (e) {
      setError(String(e));
    }
  };

  const hookUrl = trigger.kind === "webhook" ? `http://127.0.0.1:${port}/hooks/${trigger.token}` : "";

  return (
    <Modal open onClose={onClose} className="w-[520px]" label={t("automations.new")}>
      <DialogHeader title={initial ? t("automations.edit") : t("automations.new")} subtitle={agent.name} onClose={onClose} />
      <div className="space-y-3 px-6 pb-5">
        <Field label={t("automations.name")}>
          <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("automations.namePlaceholder")} autoFocus />
        </Field>
        <Field label={t("automations.when")}>
          <div className="grid grid-cols-4 gap-1.5">
            {(["schedule", "email", "webhook", "group_message"] as const).map((k) => (
              <button
                key={k}
                onClick={() => void setKind(k)}
                className={cx("flex flex-col items-center gap-1 rounded-xl border px-2 py-2 text-micro", trigger.kind === k ? "border-accent bg-accent-soft text-ink" : "border-line text-muted hover:bg-hover")}
              >
                {TRIGGER_ICON[k]}
                {t(`automations.kinds.${k}`)}
              </button>
            ))}
          </div>
        </Field>
        {trigger.kind === "schedule" && (
          <Field label={t("automations.cron")} hint={t("automations.cronHint")}>
            <Input value={trigger.cron} onChange={(e) => setTrigger({ ...trigger, cron: e.target.value })} className="font-mono" />
            {describeCron(trigger.cron) !== trigger.cron && <p className="mt-1 text-note text-accent">{describeCron(trigger.cron)}</p>}
            <div className="mt-1.5 flex flex-wrap gap-1">
              {PRESETS.map((p) => (
                <button key={p.cron} onClick={() => setTrigger({ ...trigger, cron: p.cron })} className="rounded-full border-[1.5px] border-edge px-2 py-0.5 text-micro text-muted hover:bg-hover">
                  {t(p.label)}
                </button>
              ))}
            </div>
          </Field>
        )}
        {trigger.kind === "email" && (
          <>
            <Field label={t("automations.filter")} hint={t("automations.filterHint")}>
              <Input value={trigger.filter} onChange={(e) => setTrigger({ ...trigger, filter: e.target.value })} placeholder={t("automations.filterPlaceholder")} />
            </Field>
            <Field label={t("automations.poll")}>
              <Select
                value={String(trigger.poll_minutes)}
                onChange={(v) => setTrigger({ ...trigger, poll_minutes: Number(v) })}
                options={[1, 5, 15, 60].map((m) => ({ value: String(m), label: t("automations.everyMinutes", { n: m }) }))}
              />
            </Field>
          </>
        )}
        {trigger.kind === "webhook" && (
          <Field label={t("automations.hookUrl")} hint={t("automations.hookHint")}>
            <div className="flex gap-1.5">
              <Input value={hookUrl} readOnly className="font-mono text-micro" />
              <IconButton label={t("common.copy")} onClick={() => void navigator.clipboard.writeText(hookUrl)} className="border-[1.5px] border-edge">
                <Copy size={14} />
              </IconButton>
            </div>
          </Field>
        )}
        {trigger.kind === "group_message" && (
          <>
            <Field label={t("automations.group")}>
              {groupList.length === 0 ? (
                <p className="text-note text-muted">{t("automations.noGroups", { name: agent.name })}</p>
              ) : (
                <Select value={trigger.group_id} onChange={(v) => setTrigger({ ...trigger, group_id: v })} options={groupList.map((g) => ({ value: g.id, label: g.name }))} />
              )}
            </Field>
            <Field label={t("automations.keyword")}>
              <Input value={trigger.keyword} onChange={(e) => setTrigger({ ...trigger, keyword: e.target.value })} placeholder={t("automations.keywordPlaceholder")} />
            </Field>
          </>
        )}
        <Field label={t("automations.prompt")}>
          <Textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} rows={4} placeholder={t("automations.promptPlaceholder")} />
        </Field>
        {error && <p className="text-note text-danger">{error}</p>}
        <div className="flex items-center gap-2 pt-1">
          {initial && (
            <Button
              variant="danger"
              onClick={async () => {
                await api.deleteAutomation(initial.id);
                onClose();
              }}
            >
              <Trash2 size={14} /> {t("common.delete")}
            </Button>
          )}
          <div className="ml-auto flex gap-2">
            <Button onClick={onClose}>{t("common.cancel")}</Button>
            <Button variant="primary" onClick={() => void save()} disabled={!name.trim() || !prompt.trim()}>
              {t("common.save")}
            </Button>
          </div>
        </div>
      </div>
    </Modal>
  );
}
