import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The gateway runs in the `dev` container; Studio reaches it through this proxy,
// so the browser sees one origin and no CORS is needed.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { "@": path.resolve(import.meta.dirname, "src") } },
  server: {
    port: 5173,
    proxy: {
      "/v1": "http://dev:8088",
      "/docs": "http://dev:8088",
      // The MCP transport accepts loopback hosts only: the agent's own Host is kept.
      "/mcp": { target: "http://dev:8088", changeOrigin: false },
    },
  },
  test: { environment: "jsdom", setupFiles: ["src/app/test-setup.ts"] },
});
