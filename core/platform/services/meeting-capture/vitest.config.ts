import { defineConfig } from 'vitest/config';

/** The worker's suites. No browser, no PulseAudio, no ffmpeg, no speech service: all four are faked at their edges. */
export default defineConfig({
  test: {
    globals: false,
    environment: 'node',
    include: ['test/**/*.test.ts'],
    setupFiles: ['test/helpers/quiet.ts'],
    coverage: {
      provider: 'v8',
      reportOnFailure: true,
      reporter: ['text-summary', 'text', 'lcov'],
      reportsDirectory: './coverage',
      include: ['src/**/*.ts'],
      // The entry point only wires things together.
      exclude: ['src/index.ts'],
    },
  },
});
