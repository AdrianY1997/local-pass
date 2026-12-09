import { describe, expect, it } from "vitest";
import { formatBytes, isValidSiteName, shortId, zipValidationMessage } from "./validation";

describe("isValidSiteName", () => {
  it.each(["a", "demo", "app-1", "site-123", "a".repeat(63)])("accepts %s", (value) => {
    expect(isValidSiteName(value)).toBe(true);
  });

  it.each(["", "-demo", "demo-", "Demo", "demo.site", "demo/site", "a".repeat(64), "two words"])("rejects %s", (value) => {
    expect(isValidSiteName(value)).toBe(false);
  });
});

describe("ZIP validation", () => {
  it("requires a file", () => {
    expect(zipValidationMessage(null)).toContain("Selecciona");
  });

  it("rejects non-ZIP files", () => {
    const file = new File(["hello"], "index.html", { type: "text/html" });
    expect(zipValidationMessage(file)).toContain("extensión .zip");
  });

  it("accepts a small ZIP candidate", () => {
    const file = new File(["zip"], "release.zip", { type: "application/zip" });
    expect(zipValidationMessage(file)).toBeNull();
  });
});

describe("display helpers", () => {
  it("formats byte sizes", () => {
    expect(formatBytes(1024)).toBe("1.0 KB");
    expect(formatBytes(1024 * 1024)).toBe("1.0 MB");
  });

  it("shortens long release identifiers", () => {
    expect(shortId("1234567890abcdef", 4)).toBe("1234…cdef");
  });
});
