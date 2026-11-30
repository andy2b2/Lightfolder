import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],

  // Keep Rust errors visible in the terminal during "npm run tauri dev".
  clearScreen: false,
  server: {
    // Tauri looks for the UI on this exact port, so fail instead of picking another.
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },

  test: {
    environment: "jsdom",
    setupFiles: ["./src/test-setup.ts"],
  },
});
