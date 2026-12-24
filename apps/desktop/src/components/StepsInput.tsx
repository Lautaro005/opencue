import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "../lib/store";
import { Input } from "./ui";

/** The core's defaults (runtime.rs). */
export const STEPS = 16;
export const PLAN_STEPS = 80;
const MAX = 1000;

/** How many steps an agent may take; empty goes back to the number in the placeholder. */
export function StepsInput({ id, label, value, usual, onSave }: { id: string; label: string; value: number | null; usual: number; onSave: (n: number | null) => void }) {
  const { t } = useTranslation();
  const showToast = useStore((s) => s.showToast);
  const [typed, setTyped] = useState(value ? String(value) : "");
  useEffect(() => setTyped(value ? String(value) : ""), [value]);
  const save = () => {
    const n = typed ? Number(typed) : null;
    if (n === value) return;
    if (n !== null && (n < 1 || n > MAX)) {
      showToast(t("steps.invalid", { max: MAX }));
      setTyped(value ? String(value) : "");
      return;
    }
    onSave(n);
  };
  return (
    <Input
      id={id}
      aria-label={label}
      inputMode="numeric"
      value={typed}
      onChange={(e) => setTyped(e.target.value.replace(/\D/g, ""))}
      onBlur={save}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      placeholder={String(usual)}
      className="h-8 w-20 text-right text-note tabular-nums"
    />
  );
}

/** What the user typed in Settings, or the default. */
export function stepSetting(raw: string | undefined, usual: number): number {
  const n = Number(raw);
  return raw && Number.isInteger(n) && n > 0 ? Math.min(n, MAX) : usual;
}
