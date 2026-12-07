export const MAX_ZIP_BYTES = 32 * 1024 * 1024;

export function isValidSiteName(value: string): boolean {
  return /^(?=.{1,63}$)[a-z0-9]+(?:-[a-z0-9]+)*$/.test(value);
}

export function zipValidationMessage(file: File | null): string | null {
  if (!file) return "Selecciona un archivo ZIP.";
  if (!file.name.toLowerCase().endsWith(".zip")) return "El archivo debe tener extensión .zip.";
  if (file.size === 0) return "El archivo está vacío.";
  if (file.size > MAX_ZIP_BYTES) return "El ZIP supera el límite de 32 MiB.";
  return null;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return bytes + " B";
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KB";
  return (bytes / (1024 * 1024)).toFixed(1) + " MB";
}

export function shortId(value: string, visible = 8): string {
  return value.length > visible * 2 + 3
    ? value.slice(0, visible) + "…" + value.slice(-visible)
    : value;
}
