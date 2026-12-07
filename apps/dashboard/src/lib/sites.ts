import { isValidSiteName } from "./validation";

const STORAGE_KEY = "local-paas.known-sites.v1";

export function readKnownSites(): string[] {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    if (!value) return [];
    const parsed: unknown = JSON.parse(value);
    if (!Array.isArray(parsed)) return [];
    return [...new Set(parsed.filter((site): site is string =>
      typeof site === "string" && isValidSiteName(site)
    ))].slice(0, 100);
  } catch {
    return [];
  }
}

export function writeKnownSites(sites: string[]): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(sites.slice(0, 100)));
  } catch {
    // The dashboard still works if browser storage is unavailable.
  }
}
