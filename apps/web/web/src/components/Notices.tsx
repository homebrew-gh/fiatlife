import clsx from "clsx";
import { useNotices } from "../lib/notices";

export function Notices() {
  const { notices, dismiss } = useNotices();
  return (
    <div className="pointer-events-none fixed inset-x-0 bottom-20 lg:bottom-6 z-50 flex flex-col items-center gap-2 px-4">
      {notices.map((n) => (
        <button
          key={n.id}
          type="button"
          onClick={() => dismiss(n.id)}
          className={clsx(
            "pointer-events-auto max-w-sm rounded-2xl px-4 py-3 text-sm text-left shadow-lg",
            n.kind === "error" && "toast-error",
            n.kind === "success" && "toast-success",
            n.kind === "info" && "toast-info",
          )}
        >
          {n.message}
        </button>
      ))}
    </div>
  );
}
