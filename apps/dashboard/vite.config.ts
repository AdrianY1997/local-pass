import { defineConfig, type Plugin, type ProxyOptions, type ViteDevServer, type PreviewServer } from "vite";
import react from "@vitejs/plugin-react";
import { proxyRejection, UPSTREAM_ORIGIN } from "./src/lib/proxy-policy";

const apiPattern = "^/api(?:/|\\?|$)";
const apiRoute = new RegExp(apiPattern);

function localApiGuard(): Plugin {
  function install(server: ViteDevServer | PreviewServer, port: number) {
    server.middlewares.use((req, res, next) => {
      if (!apiRoute.test(req.url ?? "")) return next();
      const rejection = proxyRejection(req.headers.host, req.headers.origin, port);
      // Node may normalize duplicate Host headers; reject ambiguity explicitly.
      const count = (name: string) => req.rawHeaders.filter((value, index) => index % 2 === 0 && value.toLowerCase() === name).length;
      const status = count("host") !== 1 ? 421 : count("origin") > 1 ? 403 : rejection;
      if (status) {
        res.statusCode = status;
        res.setHeader("Cache-Control", "no-store");
        res.end("Local API proxy rejected the request.");
        return;
      }
      // Only after validating the original Host and Origin, normalize for the fixed upstream.
      if (req.headers.origin !== undefined) req.headers.origin = UPSTREAM_ORIGIN;
      next();
    });
  }
  return {
    name: "local-api-origin-guard",
    configureServer(server) { install(server, 5173); },
    configurePreviewServer(server) { install(server, 4173); }
  };
}

function apiProxy(): Record<string, ProxyOptions> {
  return {
    [apiPattern]: {
      target: UPSTREAM_ORIGIN,
      changeOrigin: true,
      rewrite: (path) => path.replace(/^\/api/, "")
    }
  };
}

export default defineConfig({
  plugins: [localApiGuard(), react()],
  server: { host: "127.0.0.1", port: 5173, strictPort: true, cors: false, proxy: apiProxy() },
  preview: { host: "127.0.0.1", port: 4173, strictPort: true, cors: false, proxy: apiProxy() }
});
