import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The oldest system webviews we support: WebView2 on Windows 10, WebKit on macOS 12.
const webviews = ["chrome105", "safari15"];

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: webviews,
    cssTarget: webviews,
  },
  test: {
    environment: "jsdom",
    setupFiles: ["src/test/setup.ts"],
    testTimeout: 15_000,
    coverage: {
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      exclude: [
        "src/**/*.test.{ts,tsx}",
        "src/**/*.d.ts",
        "src/test/**",
        "src/engine/mock/**",
        "src/main.tsx",
        "src/engine/tauri.ts",
      ],
      reporter: ["text-summary", "json-summary"],
      reportsDirectory: "../../target/ui-coverage",
    },
  },
});
