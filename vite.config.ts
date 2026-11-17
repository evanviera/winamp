import { defineConfig, type Plugin } from "vite";
import fs from "node:fs";
import path from "node:path";

/**
 * Serves the butterchurn-presets collection as `/milkdrop/NNN.json` and
 * exposes its index as `virtual:milkdrop-presets`. Preset file names contain
 * characters (#, %, ...) that are awkward in URLs and imports, hence numbers.
 */
function milkdropPresets(): Plugin {
  const dir = path.resolve("node_modules/butterchurn-presets/presets/converted");
  const files = () =>
    fs
      .readdirSync(dir)
      .filter((f) => f.endsWith(".json"))
      .sort();
  const fileName = (i: number) => `${String(i).padStart(3, "0")}.json`;
  const id = "virtual:milkdrop-presets";
  return {
    name: "ytamp-milkdrop-presets",
    resolveId: (source) => (source === id ? "\0" + id : null),
    load(source) {
      if (source !== "\0" + id) return null;
      const index = files().map((f, i) => ({ name: f.slice(0, -5), url: `/milkdrop/${fileName(i)}` }));
      return `export default ${JSON.stringify(index)};`;
    },
    configureServer(server) {
      server.middlewares.use("/milkdrop/", (req, res, next) => {
        const m = /^\/(\d+)\.json$/.exec(req.url ?? "");
        const f = m ? files()[Number(m[1])] : undefined;
        if (!f) return next();
        res.setHeader("Content-Type", "application/json");
        fs.createReadStream(path.join(dir, f)).pipe(res);
      });
    },
    generateBundle() {
      files().forEach((f, i) =>
        this.emitFile({ type: "asset", fileName: `milkdrop/${fileName(i)}`, source: fs.readFileSync(path.join(dir, f)) }),
      );
    },
  };
}

// https://tauri.app/start/frontend/vite/
export default defineConfig({
  clearScreen: false,
  plugins: [milkdropPresets()],
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: "safari15",
    sourcemap: false,
    chunkSizeWarningLimit: 4000,
    // The AudioWorklet must load from a real file: the CSP blocks data: scripts.
    assetsInlineLimit: (file) => (file.endsWith("feedWorklet.js") ? false : undefined),
  },
});
