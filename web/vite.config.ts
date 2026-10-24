import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';

export default defineConfig({
  base: './',
  plugins: [preact()],
  build: { outDir: 'dist', emptyOutDir: true, target: 'es2020' },
  server: {
    proxy: { '/api': { target: 'http://127.0.0.1:47800', ws: true, changeOrigin: false } },
  },
  test: { include: ['src/**/*.test.ts'] },
});
