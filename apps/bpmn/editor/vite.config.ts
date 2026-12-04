import { defineConfig, type ProxyOptions } from 'vite';

/**
 * Development only: stands in for the gateway. It forwards /api/store to a
 * locally running Store and adds the identity headers Caddy would set after the
 * login. Never part of the built app.
 */
const storeProxy: ProxyOptions = {
  target: process.env.FLOWY_STORE_URL ?? 'http://localhost:8080',
  rewrite: (path) => path.replace(/^\/api\/store/, ''),
  headers: {
    'x-user-id': process.env.FLOWY_DEV_USER ?? 'dev',
    'x-user-groups': process.env.FLOWY_DEV_GROUPS ?? 'flowy-admins',
  },
};

export default defineConfig({
  server: { proxy: { '/api/store': storeProxy } },
  preview: { proxy: { '/api/store': storeProxy } },
  build: {
    // bpmn-js alone is about 550 kB; splitting it would not make the first load faster.
    chunkSizeWarningLimit: 1000,
  },
});
