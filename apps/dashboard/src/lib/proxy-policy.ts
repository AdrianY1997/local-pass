export const UPSTREAM_ORIGIN = "http://127.0.0.1:8080";

// Check the original browser authority and origin before the fixed upstream rewrite.
// The backend still enforces its own Host/Origin and Bearer checks.
export function proxyRejection(host: string | undefined, origin: string | undefined, port: number): 421 | 403 | null {
  if (host !== "127.0.0.1:" + port && host !== "localhost:" + port) return 421;
  if (origin !== undefined && origin !== "http://" + host) return 403;
  return null;
}
