import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  server: {
    port: 5173,
    proxy: {
      '/api': 'http://127.0.0.1:9800',
      '/healthz': 'http://127.0.0.1:9800',
    },
  },
  build: {
    target: 'es2022',
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (/\/node_modules\/(?:react|react-dom|scheduler)\//.test(id)) {
            return 'react-runtime';
          }
          if (
            id.includes('/src/lib/liquid-glass/upstream/') ||
            id.includes('/node_modules/@ui-sdk/')
          ) {
            return 'liquid-glass';
          }
        },
      },
    },
  },
});
