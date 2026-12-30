import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { ApiError, api } from "./api";
import { useOptionalNotices } from "./notices";
import {
  APP_SETTINGS_D_TAG,
  defaultAppSettings,
  parseAppSettings,
  serializeAppSettings,
  type AppSettings,
} from "./appSettings";

type AppSettingsContextValue = {
  settings: AppSettings;
  loading: boolean;
  error: string | null;
  saving: boolean;
  reload: () => Promise<void>;
  saveSettings: (partial: Partial<AppSettings>) => Promise<AppSettings>;
  /** Change one flag from what it is now, leaving the others as the server has them. Says nothing when it works. */
  changeFlag: (key: string, change: (now: string | undefined) => string) => Promise<void>;
};

const AppSettingsContext = createContext<AppSettingsContextValue | null>(null);

async function fetchSettings(): Promise<AppSettings> {
  const records = await api.listAppData([APP_SETTINGS_D_TAG]);
  const text = records.find((r) => r.d_tag === APP_SETTINGS_D_TAG)?.plaintext;
  return (text && parseAppSettings(text)) || defaultAppSettings();
}

export function AppSettingsDataProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<AppSettings>(defaultAppSettings());
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const { notify, saved } = useOptionalNotices();

  const reload = useCallback(async () => {
    setError(null);
    setLoading(true);
    try {
      setSettings(await fetchSettings());
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Could not load settings.");
      setSettings(defaultAppSettings());
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const saveSettings = useCallback(
    async (partial: Partial<AppSettings>) => {
      const prev = settings;
      const next = defaultAppSettings({
        ...settings,
        ...partial,
        updatedAt: Date.now(),
      });
      setSettings(next);
      setSaving(true);
      setError(null);
      try {
        await api.publishAppData({
          d_tag: APP_SETTINGS_D_TAG,
          plaintext: serializeAppSettings(next),
        });
        saved();
        return next;
      } catch (e) {
        setSettings(prev);
        const msg = e instanceof ApiError ? e.message : "Save failed.";
        setError(msg);
        notify(msg, "error");
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [settings, notify, saved],
  );

  // The newest copy, for a second change made before the first has been saved.
  const latest = useRef(settings);
  latest.current = settings;
  const changeFlag = useCallback(
    async (key: string, change: (now: string | undefined) => string) => {
      const put = async (base: AppSettings) => {
        const next = defaultAppSettings({ ...base, flags: { ...base.flags, [key]: change(base.flags[key]) }, updatedAt: Date.now() });
        latest.current = next;
        setSettings(next);
        await api.publishAppData({ d_tag: APP_SETTINGS_D_TAG, plaintext: serializeAppSettings(next) });
      };
      const before = latest.current.flags[key];
      try {
        await put(latest.current).catch(async (e) => {
          // Another browser saved in between: this change goes onto what is there now.
          if (!(e instanceof ApiError) || e.status !== 409) throw e;
          await put(await fetchSettings());
        });
      } catch (e) {
        setSettings((s) => {
          const { [key]: _tried, ...rest } = s.flags;
          return { ...s, flags: before === undefined ? rest : { ...rest, [key]: before } };
        });
        notify(e instanceof ApiError ? e.message : "Save failed.", "error");
        throw e;
      }
    },
    [notify],
  );

  const value = useMemo(
    () => ({
      settings,
      loading,
      error,
      saving,
      reload,
      saveSettings,
      changeFlag,
    }),
    [settings, loading, error, saving, reload, saveSettings, changeFlag],
  );

  return (
    <AppSettingsContext.Provider value={value}>
      {children}
    </AppSettingsContext.Provider>
  );
}

export function useAppSettingsData(): AppSettingsContextValue {
  const ctx = useContext(AppSettingsContext);
  if (!ctx) {
    throw new Error(
      "useAppSettingsData must be used inside <AppSettingsDataProvider>",
    );
  }
  return ctx;
}
