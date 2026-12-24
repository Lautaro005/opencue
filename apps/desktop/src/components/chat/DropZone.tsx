import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { FileUp } from "lucide-react";
import { useStore } from "../../lib/store";

/** Hands dropped files to the message box. */
export const ADD_FILES = "opencue:add-files";

/** The whole chat takes files dropped on it, not just the message box. */
export function DropZone({ name, children }: { name: string; children: React.ReactNode }) {
  const { t } = useTranslation();
  const [over, setOver] = useState(false);
  // Moving over the children fires enter and leave for each one: over is until all of them are left.
  const depth = useRef(0);
  const hasFiles = (e: React.DragEvent) => e.dataTransfer.types.includes("Files");
  const reset = () => {
    depth.current = 0;
    setOver(false);
  };
  return (
    <main
      className="relative flex min-w-0 flex-1 flex-col bg-bg"
      onDragEnter={(e) => {
        if (!hasFiles(e)) return;
        depth.current++;
        setOver(true);
      }}
      onDragLeave={(e) => {
        if (hasFiles(e) && --depth.current <= 0) reset();
      }}
      onDragOver={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
      }}
      onDrop={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        reset();
        const items = Array.from(e.dataTransfer.items).filter((i) => i.kind === "file");
        const isFolder = (i: DataTransferItem) => !!i.webkitGetAsEntry?.()?.isDirectory;
        if (items.some(isFolder)) useStore.getState().showToast(t("chat.dropFolder"));
        const files = items.length ? items.filter((i) => !isFolder(i)).flatMap((i) => i.getAsFile() ?? []) : Array.from(e.dataTransfer.files);
        if (files.length) window.dispatchEvent(new CustomEvent(ADD_FILES, { detail: files }));
      }}
    >
      {children}
      {over && (
        <div className="animate-fade pointer-events-none absolute inset-2 z-40 flex flex-col items-center justify-center gap-3 rounded-2xl border-2 border-dashed border-brand bg-bg/90 px-6 text-center" data-drop-zone>
          <FileUp size={30} className="text-brand" />
          <p className="text-lead font-semibold">{t("chat.dropHere", { name })}</p>
        </div>
      )}
    </main>
  );
}
