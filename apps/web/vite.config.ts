/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// In development the API runs on 8787 (`cargo run -p supersync-server -- serve`); proxying keeps the
// session cookie same-origin, exactly as in production where the server also serves this app.
export default defineConfig({
  plugins: [react()],
  server: { proxy: { '/api': 'http://127.0.0.1:8787' } },
  build: {
    sourcemap: false,
    // Viewer libraries are lazy chunks; mermaid and pdf.js are large by nature.
    chunkSizeWarningLimit: 1500,
  },
  // Vitest stubs CSS by default; the contrast test needs the real tokens.
  test: { environment: 'jsdom', css: { include: [/(tokens|content)\.css/] } },
});
