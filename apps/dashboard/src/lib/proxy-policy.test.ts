import { describe, expect, it } from "vitest";
import { proxyRejection } from "./proxy-policy";

describe("dashboard proxy policy", () => {
  it.each([5173, 4173])("accepts only the exact local origin on port %s", (port) => {
    expect(proxyRejection("127.0.0.1:" + port, "http://127.0.0.1:" + port, port)).toBeNull();
    expect(proxyRejection("localhost:" + port, undefined, port)).toBeNull();
    expect(proxyRejection("localhost:" + port, "http://127.0.0.1:" + port, port)).toBe(403);
    expect(proxyRejection("localhost:" + port, "https://evil.example", port)).toBe(403);
    expect(proxyRejection("localhost:" + port, "null", port)).toBe(403);
    expect(proxyRejection("app.localhost:" + port, undefined, port)).toBe(421);
    expect(proxyRejection("evil.example:" + port, undefined, port)).toBe(421);
    expect(proxyRejection(undefined, undefined, port)).toBe(421);
  });
});
