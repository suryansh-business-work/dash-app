import { defineConfig } from 'vitest/config';

// Tests of the Real Estate portal's own pages (src/**/*.test.tsx), with the shared setup of @dashapp/platform-ui.
export default defineConfig({
  test: {
    environment: 'jsdom',
    globals: true,
    setupFiles: ['@dashapp/platform-ui/test/setup'],
    css: false,
  },
});
