import { defineConfig } from 'vite';

export default defineConfig({
  build: {
    // bpmn-js alone is about 550 kB; splitting it would not make the first load faster.
    chunkSizeWarningLimit: 800,
  },
});
