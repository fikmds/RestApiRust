import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

// Dashboard same-origin: di produksi backend Rust menyajikan frontend/dist
// dan /api dari origin yang sama. Proxy ini hanya untuk `npm run dev`.
export default defineConfig({
  plugins: [svelte()],
  server: {
    proxy: {
      '/api': 'http://127.0.0.1:3000',
    },
  },
  preview: {
    proxy: {
      '/api': 'http://127.0.0.1:3000',
    },
  },
});
