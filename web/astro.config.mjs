import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://leaguecloser.devx.ro',
  // Everything as its own file, so the server can forbid inline code. See tools/server/leaguecloser.devx.ro.conf.
  build: { inlineStylesheets: 'never', format: 'file' },
  vite: { build: { assetsInlineLimit: 0 } },
});
