import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";

const port = Number(process.env.VITE_PORT) || 1420;

/**
 * The enforced production policy, read out of `tauri.conf.json`
 * (`app.security.csp`) so the report-only copy below cannot drift from it.
 */
function productionCsp(): string {
  const conf = JSON.parse(
    readFileSync(fileURLToPath(new URL("../tauri.conf.json", import.meta.url)), "utf8"),
  ) as { app: { security: { csp: Record<string, string | string[]> } } };
  return Object.entries(conf.app.security.csp)
    .map(([directive, sources]) => `${directive} ${Array.isArray(sources) ? sources.join(" ") : sources}`)
    .join("; ");
}

export default defineConfig({
  plugins: [react()],

  resolve: {
    alias: {
      "@core": fileURLToPath(new URL("./src/core", import.meta.url)),
      "@shared": fileURLToPath(new URL("./src/shared", import.meta.url)),
      "@standard": fileURLToPath(new URL("./src/ui/standard", import.meta.url)),
      "@aurora": fileURLToPath(new URL("./src/ui/aurora", import.meta.url)),
      "@nebula": fileURLToPath(new URL("./src/ui/nebula", import.meta.url)),
      "@ui": fileURLToPath(new URL("./src/ui", import.meta.url)),
    },
  },

  // Prevent Vite from clearing the terminal so Tauri logs stay visible.
  clearScreen: false,

  server: {
    port,
    strictPort: true,
    // Report-only copy of the production Content-Security-Policy.
    //
    // Tauri enforces `app.security.csp` only on the bundled app: under
    // `tauri dev` the page comes from this dev server and gets no policy from
    // Tauri at all (`devCsp` included). Serving the same policy here as
    // report-only makes the webview log every violation (and fire
    // `securitypolicyviolation`) WITHOUT blocking anything, so a new feature
    // that would break in a release build shows up in the dev console first.
    // Expect one report for Vite's own inline React-refresh preamble, which
    // does not exist in the production build. See docs/securite-tauri.md.
    headers: {
      "Content-Security-Policy-Report-Only": productionCsp(),
    },
    host: true,
    hmr: {
      // On Android devices, "localhost" resolves to the device itself.
      // Use the dev machine's LAN IP so HMR WebSocket can connect.
      host: process.env.TAURI_DEV_HOST || "localhost",
    },
  },

  // These deps are only reached through lazily-imported LiveDoc components,
  // so Vite's dependency scanner doesn't see them at startup. It then fails
  // to resolve them on first navigation ("Failed to resolve import
  // 'chart.js' ...") and re-optimizes + reloads the page. Pre-declaring them
  // here makes Vite bundle them up front, so the error and reload go away.
  optimizeDeps: {
    include: [
      "chart.js",
      "dayjs",
      "dayjs/plugin/relativeTime",
      "three",
      "three/examples/jsm/controls/OrbitControls.js",
      "three/examples/jsm/loaders/GLTFLoader.js",
    ],
  },

  // Expose TAURI_* env variables to client code.
  envPrefix: ["VITE_", "TAURI_"],

  build: {
    // Tauri uses Chromium on Windows/Linux/Android and WebKit on macOS/iOS.
    target: "esnext",
    // Tauri ships with Chromium-based WebViews on Windows/Linux/Android
    // and WKWebView on macOS/iOS.  All current WebViews understand the
    // unprefixed `backdrop-filter`, but older WKWebView still requires
    // the `-webkit-` prefix, so source CSS keeps both forms.  Important:
    // when both declarations have identical values, esbuild dedupes them
    // and keeps only the LAST one in source order.  All paired
    // declarations in this codebase are written as `-webkit-...` first,
    // unprefixed second so esbuild always preserves the standard
    // property (Android Chromium WebView rejects `-webkit-backdrop-filter`
    // as invalid and silently drops it).
    cssTarget: ["chrome108", "safari15"],
    minify: !process.env.TAURI_DEBUG ? "esbuild" : false,
    sourcemap: !!process.env.TAURI_DEBUG,
    // The default 500 kB is written for pages fetched over a network, where a
    // big chunk is a slow first paint. This bundle is read from the app's own
    // files, and the two chunks past 500 kB - the Nebula pack (~720 kB) and the
    // live-document editor (~1.4 MB) - are already loaded only when used. The
    // limit sits just above them, so anything that grows past them still says so.
    chunkSizeWarningLimit: 1500,
  },
});
