/// <reference types="vitest/config" />
import { fileURLToPath } from 'node:url';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';
import { configDefaults } from 'vitest/config';
import { XTERM_PACKAGES, xtermUnderFrozenPrototype } from './build/frozenPrototype.ts';
import packageJson from './package.json' with { type: 'json' };

const source = fileURLToPath(new URL('./src', import.meta.url));
// Error texts are shared with the command line tool; cm-proto owns them.
const errorCatalogs = fileURLToPath(new URL('../../crates/cm-proto/locales', import.meta.url));
// Where a slash command lands: the daemon sorts a phone's by the same table.
const slashRoutes = fileURLToPath(
  new URL('../../crates/cm-daemon/src/remote/api/slash_routes.json', import.meta.url),
);
// What a command's words say members can change: the phone's core reads the same table.
const commandRisk = fileURLToPath(
  new URL('../../crates/cm-crew-news/command_risk.json', import.meta.url),
);
// Each kind of crew news as the daemon says it, which the phone's core is tested by too.
const newsLines = fileURLToPath(
  new URL('../../crates/cm-crew-news/newsLines.json', import.meta.url),
);

export default defineConfig({
  plugins: [react(), xtermUnderFrozenPrototype()],
  // Served as they are, so the plugin above sees them in development too.
  optimizeDeps: { exclude: XTERM_PACKAGES },
  define: {
    __APP_VERSION__: JSON.stringify(packageJson.version),
  },
  resolve: {
    alias: {
      '@': source,
      '@errors': errorCatalogs,
      '@slashRoutes': slashRoutes,
      '@commandRisk': commandRisk,
      '@newsLines': newsLines,
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    fs: { allow: ['.', errorCatalogs, slashRoutes, commandRisk, newsLines] },
  },
  build: {
    target: 'safari18',
    // Each Linux window of Claude Desktop is a window of its own that loads desktop.html; voice
    // input's floating capsule loads capsule.html.
    rolldownOptions: {
      input: {
        main: fileURLToPath(new URL('./index.html', import.meta.url)),
        desktop: fileURLToPath(new URL('./desktop.html', import.meta.url)),
        capsule: fileURLToPath(new URL('./capsule.html', import.meta.url)),
      },
    },
  },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    restoreMocks: true,
    // The plugin's own tests run under `claude plugin test`, not here.
    exclude: [...configDefaults.exclude, 'guest/**'],
    // Styles stay out of the tests, but a test may read a stylesheet's text, as for contrast.
    css: { include: [/\.css\?raw$/], modules: { classNameStrategy: 'non-scoped' } },
  },
});
