/// <reference types="vitest" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { resolve } from 'node:path';

const WINDOWS = ['main'] as const;

const TAURI_DEV_HOST = process.env.TAURI_DEV_HOST;
const entryHtml = (w: string) => `src/windows/${w}/index.html`;

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  resolve: {
    alias: { '@': resolve(__dirname, 'src') },
  },
  server: {
    host: TAURI_DEV_HOST || false,
    port: 1420,
    strictPort: true,
    hmr: TAURI_DEV_HOST ? { protocol: 'ws', host: TAURI_DEV_HOST, port: 1421 } : undefined,
    watch: { ignored: ['**/src-tauri/**'] },
  },
  optimizeDeps: {
    entries: WINDOWS.map(entryHtml),
  },
  test: {
    environment: 'happy-dom',
  },
  build: {
    target: 'esnext',
    rollupOptions: {
      input: Object.fromEntries(WINDOWS.map((w) => [w, resolve(__dirname, entryHtml(w))])),
    },
  },
});
