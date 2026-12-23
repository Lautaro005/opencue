import { useCallback, useEffect, useRef, useState } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { useTranslation } from "react-i18next";
import { api } from "../../lib/api";
import { useStore } from "../../lib/store";
import type { DashboardData } from "../../lib/types";
import { Logo } from "../Sidebar";
import { frameBase } from "../panel/ArtifactPanel";
import { SlidersHorizontal, Undo2 } from "lucide-react";
import { Button } from "../ui";
import { CustomizeDashboard } from "./CustomizeDashboard";
import { AvatarView } from "../AvatarView";
import archivoUrl from "@fontsource-variable/archivo/files/archivo-latin-wdth-normal.woff2?url";

const REFRESH_MS = 5000;

/** The page has no network access, so its letter travels as a message. Read once per launch. */
let font: Promise<ArrayBuffer> | null = null;
const loadFont = () => (font ??= fetch(archivoUrl).then((r) => r.arrayBuffer()));

/**
 * The home screen. The page is HTML (the built-in one, or one the user's agent wrote with
 * /dashboard) in a sandboxed frame; the app sends it live data as a message and opens an agent
 * when the page asks to.
 */
export function Dashboard() {
  const { t, i18n } = useTranslation();
  const lang = i18n.language.startsWith("es") ? "es" : "en";
  const select = useStore((s) => s.select);
  const setDialog = useStore((s) => s.setDialog);
  const hasAgents = useStore((s) => s.threads.length > 0);
  const frame = useRef<HTMLIFrameElement>(null);
  const data = useRef<DashboardData | null>(null);
  const [base, setBase] = useState<string | null>(null);
  const [srcDoc, setSrcDoc] = useState("");
  const [nonce, setNonce] = useState(0);
  const [customizing, setCustomizing] = useState(false);
  // Earlier versions of the page: the last change can be undone from the header.
  const [canUndo, setCanUndo] = useState(false);
  const checkVersions = useCallback(() => void api.dashboardVersions().then((v) => setCanUndo(v.length > 0)).catch(() => {}), []);
  useEffect(() => {
    checkVersions();
    window.addEventListener("opencue:dashboard-changed", checkVersions);
    return () => window.removeEventListener("opencue:dashboard-changed", checkVersions);
  }, [checkVersions]);

  useEffect(() => void frameBase().then(setBase), []);

  // Outside the desktop app the page comes through srcdoc.
  const loadPage = useCallback(() => {
    void api.dashboardInfo().then((i) => setSrcDoc(i.html)).catch(() => {});
  }, []);
  useEffect(loadPage, [loadPage]);

  const push = useCallback(() => {
    const d = data.current;
    if (!d) return;
    // The page draws each agent with its face, and the face says what it is doing.
    const st = useStore.getState();
    const asking = new Set([...Object.values(st.questions), ...Object.values(st.approvals)].map((q) => q.agent_id));
    const list = d.agents.list.map((a) => {
      const needs_you = asking.has(a.id);
      return { ...a, needs_you, svg: renderToStaticMarkup(<AvatarView avatar={a.avatar} size={84} mood={needs_you ? "waiting" : a.busy ? "working" : undefined} />) };
    });
    const dark = document.documentElement.classList.contains("dark");
    frame.current?.contentWindow?.postMessage({ type: "opencue:data", data: { ...d, agents: { ...d.agents, list }, theme: dark ? "dark" : "light", lang } }, "*");
  }, [lang]);

  const sendFont = useCallback(() => {
    void loadFont()
      .then((data) => frame.current?.contentWindow?.postMessage({ type: "opencue:font", family: "Archivo", data }, "*"))
      .catch(() => {});
  }, []);

  // Someone asks for you, or gets the answer: show it at once.
  const questions = useStore((s) => s.questions);
  const approvals = useStore((s) => s.approvals);
  useEffect(push, [push, questions, approvals]);

  // The language can change in Settings while the page is open.
  useEffect(push, [push]);

  const refresh = useCallback(async () => {
    try {
      data.current = await api.dashboardData();
      push();
    } catch {
      /* the next tick tries again */
    }
  }, [push]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), REFRESH_MS);
    // A new page (the agent rewrote it) or a change in what is running shows at once.
    const changed = () => {
      loadPage();
      setNonce((n) => n + 1);
    };
    window.addEventListener("opencue:dashboard-changed", changed);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("opencue:dashboard-changed", changed);
    };
  }, [refresh, loadPage]);

  // Messages from the page: it wants the data, or to open an agent.
  useEffect(() => {
    const onMessage = (e: MessageEvent) => {
      if (e.source !== frame.current?.contentWindow) return;
      const m = e.data as { type?: string; agent_id?: string };
      if (m?.type === "opencue:ready") {
        sendFont();
        void refresh();
      }
      if (m?.type === "opencue:open" && typeof m.agent_id === "string" && useStore.getState().threads.some((th) => th.id === m.agent_id)) select(m.agent_id);
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [refresh, select, sendFont]);

  // The theme can change while the page is open.
  useEffect(() => {
    const obs = new MutationObserver(push);
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
    return () => obs.disconnect();
  }, [push]);

  if (!hasAgents) {
    return (
      <main className="flex flex-1 flex-col items-center justify-center gap-3 bg-bg text-center" data-tauri-drag-region>
        <Logo size={128} />
        <h1 className="text-hero display">{t("chat.selectTitle")}</h1>
        <p className="max-w-xs text-read text-muted">{t("chat.selectHint")}</p>
        <button onClick={() => setDialog("create-agent")} className="mt-1 rounded-full btn-primary px-3.5 py-1.5 text-ui font-medium">
          {t("sidebar.createAgent")}
        </button>
      </main>
    );
  }

  return (
    <main className="flex min-w-0 flex-1 flex-col bg-bg">
      <header className="flex h-14 shrink-0 items-center gap-2 border-b border-line px-4" data-tauri-drag-region>
        <h1 className="flex-1 text-read font-semibold" data-tauri-drag-region>
          {t("dashboard.title")}
        </h1>
        {canUndo && (
          <Button size="sm" variant="ghost" onClick={() => void api.restoreDashboard().catch(() => {})}>
            <Undo2 size={13} /> {t("dashboard.undo")}
          </Button>
        )}
        <Button size="sm" onClick={() => setCustomizing(true)}>
          <SlidersHorizontal size={13} /> {t("dashboard.customize.open")}
        </Button>
      </header>
      <CustomizeDashboard open={customizing} onClose={() => setCustomizing(false)} data={data.current} />
      {base !== null && (
        <iframe
          key={nonce}
          ref={frame}
          title={t("dashboard.title")}
          sandbox="allow-scripts"
          onLoad={() => {
            sendFont();
            push();
          }}
          {...(base ? { src: `${base}/dashboard?v=${nonce}` } : { srcDoc })}
          className="min-h-0 w-full flex-1 border-0 bg-bg"
        />
      )}
    </main>
  );
}
