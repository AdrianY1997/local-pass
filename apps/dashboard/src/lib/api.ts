import { isValidSiteName } from "./validation";

export interface HealthResponse {
  status: string;
}

export interface DeploymentHistory {
  site: string;
  current: string;
  releases: string[];
}

export interface DeployResponse {
  site: string;
  release: string;
  url: string;
}

export interface RollbackResponse {
  site: string;
  current: string;
}

export interface Project {
  slug: string;
  display_name: string | null;
  description: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
  status: "active" | "offline";
  current_release: string | null;
  release_count: number;
  used_bytes: number;
  url: string | null;
}

export interface ProjectPageResponse {
  items: Project[];
  pagination: { limit: number; next_cursor: string | null };
}

export interface ProjectMetadataPatch {
  display_name?: string;
  description?: string;
}

export class ApiError extends Error {
  constructor(
    message: string,
    public readonly status: number,
    public readonly responseText = ""
  ) {
    super(message);
    this.name = "ApiError";
  }
}

// Fixed same-origin transport prefix. Never send an admin token to an arbitrary URL.
const API_BASE = "/api";
const GATEWAY_BASE = import.meta.env.VITE_GATEWAY_BASE_URL || "http://127.0.0.1:8081";

async function request<T>(
  path: string,
  token: string,
  init: RequestInit = {},
  requiresAuth = true
): Promise<T> {
  const controller = new AbortController();
  const timeout = globalThis.setTimeout(() => controller.abort(), 30_000);
  const headers = new Headers(init.headers);

  if (requiresAuth && token) headers.set("Authorization", "Bearer " + token);

  try {
    const response = await fetch(API_BASE + path, {
      ...init,
      headers,
      cache: "no-store",
      redirect: "error",
      signal: controller.signal
    });
    const body = await response.text();

    if (!response.ok) {
      const message = body.trim() || response.statusText || "Error del servidor";
      throw new ApiError(message, response.status, body);
    }

    if (!body) return undefined as T;

    try {
      return JSON.parse(body) as T;
    } catch {
      throw new ApiError("La API devolvió una respuesta que no es JSON.", response.status, body);
    }
  } catch (error) {
    if (error instanceof ApiError) throw error;
    if (error instanceof DOMException && error.name === "AbortError") {
      throw new ApiError("La solicitud agotó el tiempo de espera.", 0);
    }
    throw error;
  } finally {
    globalThis.clearTimeout(timeout);
  }
}

export function sitePublicUrl(site: string): string {
  try {
    const url = new URL(GATEWAY_BASE);
    url.hostname = site + ".localhost";
    url.pathname = "/";
    url.search = "";
    url.hash = "";
    return url.toString();
  } catch {
    return "http://" + site + ".localhost:8081/";
  }
}

export function createApi(token: string) {
  return {
    health: () => request<HealthResponse>("/health", "", {}, false),
    listProjects: (cursor: string | null = null, limit = 25) => {
      const params = new URLSearchParams({ limit: String(limit) });
      if (cursor !== null) {
        if (!isValidSiteName(cursor)) throw new Error("Cursor no válido.");
        params.set("cursor", cursor);
      }
      return request<ProjectPageResponse>("/api/v1/projects?" + params.toString(), token);
    },
    getProject: (site: string) => {
      if (!isValidSiteName(site)) throw new Error("Nombre de sitio no válido.");
      return request<{ project: Project }>("/api/v1/projects/" + encodeURIComponent(site), token);
    },
    updateProject: (site: string, patch: ProjectMetadataPatch) => {
      if (!isValidSiteName(site)) throw new Error("Nombre de sitio no válido.");
      return request<{ project: Project }>("/api/v1/projects/" + encodeURIComponent(site), token, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(patch)
      });
    },
    history: (site: string) => {
      if (!isValidSiteName(site)) throw new Error("Nombre de sitio no válido.");
      return request<DeploymentHistory>("/sites/" + encodeURIComponent(site) + "/deployments", token);
    },
    deploy: (site: string, file: File) => {
      if (!isValidSiteName(site)) throw new Error("Nombre de sitio no válido.");
      return request<DeployResponse>(
        "/sites/" + encodeURIComponent(site) + "/deployments",
        token,
        {
          method: "POST",
          headers: { "Content-Type": "application/zip" },
          body: file
        }
      );
    },
    rollback: (site: string, release: string) => {
      if (!isValidSiteName(site)) throw new Error("Nombre de sitio no válido.");
      return request<RollbackResponse>(
        "/sites/" + encodeURIComponent(site) + "/rollback/" + encodeURIComponent(release),
        token,
        { method: "POST" }
      );
    }
  };
}

export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 401) return "El token no es válido o la sesión expiró.";
    if (error.status === 404) return "No se encontró el sitio o la versión solicitada.";
    if (error.status === 400) return error.message;
    if (error.status === 429) return "Demasiadas solicitudes. Espera antes de volver a consultar.";
    if (error.status === 503) return "El servidor alcanzó el límite de operaciones simultáneas. Espera un momento y vuelve a consultar.";
    if (error.status >= 500) return "El servidor no pudo completar la operación.";
    if (error.status === 0) return error.message;
    return error.message;
  }
  if (error instanceof TypeError) return "No se pudo conectar con la API local.";
  if (error instanceof Error) return error.message;
  return "No se pudo completar la operación.";
}

export function isNotFound(error: unknown): boolean {
  return error instanceof ApiError && error.status === 404;
}

export function isUnauthorized(error: unknown): boolean {
  return error instanceof ApiError && error.status === 401;
}
