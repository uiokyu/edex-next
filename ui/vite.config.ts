import { defineConfig } from 'vite';

// `base: './'` matters: Tauri serves the built assets from a custom protocol,
// so absolute `/assets/...` URLs would 404 inside the webview.
export default defineConfig({
  base: './',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    sourcemap: true,
  },
  server: {
    port: 5173,
    strictPort: true,
  },
});
