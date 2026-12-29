/** Statement and paystub files, kept on the server beside the records they belong to. */
import { ApiError } from "./apiError";
import { send, sendForBlob } from "./server/http";
import { household, householdPath } from "./server/session";

/** Store a file; the answer is the hash a record points to it by. */
export async function uploadFile(file: File): Promise<string> {
  return (await send<{ sha256: string }>(householdPath("/files"), { raw: file })).sha256;
}

export async function downloadFile(sha256: string): Promise<Blob> {
  const path = household().records.filePath(sha256);
  if (!path) throw new ApiError(404, "This file wasn't in the import, or its record isn't saved yet.");
  return sendForBlob(path);
}

/** Hand a file to the browser to save or open. */
export function saveFile(blob: Blob, name: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}
