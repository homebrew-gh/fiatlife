import { useState } from "react";
import { ApiError, api } from "../../lib/api";
import {
  exportTypeLabel,
  readExportManifest,
  saveDownload,
  type ExportManifest,
} from "../../lib/exportData";

/** Settings → "Export everything": one zip of all FiatLife data. */
export function ExportSection() {
  const [includeSecrets, setIncludeSecrets] = useState(false);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<{
    fileName: string;
    manifest: ExportManifest | null;
  } | null>(null);

  const onExport = async () => {
    setRunning(true);
    setError(null);
    setResult(null);
    try {
      const { fileName, buffer } = await api.exportEverything(includeSecrets);
      saveDownload(buffer, fileName);
      setResult({ fileName, manifest: readExportManifest(new Uint8Array(buffer)) });
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setRunning(false);
    }
  };

  const manifest = result?.manifest ?? null;
  const types = manifest ? Object.entries(manifest.counts.by_type) : [];

  return (
    <section className="card p-5 space-y-3">
      <h2 className="font-medium text-body">Export everything</h2>
      <p className="text-sm text-muted">
        Downloads one zip with every FiatLife record on every relay in
        Settings: the encrypted events exactly as stored, a decrypted copy of
        each record, and every statement file from Blossom. Nothing on your
        relay or Blossom server changes.
      </p>
      <p className="text-sm text-error">
        The decrypted copy (records.json) is your financial data in plain
        text. Keep the zip somewhere private, and don't email it or upload it
        anywhere.
      </p>
      <label className="flex items-start gap-2 text-sm">
        <input
          type="checkbox"
          className="mt-1"
          checked={includeSecrets}
          onChange={(e) => setIncludeSecrets(e.target.checked)}
          disabled={running}
        />
        <span>
          Include the SimpleFIN access URL. It works like a password to your
          bank balances. Leave this off unless the new FiatLife server should
          reconnect to SimpleFIN without a new setup token.
        </span>
      </label>
      <button
        type="button"
        className="btn-primary"
        onClick={() => void onExport()}
        disabled={running}
      >
        {running ? "Exporting… (this can take a few minutes)" : "Export everything"}
      </button>
      {error ? <p className="text-sm text-error">Export failed: {error}</p> : null}
      {result ? (
        <div className="space-y-3 text-sm">
          <p>
            Saved <span className="font-mono">{result.fileName}</span>.
          </p>
          {!manifest ? (
            <p className="text-error">
              The zip downloaded, but its manifest could not be read here. Open
              manifest.json in the zip to check it.
            </p>
          ) : (
            <>
              {manifest.complete ? (
                <p className="text-success">
                  Complete: every relay was read fully, every record decrypted
                  and every file fetched.
                </p>
              ) : (
                <div className="text-error space-y-1">
                  <p>Incomplete. Check these before relying on this export:</p>
                  <ul className="list-disc pl-5">
                    {manifest.problems.map((p) => (
                      <li key={p}>{p}</li>
                    ))}
                  </ul>
                </div>
              )}
              <table className="w-full text-left">
                <thead className="text-muted">
                  <tr>
                    <th className="font-normal py-1">Type</th>
                    <th className="font-normal py-1 text-right">Live</th>
                    <th className="font-normal py-1 text-right">Deleted</th>
                    <th className="font-normal py-1 text-right">Failed</th>
                  </tr>
                </thead>
                <tbody>
                  {types.map(([type, c]) => (
                    <tr key={type} className="border-t border-outline/50">
                      <td className="py-1">{exportTypeLabel(type)}</td>
                      <td className="py-1 text-right money">{c.live}</td>
                      <td className="py-1 text-right money">{c.tombstoned}</td>
                      <td
                        className={
                          c.failed > 0
                            ? "py-1 text-right money text-error"
                            : "py-1 text-right money"
                        }
                      >
                        {c.failed}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <p className="text-muted">
                {manifest.counts.raw_events} relay events (all versions),{" "}
                {manifest.blobs.exported} of {manifest.blobs.referenced} files,
                from {manifest.relays.length} relay
                {manifest.relays.length === 1 ? "" : "s"}. SimpleFIN access URL{" "}
                {manifest.secrets.included ? "included" : "left out"}.
              </p>
            </>
          )}
        </div>
      ) : null}
    </section>
  );
}
