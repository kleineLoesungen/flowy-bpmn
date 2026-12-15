import { defineConfig, type ProxyOptions } from 'vite';

/**
 * Development only: stands in for the gateway. It forwards the APIs to locally
 * running services and adds the identity headers Caddy and the directory would
 * set after the login. Never part of the built app.
 */
const devIdentity = {
  'x-user-id': process.env.FLOWY_DEV_USER ?? 'dev',
  'x-user-admin': process.env.FLOWY_DEV_ADMIN ?? 'true',
  'x-user-roles': process.env.FLOWY_DEV_ROLES ?? 'everyone',
};

const storeProxy: ProxyOptions = {
  target: process.env.FLOWY_STORE_URL ?? 'http://localhost:8080',
  rewrite: (path) => path.replace(/^\/api\/store/, ''),
  headers: devIdentity,
};

const directoryProxy: ProxyOptions = {
  target: process.env.FLOWY_DIRECTORY_URL ?? 'http://localhost:8081',
  rewrite: (path) => path.replace(/^\/api/, ''),
  headers: devIdentity,
};

const engineProxy: ProxyOptions = {
  target: process.env.FLOWY_ENGINE_URL ?? 'http://localhost:8082',
  rewrite: (path) => path.replace(/^\/api\/engine/, ''),
  headers: devIdentity,
};

const notifyProxy: ProxyOptions = {
  target: process.env.FLOWY_NOTIFY_URL ?? 'http://localhost:8083',
  rewrite: (path) => path.replace(/^\/api/, ''),
  headers: devIdentity,
};

const exporterProxy: ProxyOptions = {
  target: process.env.FLOWY_EXPORTER_URL ?? 'http://localhost:8086',
  rewrite: (path) => path.replace(/^\/api\/exporter/, ''),
  headers: devIdentity,
};

const keysProxy: ProxyOptions = {
  target: process.env.FLOWY_KEYS_URL ?? 'http://localhost:8084',
  rewrite: (path) => path.replace(/^\/api/, ''),
  headers: devIdentity,
};

const proxy = {
  '/api/store': storeProxy,
  '/api/directory': directoryProxy,
  '/api/engine': engineProxy,
  '/api/exporter': exporterProxy,
  '/api/notify': notifyProxy,
  '/api/keys': keysProxy,
};

export default defineConfig({
  server: { proxy },
  preview: { proxy },
  build: {
    // bpmn-js alone is about 550 kB; splitting it would not make the first load faster.
    chunkSizeWarningLimit: 1000,
  },
});
