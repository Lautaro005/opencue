import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowLeft, ArrowRight, Globe, Maximize2, Minimize2, Plus, RefreshCw, Trash2, X } from "lucide-react";
import { api } from "../../lib/api";
import { useStore } from "../../lib/store";
import type { Agent, BrowserTab } from "../../lib/types";
import { cx } from "../../lib/format";
import { IconButton } from "../ui";

/**
 * The agent's browser: a native webview the desktop app places exactly over the box below. It is
 * separate from the app's own page and from the user's browsers (its own cookies and storage).
 */
export function BrowserPane({ agent }: { agent: Agent }) {
  const { t } = useTranslation();
  const showToast = useStore((s) => s.showToast);
  // The native view floats above the page, so it steps aside while a dialog or settings are open.
  const covered = useStore((s) => s.settingsSection !== null || s.dialog !== null || s.call !== null);
  const box = useRef<HTMLDivElement>(null);
  const refresh = useRef<() => void>(() => {});
  const [url, setUrl] = useState("");
  const [typing, setTyping] = useState(false);
  const [title, setTitle] = useState("");
  const [tabs, setTabs] = useState<BrowserTab[]>([]);
  // Bigger view: the whole browser over the app, until the user shrinks it again.
  const [big, setBig] = useState(false);
  // Set to place the page again on the next frame even if the box did not move (a new or
  // different tab is a new native view that has to be put in the box).
  const replace = useRef(false);
  const activeTab = tabs.find((x) => x.active)?.id;
  const native = "__TAURI_INTERNALS__" in window;

  useEffect(() => {
    replace.current = true;
  }, [activeTab, tabs.length, big]);

  useEffect(() => {
    if (!big) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setBig(false);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [big]);

  useEffect(() => {
    const el = box.current;
    if (!el || !native) return;
    if (covered) {
      void api.browserHide();
      return;
    }
    // The panel slides in and resizes, which moves the box without resizing it: follow it every
    // frame (sending only when it changed) so the native view never sits where the box isn't.
    let raf = 0;
    let last = "";
    const follow = () => {
      const r = el.getBoundingClientRect();
      const key = `${Math.round(r.left)}|${Math.round(r.top)}|${Math.round(r.width)}|${Math.round(r.height)}`;
      if ((key !== last || replace.current) && r.width > 0 && r.height > 0) {
        last = key;
        replace.current = false;
        void api.browserPlace(agent.id, r.left, r.top, r.width, r.height);
      }
      raf = requestAnimationFrame(follow);
    };
    follow();
    // Going in or out of full screen moves the window's free area under the same box, and the
    // system finishes its animation a moment after the last resize.
    let late = 0;
    const again = () => {
      replace.current = true;
      window.clearTimeout(late);
      late = window.setTimeout(() => (replace.current = true), 700);
    };
    window.addEventListener("resize", again);
    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(late);
      window.removeEventListener("resize", again);
    };
  }, [covered, native, agent.id, big]);
  useEffect(() => () => void api.browserHide(), []);

  useEffect(() => {
    if (!native) return;
    let live = true;
    const poll = () =>
      void Promise.all([api.browserState(agent.id), api.browserTabs(agent.id)])
        .then(([[u, ti], list]) => {
          if (!live) return;
          if (!typing) setUrl(u || list.find((x) => x.active)?.url.replace(/^about:blank$/, "") || "");
          setTitle(ti);
          setTabs(list);
        })
        .catch(() => {});
    refresh.current = poll;
    poll();
    const timer = window.setInterval(poll, 1500);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [native, typing, agent.id]);

  const tabAct = (p: Promise<unknown>) =>
    void p
      .then(() => {
        replace.current = true;
        refresh.current();
      })
      .catch((e) => showToast(String(e)));
  const newTab = () => {
    setUrl("");
    tabAct(api.browserTabNew(agent.id));
  };

  const act = (action: string, to?: string) => void api.browserControl(agent.id, action, to).catch((e) => showToast(String(e)));

  const body = (
    <div className={cx("flex min-h-0 flex-1 flex-col", big ? "surface h-full rounded-2xl p-3 shadow-2xl" : "px-4 pb-2")}>
      {native && (
        <div role="tablist" aria-label={t("computer.browser.tabs")} className="mb-1.5 flex items-center gap-1 overflow-x-auto">
          {tabs.map((tab) => {
            const name = tab.title || tab.url.replace(/^https?:\/\//, "").replace(/\/.*$/, "") || t("computer.browser.newTab");
            return (
              <div
                key={tab.id}
                role="tab"
                aria-selected={tab.active}
                title={tab.url || name}
                onClick={() => tabAct(api.browserTabSelect(agent.id, tab.id))}
                className={cx("group flex h-7 max-w-[150px] min-w-[84px] shrink-0 cursor-pointer items-center gap-1.5 rounded-lg px-2 text-note", tab.active ? "bg-active text-ink" : "text-muted hover:bg-hover")}
              >
                <Globe size={12} className="shrink-0 text-faint" />
                <span className="min-w-0 flex-1 truncate">{name}</span>
                <button
                  aria-label={t("computer.browser.closeTab")}
                  onClick={(e) => {
                    e.stopPropagation();
                    tabAct(api.browserTabClose(agent.id, tab.id));
                  }}
                  className="flex size-4 shrink-0 items-center justify-center rounded text-faint hover:bg-hover hover:text-ink"
                >
                  <X size={11} />
                </button>
              </div>
            );
          })}
          <IconButton label={t("computer.browser.newTab")} onClick={newTab} className="size-7 shrink-0">
            <Plus size={14} />
          </IconButton>
        </div>
      )}
      <div className="mb-2 flex items-center gap-0.5">
        <IconButton label={t("computer.browser.back")} onClick={() => act("back")} className="size-7">
          <ArrowLeft size={14} />
        </IconButton>
        <IconButton label={t("computer.browser.forward")} onClick={() => act("forward")} className="size-7">
          <ArrowRight size={14} />
        </IconButton>
        <IconButton label={t("computer.reload")} onClick={() => act("reload")} className="size-7">
          <RefreshCw size={13} />
        </IconButton>
        <input
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          onFocus={() => setTyping(true)}
          onBlur={() => setTyping(false)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && url.trim()) {
              act("go", url.trim());
              (e.target as HTMLInputElement).blur();
            }
          }}
          placeholder={t("computer.browser.address")}
          spellCheck={false}
          className="mx-1 min-w-0 flex-1 rounded-lg border-[1.5px] border-edge bg-bg px-2.5 py-1 font-mono text-micro outline-none"
        />
        <IconButton label={t("computer.browser.clear")} onClick={() => void api.browserClear(agent.id).then(() => showToast(t("computer.browser.cleared")))} className="size-7">
          <Trash2 size={13} />
        </IconButton>
        <IconButton label={big ? t("computer.browser.shrink") : t("computer.browser.expand")} onClick={() => setBig((v) => !v)} active={big} className="size-7">
          {big ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
        </IconButton>
      </div>
      <div ref={box} aria-label={title || agent.name} className="relative min-h-0 flex-1 overflow-hidden rounded-xl border-[1.5px] border-edge bg-bg">
        <div className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center text-note text-muted">
          <Globe size={26} className="text-faint" />
          {native ? t("computer.browser.empty", { name: agent.name }) : t("computer.browser.desktopOnly")}
        </div>
      </div>
    </div>
  );

  if (!big) return body;
  // Expanded: the same browser over the whole app (the native page follows the box there).
  return (
    <>
      <div className="flex min-h-0 flex-1 items-center justify-center px-4 pb-2 text-note text-muted">{t("computer.browser.expanded")}</div>
      <div role="dialog" aria-label={title || agent.name} className="animate-fade fixed inset-0 z-40 flex bg-black/35 p-6 backdrop-blur-sm" onClick={(e) => e.target === e.currentTarget && setBig(false)}>
        {body}
      </div>
    </>
  );
}
