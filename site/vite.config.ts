import { defineConfig } from "vitest/config";

// Relative paths, because GitHub Pages serves the site under /disk-god/.
export default defineConfig({ base: "./", test: { environment: "jsdom" } });
