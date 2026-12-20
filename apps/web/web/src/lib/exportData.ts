/** Reading the "Export everything" zip in the browser (docs/EXPORT_FORMAT.md). */

export type ExportTypeCounts = {
  records: number;
  live: number;
  tombstoned: number;
  failed: number;
  deleted_by_kind5: number;
  versions: number;
};

/** The parts of manifest.json the Settings page shows. */
export type ExportManifest = {
  format: number;
  exported_at: string;
  complete: boolean;
  problems: string[];
  relays: {
    url: string;
    complete: boolean;
    errors: string[];
    events_exported: number;
  }[];
  counts: {
    by_type: Record<string, ExportTypeCounts>;
    records: number;
    raw_events: number;
    deletion_events: number;
    failures: number;
  };
  blobs: {
    blossom_url: string | null;
    referenced: number;
    exported: number;
    missing: { sha256: string; reason: string }[];
  };
  secrets: {
    included: boolean;
    records: { d_tag: string; fields: string[]; included: boolean }[];
  };
};

const TYPE_LABELS: Record<string, string> = {
  bill: "Bills",
  biller: "Companies",
  btc: "Bitcoin wallets",
  budget: "Budget",
  cash: "Physical cash",
  credit: "Credit cards & loans",
  cypherlog_deleted: "Deleted CypherLog subscriptions",
  cypherlog_subscription: "CypherLog subscriptions",
  goal: "Goals",
  salary: "Paycheck",
  "settings/app": "App settings",
  "settings/bank": "Bank accounts",
  "settings/simplefin": "SimpleFIN connection",
  subscription_legacy: "Subscriptions (old format)",
};

export function exportTypeLabel(type: string): string {
  return TYPE_LABELS[type] ?? type;
}

function u16(b: Uint8Array, at: number): number {
  return b[at] | (b[at + 1] << 8);
}

function u32(b: Uint8Array, at: number): number {
  return (b[at] | (b[at + 1] << 8) | (b[at + 2] << 16) | (b[at + 3] << 24)) >>> 0;
}

/**
 * One entry of a zip written without compression (method STORE), as the export
 * is. Returns null when the entry is missing or compressed.
 */
export function readStoredZipEntry(zip: Uint8Array, name: string): Uint8Array | null {
  if (zip.length < 22) return null;
  const eocd = zip.length - 22;
  if (u32(zip, eocd) !== 0x06054b50) return null;
  const count = u16(zip, eocd + 10);
  let p = u32(zip, eocd + 16);
  const decoder = new TextDecoder();
  for (let i = 0; i < count; i += 1) {
    if (u32(zip, p) !== 0x02014b50) return null;
    const method = u16(zip, p + 10);
    const size = u32(zip, p + 20);
    const nameLen = u16(zip, p + 28);
    const extraLen = u16(zip, p + 30);
    const commentLen = u16(zip, p + 32);
    const local = u32(zip, p + 42);
    const entryName = decoder.decode(zip.subarray(p + 46, p + 46 + nameLen));
    if (entryName === name) {
      if (method !== 0 || u32(zip, local) !== 0x04034b50) return null;
      const dataAt = local + 30 + u16(zip, local + 26) + u16(zip, local + 28);
      return zip.subarray(dataAt, dataAt + size);
    }
    p += 46 + nameLen + extraLen + commentLen;
  }
  return null;
}

export function readExportManifest(zip: Uint8Array): ExportManifest | null {
  const bytes = readStoredZipEntry(zip, "manifest.json");
  if (!bytes) return null;
  try {
    return JSON.parse(new TextDecoder().decode(bytes)) as ExportManifest;
  } catch {
    return null;
  }
}

/** Hand bytes to the browser as a file download. */
export function saveDownload(buffer: ArrayBuffer, fileName: string) {
  const url = URL.createObjectURL(new Blob([buffer], { type: "application/zip" }));
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = fileName;
  anchor.rel = "noopener";
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  // Give the browser time to start the download before freeing the bytes.
  window.setTimeout(() => URL.revokeObjectURL(url), 60_000);
}
