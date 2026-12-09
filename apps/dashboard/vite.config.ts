import { defineConfig, type Plugin, type ProxyOptions } from "vite";
import react from "@vitejs/plugin-react";
import { proxyRejection, UPSTREAM_ORIGIN } from "./src/lib/proxy-policy";

const apiPattern = "^/api(?:/|\\?|$)";

function localApiGuard(): Plugin {
  function install(server: { middlewares: { use: (handler: import("vite").Connect.NextHandleFunction) => unknown } }, port: number) {
    server.middlewares.use((req, res, next) => {
      if (!new RegExp(apiPattern).test(req.url ?? "")) return next();
      const rejection = proxyRejection(req.headers.host, req.headers.origin, port);
      if (rejection) {
        res.statusCode = rejection;
        res.setHeader("Cache-Control", "no-store");
        res.end("Local API proxy rejected the request.");
        return;
      }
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
      rewrite: (path) => path.replace(/^\/api/, ""),
      configure(proxy) {
        proxy.on("proxyReq", (proxyReq, req) => {
          // The browser origin was validated by middleware before rewriting.
          if (req.headers.origin !== undefined) proxyReq.setHeader("Origin", UPSTREAM_ORIGIN);
        });
      }
    }
  };
}

export default defineConfig({
  plugins: [localApiGuard(), react()],
  server: { host: "127.0.0.1", port: 5173, strictPort: true, cors: false, proxy: apiProxy() },
  preview: { host: "127.0.0.1", port: 4173, strictPort: true, cors: false, proxy: apiProxy() }
});
