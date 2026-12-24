import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { AudioLines, Box, Brain, ChevronLeft, ChevronRight, Cpu, FileText, FolderOpen, Ghost, Mail, Monitor, Paperclip, Plus, Shield, Sparkles, Trash2, X } from "lucide-react";
import { PLAN_STEPS, STEPS, StepsInput, stepSetting } from "../StepsInput";
import { useStore } from "../../lib/store";
import { BrainFolder, brainSlug } from "./BrainFolder";
import { api, pickFolder } from "../../lib/api";
import type { Agent, AgentSettings, ContextWindow, EmailAccount, McpServerConfig, McpServerStatus, MemoryEntry, ProviderInfo } from "../../lib/types";
import { cx } from "../../lib/format";
import { AvatarView } from "../AvatarView";
import { Button, IconButton, Input, Modal, DialogHeader, Textarea, Toggle } from "../ui";
import { confirmDialog } from "../../lib/confirm";
import { ModelPicker } from "../ModelPicker";
import { AvatarPickerDialog } from "./AvatarPicker";
import { Row } from "./Section";
import { AutomationsSection, ComputerPage, EmailPage, SkillsPage, VoicePage } from "./AgentPages";
import { SharedFiles } from "./SharedFiles";
import { useCatalog } from "../settings/CatalogSection";
import { useResizable } from "../ui/Resizer";

type Page = "main" | "model" | "apps" | "skills" | "instructions" | "soul" | "memory" | "voice" | "permissions" | "email" | "computer" | "files" | "folder";

export function AgentProfile({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const setPanel = useStore((s) => s.setPanel);
  const providers = useStore((s) => s.providers);
  const [page, setPage] = useState<Page>("main");
  const [picker, setPicker] = useState(false);
  const [name, setName] = useState(agent.name);
  useEffect(() => setName(agent.name), [agent.id, agent.name]);
  const [email, setEmail] = useState<EmailAccount | null | undefined>(undefined);
  useEffect(() => void api.getEmailAccount(agent.id).then(setEmail), [agent.id, page]);

  const patchSettings = (s: Partial<AgentSettings>) => void api.updateAgent(agent.id, { settings: { ...agent.settings, ...s } });
  const provider = providers.find((p) => p.id === agent.provider_id);

  const titles: Record<Page, string> = {
    main: t("profile.title"),
    model: t("profile.model"),
    apps: t("profile.apps"),
    skills: t("profile.skills"),
    instructions: t("profile.instructions"),
    soul: t("profile.soul"),
    memory: t("profile.memory"),
    voice: t("profile.voice"),
    permissions: t("profile.permissions"),
    email: t("profile.mails"),
    computer: t("profile.computer"),
    files: t("files.title"),
    folder: t("profile.workingFolder"),
  };

  const { width, handle } = useResizable("opencue:panel-width", 360, 300, 640, "left");

  return (
    <aside style={{ width }} className="side-panel animate-slide flex h-full shrink-0 flex-col border-l border-line bg-panel">
      {handle}
      <div className="flex h-14 shrink-0 items-center justify-between gap-2 px-4">
        <div className="flex min-w-0 items-center gap-1">
          {page !== "main" && (
            <IconButton label={t("common.back")} onClick={() => setPage("main")} className="-ml-1.5">
              <ChevronLeft size={18} />
            </IconButton>
          )}
          <h2 className="truncate text-read font-semibold">{titles[page]}</h2>
        </div>
        <IconButton label={t("common.close")} onClick={() => setPanel(null)}>
          <X size={17} />
        </IconButton>
      </div>
      <div className="min-w-0 flex-1 overflow-x-hidden overflow-y-auto">
        {page === "main" && (
          <>
            <div className="flex flex-col items-center px-5 pt-2 pb-4">
              <button onClick={() => setPicker(true)} className="press rounded-2xl" aria-label={t("profile.pickAvatar")} data-tip={t("profile.pickAvatar")}>
                <AvatarView avatar={agent.avatar} size={112} />
              </button>
              <AvatarPickerDialog open={picker} value={agent.avatar} onChange={(avatar) => void api.updateAgent(agent.id, { avatar })} onClose={() => setPicker(false)} />
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                onBlur={() => name.trim() && name !== agent.name && void api.updateAgent(agent.id, { name })}
                onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
                aria-label={t("profile.name")}
                className="mt-2 w-full rounded-lg bg-transparent px-2 py-1 text-center text-title display outline-none hover:bg-hover focus:bg-hover"
              />
            </div>

            <Group label={t("profile.assets")}>
              <NavRow icon={<Mail size={17} />} label={t("profile.mails")} value={email?.address} onClick={() => setPage("email")} add={email === null} />
              <NavRow icon={<Monitor size={17} />} label={t("profile.computer")} value={agent.settings.computer === "none" ? undefined : t(`computer.backend.${agent.settings.computer}`)} onClick={() => setPage("computer")} add={agent.settings.computer === "none"} />
              <NavRow icon={<Paperclip size={17} />} label={t("files.title")} onClick={() => setPage("files")} />
              <NavRow icon={<FolderOpen size={17} />} label={t("profile.workingFolder")} value={agent.settings.working_dir ? agent.settings.working_dir.split(/[\\/]/).filter(Boolean).pop() : t("common.default")} onClick={() => setPage("folder")} />
            </Group>

            <Group label={t("profile.configurations")}>
              <NavRow icon={<Cpu size={17} />} label={t("profile.model")} value={agent.model ?? provider?.default_model ?? undefined} onClick={() => setPage("model")} />
              <NavRow icon={<Box size={17} />} label={t("profile.apps")} onClick={() => setPage("apps")} />
              <NavRow icon={<Sparkles size={17} />} label={t("profile.skills")} value={agent.settings.skills ? undefined : t("common.off")} onClick={() => setPage("skills")} />
              <NavRow icon={<FileText size={17} />} label={t("profile.instructions")} onClick={() => setPage("instructions")} />
              <NavRow icon={<Ghost size={17} />} label={t("profile.soul")} onClick={() => setPage("soul")} />
              <NavRow icon={<Brain size={17} />} label={t("profile.memory")} onClick={() => setPage("memory")} />
              <NavRow icon={<AudioLines size={17} />} label={t("profile.voice")} onClick={() => setPage("voice")} />
              <NavRow icon={<Shield size={17} />} label={t("profile.permissions")} value={t(`profile.mode.${agent.settings.approval_mode}.short`)} onClick={() => setPage("permissions")} />
            </Group>

            <AutomationsSection agent={agent} />

            <div className="px-5 pt-2 pb-5">
              <Button
                variant="danger"
                className="w-full"
                onClick={async () => {
                  if (await confirmDialog(t("profile.deleteConfirm", { name: agent.name }), { confirmLabel: t("common.delete") })) {
                    setPanel(null);
                    void api.deleteAgent(agent.id);
                  }
                }}
              >
                <Trash2 size={15} /> {t("profile.deleteAgent")}
              </Button>
            </div>
          </>
        )}
        {page === "model" && <ModelSection agent={agent} />}
        {page === "apps" && <AppsSection agent={agent} onChange={patchSettings} />}
        {page === "skills" && <SkillsPage agent={agent} onChange={patchSettings} />}
        {page === "instructions" && <ProfileDoc agent={agent} kind="instructions" onChange={patchSettings} />}
        {page === "soul" && <ProfileDoc agent={agent} kind="soul" onChange={patchSettings} />}
        {page === "memory" && <MemorySection agent={agent} onChange={patchSettings} />}
        {page === "voice" && <VoicePage agent={agent} onChange={patchSettings} />}
        {page === "email" && <EmailPage agent={agent} />}
        {page === "computer" && <ComputerPage agent={agent} onChange={patchSettings} />}
        {page === "folder" && <WorkingFolderPage agent={agent} />}
        {page === "files" && (
          <div className="px-5 py-3">
            <SharedFiles threadId={agent.id} />
          </div>
        )}
        {page === "permissions" && (
          <Page>
            <div className="space-y-1.5">
              {(["read_only", "ask", "critical", "autonomous"] as const).map((mode) => (
                <button
                  key={mode}
                  onClick={() => patchSettings({ approval_mode: mode })}
                  className={cx(
                    "flex w-full items-start gap-2.5 rounded-xl border px-3 py-2 text-left transition-colors",
                    agent.settings.approval_mode === mode ? "border-accent bg-accent-soft" : "border-line hover:bg-hover",
                  )}
                >
                  <span className={cx("mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border-2", agent.settings.approval_mode === mode ? "border-accent" : "border-line-strong")}>
                    {agent.settings.approval_mode === mode && <span className="size-1.5 rounded-full bg-accent" />}
                  </span>
                  <span>
                    <span className="block text-ui font-medium">{t(`profile.mode.${mode}.title`)}</span>
                    <span className="block text-micro text-muted">{t(`profile.mode.${mode}.hint`)}</span>
                  </span>
                </button>
              ))}
            </div>
            <p className="mt-3 text-micro text-faint">{t("profile.mode.note")}</p>
          </Page>
        )}
      </div>
    </aside>
  );
}

function Group({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="px-5 pb-3">
      <div className="mb-1 text-note font-medium text-muted">{label}</div>
      <div className="divide-y divide-line">{children}</div>
    </div>
  );
}

function NavRow({ icon, label, value, onClick, add }: { icon: ReactNode; label: string; value?: string; onClick: () => void; add?: boolean }) {
  const { t } = useTranslation();
  return (
    <button onClick={onClick} className="group flex w-full items-center gap-3 py-2.5 text-left">
      <span className="flex w-5 justify-center text-ink">{icon}</span>
      <span className="flex-1 text-ui">{label}</span>
      {add ? (
        <span className="flex items-center gap-1 rounded-full border border-line-strong px-2.5 py-0.5 text-note group-hover:bg-hover">
          <Plus size={13} /> {t("common.add")}
        </span>
      ) : (
        <>
          {value && <span className="max-w-[150px] truncate text-note text-muted">{value}</span>}
          <ChevronRight size={16} className="text-faint group-hover:text-muted" />
        </>
      )}
    </button>
  );
}

function Page({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return (
    <div className="px-5 pt-1 pb-5">
      {action && <div className="mb-2 flex justify-end">{action}</div>}
      {children}
    </div>
  );
}

/** Where the agent keeps its files and runs commands: its own folder, or one the user picks. */
function WorkingFolderPage({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const showToast = useStore((s) => s.showToast);
  const [current, setCurrent] = useState("");
  const [fallback, setFallback] = useState("");
  const [typed, setTyped] = useState("");
  const custom = !!agent.settings.working_dir;

  useEffect(() => {
    void api.agentWorkspace(agent.id).then(setCurrent);
    void api.defaultWorkspace(agent.id).then(setFallback);
    setTyped(agent.settings.working_dir ?? "");
  }, [agent.id, agent.settings.working_dir]);

  const save = async (dir: string | null) => {
    try {
      await api.updateAgent(agent.id, { settings: { ...agent.settings, working_dir: dir } });
    } catch (e) {
      showToast(String(e));
    }
  };

  const choose = async () => {
    const dir = await pickFolder();
    if (dir) await save(dir);
  };

  return (
    <Page>
      <p className="mb-3 text-note text-muted">{t("profile.workingFolderHint", { name: agent.name })}</p>
      <div className="rounded-xl border-[1.5px] border-edge px-3 py-2.5">
        <div className="mb-1 flex items-center gap-2 text-note text-muted">
          {custom ? t("profile.folderCustom") : t("profile.folderDefault")}
        </div>
        <div className="selectable font-mono text-note break-all">{current}</div>
      </div>
      <div className="mt-3 flex flex-wrap gap-2">
        <Button variant="primary" onClick={() => void choose()}>
          <FolderOpen size={15} /> {t("profile.chooseFolder")}
        </Button>
        {custom && (
          <Button onClick={() => void save(null)}>{t("profile.useDefaultFolder")}</Button>
        )}
      </div>
      <div className="mt-4">
        <div className="mb-1 text-note font-medium text-muted">{t("profile.folderPath")}</div>
        <div className="flex gap-1.5">
          <Input value={typed} onChange={(e) => setTyped(e.target.value)} placeholder={fallback} spellCheck={false} className="h-8 font-mono text-note" onKeyDown={(e) => e.key === "Enter" && typed.trim() && void save(typed.trim())} />
          <Button size="sm" onClick={() => void save(typed.trim())} disabled={!typed.trim() || typed.trim() === (agent.settings.working_dir ?? "")}>
            {t("common.save")}
          </Button>
        </div>
        <p className="mt-1.5 text-micro text-faint">{t("profile.folderNote")}</p>
      </div>
    </Page>
  );
}

function ModelSection({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const providers = useStore((s) => s.providers);
  const [catalog, setCatalog] = useState<ProviderInfo[]>([]);
  const provider = providers.find((p) => p.id === agent.provider_id);
  const info = catalog.find((c) => c.kind === provider?.kind);
  useEffect(() => void api.providerCatalog().then(setCatalog), []);

  return (
    <Page>
      <ModelPicker
        providerId={agent.provider_id}
        model={agent.model}
        onChange={(provider_id, model) => void api.updateAgent(agent.id, { provider_id, model })}
      />
      {info && info.api === "cli" && (
        <div className="mt-3 flex items-start justify-between gap-3 rounded-xl border-[1.5px] border-edge px-3 py-2.5">
          <span>
            <span className="block text-ui font-medium">{t("profile.cliTools")}</span>
            <span className="block text-micro text-muted">{t("profile.cliToolsHint")}</span>
          </span>
          <Toggle checked={agent.settings.cli_tools !== false} onChange={(v) => void api.updateAgent(agent.id, { settings: { ...agent.settings, cli_tools: v } })} label={t("profile.cliTools")} />
        </div>
      )}
      {info && info.api !== "cli" && provider && (agent.model || provider.default_model) && (
        <ContextField key={agent.id} agent={agent} providerId={provider.id} model={agent.model || provider.default_model || ""} />
      )}
      {info && info.api !== "cli" && <StepsField agent={agent} />}
    </Page>
  );
}

/** How much the model can read at once: what its server says, or a number the user sets. */
function ContextField({ agent, providerId, model }: { agent: Agent; providerId: string; model: string }) {
  const { t, i18n } = useTranslation();
  const showToast = useStore((s) => s.showToast);
  const manual = agent.settings.context_tokens ?? null;
  const [found, setFound] = useState<ContextWindow | null>(null);
  const [failed, setFailed] = useState(false);
  const [typed, setTyped] = useState(manual ? String(manual) : "");
  useEffect(() => setTyped(manual ? String(manual) : ""), [manual]);
  useEffect(() => {
    let live = true;
    setFound(null);
    setFailed(false);
    api
      .modelContext(providerId, model, manual)
      .then((w) => live && setFound(w))
      .catch(() => live && setFailed(true));
    return () => {
      live = false;
    };
  }, [providerId, model, manual]);

  const n = (v: number) => v.toLocaleString(i18n.language);
  const save = (value: number | null) => {
    if (value !== null && (!Number.isInteger(value) || value < 1024 || value > 10_000_000)) {
      showToast(t("profile.context.invalid"));
      setTyped(manual ? String(manual) : "");
      return;
    }
    if (value === manual) return;
    void api.updateAgent(agent.id, { settings: { ...agent.settings, context_tokens: value } }).catch((e) => showToast(String(e)));
  };
  const says = failed
    ? t("profile.context.failed")
    : !found
      ? t("profile.context.asking")
      : found.source === "cloud"
        ? t("profile.context.cloud")
        : t(`profile.context.${found.source}`, { tokens: n(found.tokens ?? 0) });
  const tooMuch = found?.source === "manual" && found.max !== null && (found.tokens ?? 0) > found.max;

  return (
    <div className="mt-3 rounded-xl border-[1.5px] border-edge px-3 py-2.5">
      <label htmlFor="context-tokens" className="block text-ui font-medium">
        {t("profile.context.title")}
      </label>
      <p role="status" className={cx("text-micro", found?.source === "assumed" || failed ? "text-ink" : "text-muted")}>
        {says}
        {found?.max && found.source !== "cloud" ? ` ${t("profile.context.max", { tokens: n(found.max) })}` : ""}
      </p>
      <div className="mt-2 flex items-center gap-1.5">
        <Input
          id="context-tokens"
          inputMode="numeric"
          value={typed}
          onChange={(e) => setTyped(e.target.value.replace(/\D/g, ""))}
          onBlur={() => save(typed ? Number(typed) : null)}
          onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
          placeholder={t("profile.context.auto")}
          className="h-8 w-36 text-note"
        />
        <span className="text-micro text-muted">{t("profile.context.unit")}</span>
        {manual !== null && (
          <Button size="sm" className="ml-auto" onClick={() => save(null)}>
            {t("profile.context.useAuto")}
          </Button>
        )}
      </div>
      <p className="mt-1.5 text-micro text-faint">{found?.source === "cloud" ? "" : tooMuch ? t("profile.context.tooMuch") : t("profile.context.hint")}</p>
    </div>
  );
}

/** How long the agent may go on by itself, when it should differ from the other agents. */
function StepsField({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const showToast = useStore((s) => s.showToast);
  const settings = useStore((s) => s.settings);
  const save = (s: Partial<AgentSettings>) => void api.updateAgent(agent.id, { settings: { ...agent.settings, ...s } }).catch((e) => showToast(String(e)));
  return (
    <div className="mt-3 rounded-xl border-[1.5px] border-edge px-3 py-2.5">
      <p className="text-ui font-medium">{t("steps.title")}</p>
      <p className="text-micro text-muted">{t("steps.agentHint")}</p>
      <div className="mt-2 flex flex-wrap items-center gap-x-5 gap-y-2">
        <label htmlFor="agent-steps" className="flex items-center gap-2 text-note">
          <StepsInput id="agent-steps" label={t("steps.perMessage")} value={agent.settings.max_steps ?? null} usual={stepSetting(settings.max_steps, STEPS)} onSave={(n) => save({ max_steps: n })} />
          <span className="w-24 shrink-0">{t("steps.perMessage")}</span>
        </label>
        <label htmlFor="agent-plan-steps" className="flex items-center gap-2 text-note">
          <StepsInput id="agent-plan-steps" label={t("steps.perPlan")} value={agent.settings.max_plan_steps ?? null} usual={stepSetting(settings.max_plan_steps, PLAN_STEPS)} onSave={(n) => save({ max_plan_steps: n })} />
          <span className="w-24 shrink-0">{t("steps.perPlan")}</span>
        </label>
      </div>
    </div>
  );
}

function AppsSection({ agent, onChange }: { agent: Agent; onChange: (s: Partial<AgentSettings>) => void }) {
  const { t } = useTranslation();
  const openSettings = useStore((s) => s.openSettings);
  const [servers, setServers] = useState<McpServerConfig[]>([]);
  const [status, setStatus] = useState<McpServerStatus[]>([]);
  const { apps: catalog } = useCatalog();

  useEffect(() => {
    const load = () => {
      void api.listMcpServers().then(setServers);
      void api.mcpStatus().then(setStatus);
    };
    load();
    window.addEventListener("opencue:mcp-changed", load);
    return () => window.removeEventListener("opencue:mcp-changed", load);
  }, []);

  const s = agent.settings;
  const enabledServers = servers.filter((x) => x.enabled && !x.id.startsWith("vmpal:"));
  const toggleServer = (id: string, on: boolean) => {
    const base = s.mcp_all ? enabledServers.map((x) => x.id) : s.mcp_servers;
    const next = on ? [...new Set([...base, id])] : base.filter((x) => x !== id);
    onChange({ mcp_all: false, mcp_servers: next });
  };

  return (
    <Page>
      <Row label={t("profile.webAccess")}>
        <Toggle checked={s.web_access} onChange={(v) => onChange({ web_access: v })} label={t("profile.webAccess")} />
      </Row>
      <div className="mt-2 mb-1 text-note font-medium text-muted">{t("profile.catalog")}</div>
      <div className="space-y-0.5">
        {catalog.map((a) => (
          <div key={a.slug} className="flex items-center gap-2 rounded-lg px-2 py-1.5 hover:bg-hover">
            <span className={cx("size-1.5 shrink-0 rounded-full", a.state === "connected" ? "bg-success" : a.state === "reconnect" ? "bg-warning" : "bg-danger")} />
            <span className="min-w-0 flex-1 truncate text-ui">{a.name}</span>
            {a.state !== "connected" ? (
              <button onClick={() => openSettings("apps")} className="text-micro text-muted hover:text-ink">
                {t(`settings.catalog.state.${a.state}`)}
              </button>
            ) : null}
            <Toggle
              checked={s.catalog.includes(a.slug)}
              onChange={(v) => onChange({ catalog: v ? [...new Set([...s.catalog, a.slug])] : s.catalog.filter((x) => x !== a.slug) })}
              label={a.name}
            />
          </div>
        ))}
      </div>
      <div className="mt-2 mb-1 text-note font-medium text-muted">MCP</div>
      {enabledServers.length === 0 ? (
        <button onClick={() => openSettings("apps")} className="mt-1 text-left text-note text-muted hover:text-ink">
          {t("profile.noMcp")}
        </button>
      ) : (
        <>
          <Row label={t("profile.mcpAll")}>
            <Toggle checked={s.mcp_all} onChange={(v) => onChange({ mcp_all: v })} label={t("profile.mcpAll")} />
          </Row>
          <div className="mt-1 space-y-0.5">
            {enabledServers.map((srv) => {
              const st = status.find((x) => x.id === srv.id);
              const on = s.mcp_all || s.mcp_servers.includes(srv.id);
              return (
                <div key={srv.id} className="flex items-center gap-2 rounded-lg px-2 py-1.5 hover:bg-hover">
                  <span className={cx("size-1.5 shrink-0 rounded-full", st?.state === "ready" ? "bg-success" : st?.state === "error" ? "bg-danger" : "bg-faint")} />
                  <span className="min-w-0 flex-1 truncate text-ui">{srv.name}</span>
                  {st?.state === "ready" && <span className="text-micro text-faint">{t("settings.apps.tools", { n: st.tools.length })}</span>}
                  <Toggle checked={on} onChange={(v) => toggleServer(srv.id, v)} label={srv.name} />
                </div>
              );
            })}
          </div>
        </>
      )}
    </Page>
  );
}

/** INSTRUCTIONS.md or SOUL.md: edited here, and rewritten by the agent as the user talks to it. */
function ProfileDoc({ agent, kind, onChange: patch }: { agent: Agent; kind: "instructions" | "soul"; onChange: (s: Partial<AgentSettings>) => void }) {
  const { t } = useTranslation();
  const [text, setText] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const messageCount = useStore((s) => s.messages[agent.id]?.length ?? 0);
  const get = kind === "soul" ? api.getSoul : api.getInstructions;
  const set = kind === "soul" ? api.setSoul : api.setInstructions;

  const load = useCallback(() => void get(agent.id).then((v) => !timer.current && setText(v)), [agent.id, get]);
  useEffect(() => {
    setText(null);
    load();
  }, [agent.id, kind]); // eslint-disable-line react-hooks/exhaustive-deps
  // The agent may have rewritten it: reload after each reply, unless the user is mid-edit.
  useEffect(load, [messageCount, load]);
  useEffect(() => {
    const on = (e: Event) => (e as CustomEvent).detail === agent.id && load();
    window.addEventListener("opencue:profile-changed", on);
    return () => window.removeEventListener("opencue:profile-changed", on);
  }, [agent.id, load]);

  const onChange = (v: string) => {
    setText(v);
    setSaved(false);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(async () => {
      await set(agent.id, v);
      timer.current = null;
      setSaved(true);
    }, 600);
  };

  return (
    <Page action={saved ? <span className="text-micro text-faint">{t("common.saved")}</span> : null}>
      <p className="mb-2 text-note text-muted">{kind === "soul" ? t("profile.soulHint") : t("profile.instructionsHint")}</p>
      <Textarea
        value={text ?? ""}
        disabled={text === null}
        onChange={(e) => onChange(e.target.value)}
        placeholder={kind === "soul" ? t("profile.soulPlaceholder", { name: agent.name }) : t("profile.instructionsPlaceholder", { name: agent.name })}
        rows={16}
        className="min-h-64 resize-y"
      />
      <div className="mt-3">
        <Row label={t("profile.autoProfile")} hint={t("profile.autoProfileHint")}>
          <Toggle checked={agent.settings.auto_profile !== false} onChange={(v) => patch({ auto_profile: v })} label={t("profile.autoProfile")} />
        </Row>
      </div>
    </Page>
  );
}

function MemorySection({ agent, onChange }: { agent: Agent; onChange: (s: Partial<AgentSettings>) => void }) {
  const { t } = useTranslation();
  const [entries, setEntries] = useState<MemoryEntry[]>([]);
  const [draft, setDraft] = useState("");
  const [raw, setRaw] = useState<string | null>(null);
  const messages = useStore((s) => s.messages[agent.id]);

  const load = useCallback(() => void api.listMemory("agent", agent.id).then(setEntries).catch(() => {}), [agent.id]);
  // Reload when the conversation changes or the agent remembers something (it learns in the
  // background, a moment after replying).
  useEffect(load, [load, messages?.length]);
  useEffect(() => {
    const on = (e: Event) => (e as CustomEvent).detail === agent.id && load();
    window.addEventListener("opencue:memory-changed", on);
    const timer = window.setInterval(load, 6000);
    return () => {
      window.removeEventListener("opencue:memory-changed", on);
      window.clearInterval(timer);
    };
  }, [agent.id, load]);

  const add = async () => {
    if (!draft.trim()) return;
    await api.addMemory("agent", draft.trim(), agent.id);
    setDraft("");
    load();
  };

  return (
    <Page
      action={
        <button onClick={() => void api.getMemoryRaw("agent", agent.id).then(setRaw)} className="text-micro text-muted hover:text-ink">
          {t("profile.memoryRaw")}
        </button>
      }
    >
      {entries.length === 0 ? (
        <p className="text-note text-faint">{t("profile.memoryEmpty")}</p>
      ) : (
        <ul className="space-y-1">
          {entries.map((e) => (
            <li key={`${e.id}-${e.text}`} className="group flex items-start gap-2 rounded-lg bg-hover/60 px-2.5 py-1.5 text-note">
              <span className="selectable min-w-0 flex-1">{e.text}</span>
              <button
                onClick={() => void api.deleteMemory("agent", e.id, agent.id).then(load)}
                className="text-faint opacity-0 transition-opacity group-hover:opacity-100 hover:text-danger"
                aria-label={t("common.delete")}
              >
                <X size={13} />
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="mt-2 flex gap-1.5">
        <Input value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void add()} placeholder={t("profile.memoryAdd")} className="h-8 text-note" />
        <IconButton label={t("common.add")} onClick={() => void add()} disabled={!draft.trim()} className="border-[1.5px] border-edge">
          <Plus size={15} />
        </IconButton>
      </div>
      <div className="mt-2">
        <Row label={t("profile.useGlobalMemory")}>
          <Toggle checked={agent.settings.use_global_memory} onChange={(v) => onChange({ use_global_memory: v })} label={t("profile.useGlobalMemory")} />
        </Row>
        <Row label={t("profile.autoMemory")}>
          <Toggle checked={agent.settings.auto_memory} onChange={(v) => onChange({ auto_memory: v })} label={t("profile.autoMemory")} />
        </Row>
      </div>
      <BrainFolder
        on={agent.settings.brain_sync !== false}
        folder={agent.settings.brain_folder ?? ""}
        fallback={(root) => `${root}/${brainSlug(agent.name)}`}
        onChange={(on, folder) => onChange({ brain_sync: on, brain_folder: folder || null })}
      />

      <Modal open={raw !== null} onClose={() => setRaw(null)} className="w-[560px]" label={t("profile.memoryRaw")}>
        <DialogHeader title={`${t("profile.memory")} · ${agent.name}`} subtitle="MEMORY.md" onClose={() => setRaw(null)} />
        <div className="px-6 pb-5">
          <Textarea value={raw ?? ""} onChange={(e) => setRaw(e.target.value)} rows={14} className="font-mono text-note" />
          <div className="mt-3 flex justify-end gap-2">
            <Button onClick={() => setRaw(null)}>{t("common.cancel")}</Button>
            <Button
              variant="primary"
              onClick={async () => {
                await api.setMemoryRaw("agent", raw ?? "", agent.id);
                setRaw(null);
                load();
              }}
            >
              {t("common.save")}
            </Button>
          </div>
        </div>
      </Modal>
    </Page>
  );
}
