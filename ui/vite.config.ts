import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { svelteTesting } from "@testing-library/svelte/vite";
// component tests opt in to jsdom per file with `// @vitest-environment jsdom`; pure tests stay in node
export default defineConfig({ plugins: [svelte(), svelteTesting()], clearScreen: false, server: { port: 5173, strictPort: true } });
