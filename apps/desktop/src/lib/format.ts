import i18n from "../i18n";

/** Sidebar-style timestamp: time today, "Yesterday", weekday this week, otherwise a short date. */
export function shortTime(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  const now = new Date();
  const lang = i18n.language;
  const diffMin = (now.getTime() - d.getTime()) / 60000;
  if (diffMin < 1) return i18n.t("time.now");
  const startOfDay = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((startOfDay(now) - startOfDay(d)) / 86400000);
  if (days === 0) return d.toLocaleTimeString(lang, { hour: "numeric", minute: "2-digit" });
  if (days === 1) return i18n.t("time.yesterday");
  if (days < 7) return d.toLocaleDateString(lang, { weekday: "short" });
  return d.toLocaleDateString(lang, { day: "numeric", month: "short" });
}

export function clockTime(iso: string): string {
  return new Date(iso).toLocaleTimeString(i18n.language, { hour: "numeric", minute: "2-digit" });
}

export function compact(n: number): string {
  return new Intl.NumberFormat(i18n.language, { notation: "compact", maximumFractionDigits: 1 }).format(n);
}

export function cx(...parts: (string | false | null | undefined)[]) {
  return parts.filter(Boolean).join(" ");
}

/** "Mon 9:00" style, for past and upcoming runs. */
export function formatTime(iso: string): string {
  const d = new Date(iso);
  return d.toLocaleString(i18n.language, { weekday: "short", day: "numeric", month: "short", hour: "numeric", minute: "2-digit" });
}

export function formatBytes(n: number): string {
  if (n >= 1024 ** 4) return `${(n / 1024 ** 4).toFixed(2)} TB`;
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(n >= 100 * 1024 ** 3 ? 0 : 1)} GB`;
  if (n >= 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  if (n >= 1024) return `${Math.round(n / 1024)} KB`;
  return `${n} B`;
}

/** Plain-language description of common 5-field cron expressions; falls back to the expression. */
export function describeCron(cron: string): string {
  const t = i18n.t.bind(i18n);
  const parts = cron.trim().split(/\s+/);
  if (parts.length !== 5) return cron;
  const [min, hour, dom, mon, dow] = parts;
  const num = (s: string) => (/^\d+$/.test(s) ? Number(s) : null);
  const time = (h: number, m: number) => new Date(2000, 0, 1, h, m).toLocaleTimeString(i18n.language, { hour: "numeric", minute: "2-digit" });
  const dayName = (d: number) => new Date(2000, 0, 2 + (d % 7)).toLocaleDateString(i18n.language, { weekday: "long" }); // 2000-01-02 was a Sunday
  const step = (s: string) => s.match(/^\*\/(\d+)$/)?.[1];

  if (step(min) && hour === "*" && dom === "*" && mon === "*" && dow === "*") return t("cron.everyMinutes", { n: step(min) });
  if (num(min) !== null && step(hour) && dom === "*" && mon === "*" && dow === "*") return t("cron.everyHours", { n: step(hour) });
  if (num(min) !== null && hour === "*" && dom === "*" && mon === "*" && dow === "*") return t("cron.hourly", { minute: String(num(min)).padStart(2, "0") });
  const h = num(hour);
  const m = num(min);
  if (h === null || m === null || mon !== "*") return cron;
  const at = time(h, m);
  if (dom === "*" && dow === "*") return t("cron.daily", { time: at });
  if (dom === "*" && (dow === "1-5" || dow === "MON-FRI")) return t("cron.weekdays", { time: at });
  if (dom === "*" && /^[0-7](,[0-7])*$/.test(dow)) {
    const days = dow.split(",").map((d) => dayName(Number(d)));
    return t("cron.weekly", { days: new Intl.ListFormat(i18n.language, { type: "conjunction" }).format(days), time: at });
  }
  if (num(dom) !== null && dow === "*") return t("cron.monthly", { day: num(dom), time: at });
  return cron;
}

/** Reasoning arrives inside the text as `<think>…</think>`: split it from the answer. */
export function splitThink(content: string): { think: string; text: string; thinking: boolean } {
  let think = "";
  let text = "";
  let rest = content;
  let thinking = false;
  for (;;) {
    const i = rest.indexOf("<think>");
    if (i === -1) {
      text += rest;
      break;
    }
    text += rest.slice(0, i);
    const j = rest.indexOf("</think>", i);
    if (j === -1) {
      think += (think ? "\n\n" : "") + rest.slice(i + 7);
      thinking = true;
      break;
    }
    think += (think ? "\n\n" : "") + rest.slice(i + 7, j);
    rest = rest.slice(j + 8);
  }
  return { think: think.trim(), text: text.replace(/^\s+/, ""), thinking };
}

/** The words of a message without Markdown or reasoning, on one line. For previews and other places
 *  that can't draw Markdown; `plain.rs` does the same for notifications and the sidebar. */
export function plainText(markdown: string): string {
  const out: string[] = [];
  let fenced = false;
  for (const line of splitThink(markdown).text.split("\n")) {
    if (/^\s*(```|~~~)/.test(line)) {
      fenced = !fenced;
      continue;
    }
    if (fenced) {
      out.push(line);
      continue;
    }
    if (/^\s*(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,}|={3,})$/.test(line)) continue;
    if (line.includes("|") && /^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/.test(line)) continue;
    out.push(plainInline(line.replace(/^\s*(?:>\s?)*\s*(?:#{1,6}\s+|[-*+]\s+(?:\[[ xX~]\]\s+)?|(\d+[.)])\s+\[[ xX~]\]\s+)?/, "$1 ")));
  }
  return out.join(" ").replace(/\s+/g, " ").trim();
}

function plainInline(line: string): string {
  // What is inside backticks is not Markdown: it goes back as it was at the end.
  const code: string[] = [];
  let s = line.replace(/``\s?(.+?)\s?``|`([^`\n]+)`/g, (_, a, b) => {
    code.push(a ?? b);
    return "\uE000";
  });
  if (!code.length) s = s.replace(/\\([\\`*_{}[\]()#+\-.!|~<>])/g, "$1");
  const cells = s.trim();
  if (cells.length > 1 && cells.startsWith("|") && cells.endsWith("|")) {
    s = cells
      .split("|")
      .map((c) => c.trim())
      .filter(Boolean)
      .join(" · ");
  }
  // Twice: neighbours share the space between them, so one pass skips every other one.
  for (let pass = 0; pass < 2; pass++) {
    s = s
      .replace(/!?\[([^[\]]*)\]\((?:[^()\s]|\([^()]*\))*(?:\s+[^)]*)?\)/g, "$1")
      .replace(/<((?:https?|mailto):[^>\s]+)>/g, "$1")
      .replace(/<\/?(?:br|b|i|u|em|strong|p|sub|sup|kbd|details|summary)\s*\/?>/gi, " ")
      .replace(/\*\*([^\s*](?:.*?[^\s])?)\*\*/g, "$1")
      .replace(/(^|[^\p{L}\p{N}_])__([^\s_](?:.*?[^\s])?)__($|[^\p{L}\p{N}_])/gu, "$1$2$3")
      .replace(/~~([^\s~](?:.*?[^\s])?)~~/g, "$1")
      .replace(/(^|[^\p{L}\p{N}_*])\*([^\s*](?:[^*\n]*[^\s*])?)\*($|[^\p{L}\p{N}_*])/gu, "$1$2$3")
      .replace(/(^|[^\p{L}\p{N}_])_([^\s_](?:[^\n]*?[^\s_])?)_($|[^\p{L}\p{N}_])/gu, "$1$2$3");
  }
  let i = 0;
  return s.replace(/\uE000/g, () => code[i++] ?? "");
}
