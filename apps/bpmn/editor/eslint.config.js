import js from '@eslint/js';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default tseslint.config(
  { ignores: ['dist'] },
  js.configs.recommended,
  ...tseslint.configs.strict,
  { languageOptions: { globals: globals.browser } },
  // Build scripts run in Node, not in the browser.
  { files: ['scripts/**'], languageOptions: { globals: globals.node } },
);
