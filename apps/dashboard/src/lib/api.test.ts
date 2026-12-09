import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, createApi } from "./api";

afterEach(() => vi.unstubAllGlobals());

function mockResponse(body: unknown, status = 200) {
  const fetchMock = vi.fn<(url: string, init: RequestInit) => Promise<Response>>().mockResolvedValue(new Response(JSON.stringify(body), { status }));
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

describe("catalog transport", () => {
  it("keeps the public health unauthenticated", async () => {
    const fetchMock = mockResponse({ status: "ok" });
    await createApi("test-token").health();
    const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/health");
    expect(new Headers(init.headers).has("Authorization")).toBe(false);
  });
  it("passes cursor and token to the versioned catalog through the proxy", async () => {
    const response = { items: [], pagination: { limit: 25, next_cursor: null } };
    const fetchMock = mockResponse(response);
    expect(await createApi("test-token").listProjects("alpha")).toEqual(response);
    const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/api/v1/projects?limit=25&cursor=alpha");
    expect(new Headers(init.headers).get("Authorization")).toBe("Bearer test-token");
    expect(init.redirect).toBe("error");
  });
  it("sends PATCH with an empty field intact to clear metadata", async () => {
    const fetchMock = mockResponse({ project: { slug: "demo" } });
    await createApi("test-token").updateProject("demo", { description: "" });
    const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/api/v1/projects/demo");
    expect(init.method).toBe("PATCH");
    expect(JSON.parse(String(init.body))).toEqual({ description: "" });
    expect(new Headers(init.headers).get("Content-Type")).toBe("application/json");
  });
  it("uses the project detail endpoint and preserves 401", async () => {
    const fetchMock = mockResponse({ error: "invalid token" }, 401);
    await expect(createApi("bad").getProject("demo")).rejects.toMatchObject({ status: 401, name: "ApiError" } satisfies Partial<ApiError>);
    expect(fetchMock.mock.calls[0]?.[0]).toBe("/api/api/v1/projects/demo");
  });
  it("does not send invalid slugs or cursors", () => {
    const fetchMock = mockResponse({});
    expect(() => createApi("test").getProject("../secret")).toThrow();
    expect(() => createApi("test").listProjects("../secret")).toThrow();
    expect(fetchMock).not.toHaveBeenCalled();
  });
});
