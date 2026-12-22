/** Short messages at the foot of the screen: what was saved, and what went wrong. */
import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";

export type NoticeKind = "error" | "success" | "info";
export type Notice = { id: number; message: string; kind: NoticeKind };

type Value = {
  notices: Notice[];
  notify: (message: string, kind?: NoticeKind) => void;
  /** Say that a change is stored. */
  saved: () => void;
  dismiss: (id: number) => void;
};

const Context = createContext<Value | null>(null);
const SHOWN_MS = 6000;

export function NoticesProvider({ children }: { children: ReactNode }) {
  const [notices, setNotices] = useState<Notice[]>([]);
  const last = useRef(0);

  const dismiss = useCallback((id: number) => {
    setNotices((list) => list.filter((n) => n.id !== id));
  }, []);

  const notify = useCallback(
    (message: string, kind: NoticeKind = "info") => {
      const id = ++last.current;
      setNotices((list) => [...list, { id, message, kind }]);
      window.setTimeout(() => dismiss(id), SHOWN_MS);
    },
    [dismiss],
  );

  const saved = useCallback(() => notify("Saved", "success"), [notify]);

  const value = useMemo(() => ({ notices, notify, saved, dismiss }), [notices, notify, saved, dismiss]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function useNotices(): Value {
  const value = useContext(Context);
  if (!value) throw new Error("useNotices must be used within NoticesProvider");
  return value;
}

const nothing = () => {};

/** Safe outside the provider, where it says nothing. */
export function useOptionalNotices(): Pick<Value, "notify" | "saved"> {
  const value = useContext(Context);
  return useMemo(() => ({ notify: value?.notify ?? nothing, saved: value?.saved ?? nothing }), [value]);
}
