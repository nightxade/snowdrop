// @ts-check
import { existsSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import js from '@eslint/js';
import prettier from 'eslint-config-prettier';
import { createTypeScriptImportResolver } from 'eslint-import-resolver-typescript';
import importX from 'eslint-plugin-import-x';
import reactHooks from 'eslint-plugin-react-hooks';
import globals from 'globals';
import tseslint from 'typescript-eslint';

const root = path.dirname(fileURLToPath(import.meta.url));
const src = (/** @type {string} */ p) => path.join(root, 'src', p);

/**
 * Feature folders under ui/features. Planned ones are listed explicitly so the
 * boundary rules exist before the folders do; any extra folder is picked up.
 */
const featuresDir = src('ui/features');
const features = [
  ...new Set([
    'rail',
    'sidebar',
    'chat',
    'members',
    'settings',
    'switcher',
    'onboarding',
    'spaces',
    ...(existsSync(featuresDir)
      ? readdirSync(featuresDir, { withFileTypes: true })
          .filter((d) => d.isDirectory())
          .map((d) => d.name)
      : []),
  ]),
];

/**
 * Every source file outside a given backend adapter folder. Add a new
 * adapter's folder here (and register it in src/app/backends.ts).
 */
const adapterZones = ['mock', 'signal-cli'].map((adapter) => ({
  target: [
    src('*.{ts,tsx}'),
    src('ui/**'),
    src('test/**'),
    src('core/!(backend)/**'),
    src('core/backend/*.ts'),
    src(`core/backend/!(${adapter})/**`),
  ],
  from: src(`core/backend/${adapter}`),
  message: 'Backend adapters may only be imported by the composition root (src/app).',
}));

/** Architecture boundaries from docs/agents/ARCHITECTURE.md, "Layers and dependency rules". Applies to all source files. */
const boundaryZones = [
  {
    target: src('core'),
    from: [src('ui'), src('app')],
    message: 'core/ must not depend on ui/ or app/.',
  },
  {
    target: src('core/domain'),
    from: src('core'),
    except: ['./domain'],
    message: 'core/domain is the leaf layer and must not import other core modules.',
  },
  {
    target: src('core/lib'),
    from: src('core'),
    except: ['./lib'],
    message: 'core/lib is a leaf utility layer and must not import other core modules.',
  },
  {
    target: src('ui/primitives'),
    from: [src('ui/features'), src('core'), src('app')],
    message: 'ui/primitives are pure presentational components.',
  },
  {
    target: src('ui/hooks'),
    from: [src('ui/features'), src('ui/plugins')],
    message: 'ui/hooks sit below features and plugins: they must not import them.',
  },
  {
    target: src('ui/plugins'),
    from: src('ui/features/**'),
    except: [src('ui/features/*/index.{ts,tsx}')],
    message: 'ui/plugins may use a feature only through its index.ts.',
  },
  ...features.map((feature) => ({
    target: src(`ui/features/${feature}/**`),
    from: src('ui/features/**'),
    except: [src(`ui/features/${feature}/**`), src('ui/features/*/index.{ts,tsx}')],
    message: 'Import another feature only through its index.ts.',
  })),
];

/**
 * The desktop platform layer (src/platform): only the composition root uses
 * it, and it sits beside core (it may implement core contracts, e.g. the
 * signal-cli transport), never above the UI.
 */
const platformZones = [
  {
    target: [src('*.{ts,tsx}'), src('ui/**'), src('core/**'), src('test/**')],
    from: src('platform'),
    message: 'src/platform is wired up by the composition root (src/app) only.',
  },
  {
    target: src('platform'),
    from: [src('ui'), src('app')],
    message: 'src/platform must not depend on ui/ or app/.',
  },
];

/** `@tauri-apps/*` stays inside src/platform/tauri (the browser build never loads it). */
const TAURI_IMPORTS = {
  group: ['@tauri-apps/*'],
  message: 'Tauri APIs are only used in src/platform/tauri (behind isTauri()).',
};

/**
 * Production-only boundaries (tests may boot the whole app): built-in plugins
 * reach the app through AppServices / PluginContext, never the composition root.
 */
const appZones = [
  {
    target: src('ui/plugins'),
    from: src('app'),
    message: 'ui/plugins must not import the composition root (use PluginContext).',
  },
];

/**
 * Production-only layering inside core (tests may build fixtures from any
 * layer): the backend contract sits below stores and persistence, so shared
 * types live in core/backend or core/lib, never the other way round.
 */
const coreZones = [
  {
    target: src('core/backend'),
    from: [src('core/stores'), src('core/persistence')],
    message:
      'core/backend must not import core/stores or core/persistence (put shared types in core/backend or core/lib).',
  },
];

/** Stores and persistence may name backend types, but never load backend code. */
const BACKEND_VALUES = {
  group: ['@/core/backend', '@/core/backend/*'],
  allowTypeImports: true,
  message: 'core/stores and core/persistence may only use `import type` from core/backend.',
};

const NO_DEFAULT_EXPORT = {
  selector: 'ExportDefaultDeclaration',
  message: 'Use named exports only.',
};

/**
 * A failure is never dropped without saying why: use `ignore(error, reason)` or
 * `.catch(ignored(reason))` from '@/core/lib' (debug log, no personal data).
 */
const SILENT_CATCH_MESSAGE =
  "Don't swallow a failure silently: use ignore(error, 'reason') or .catch(ignored('reason')) from '@/core/lib'.";
const CATCH_HANDLER = "CallExpression[callee.property.name='catch'] > :function";
// `.then(ok, onRejected)`: the second argument is a rejection handler too.
const THEN_REJECTION = "CallExpression[callee.property.name='then'] > :function:nth-child(2)";
const SILENT_CATCHES = [
  { selector: 'CatchClause > BlockStatement[body.length=0]', message: SILENT_CATCH_MESSAGE },
  ...[CATCH_HANDLER, THEN_REJECTION].flatMap((handler) => [
    {
      // Any parameters, nothing in the body.
      selector: `${handler}[body.type='BlockStatement'][body.body.length=0]`,
      message: SILENT_CATCH_MESSAGE,
    },
    {
      // Any parameters, a body that is just `undefined`, `null`, `false` or `void x`.
      selector: `${handler}[body.type='Identifier'][body.name='undefined']`,
      message: SILENT_CATCH_MESSAGE,
    },
    {
      selector: `${handler}[body.type='Literal']`,
      message: SILENT_CATCH_MESSAGE,
    },
    {
      selector: `${handler}[body.type='UnaryExpression'][body.operator='void']`,
      message: SILENT_CATCH_MESSAGE,
    },
  ]),
];

export default tseslint.config(
  {
    ignores: [
      'native/target/**',
      'dist',
      'dist-journey',
      'coverage',
      'node_modules',
      'src-tauri/target',
      'src-tauri/gen',
      'src/test/lint-fixtures/**',
    ],
  },
  {
    extends: [js.configs.recommended, ...tseslint.configs.strictTypeChecked],
    files: ['**/*.{ts,tsx}'],
    languageOptions: {
      ecmaVersion: 2023,
      globals: globals.browser,
      parserOptions: {
        // TypeScript's project service resolves each file through the
        // solution-style root to the tsconfig that includes it, so lint sees
        // the same strict flags as tsc (e.g. noUncheckedIndexedAccess).
        projectService: true,
        tsconfigRootDir: root,
      },
    },
    plugins: {
      'react-hooks': reactHooks,
      'import-x': importX,
    },
    settings: {
      'import-x/resolver-next': [
        createTypeScriptImportResolver({ project: './tsconfig.app.json' }),
      ],
    },
    rules: {
      ...reactHooks.configs.recommended.rules,
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/consistent-type-imports': ['error', { fixStyle: 'inline-type-imports' }],
      '@typescript-eslint/restrict-template-expressions': ['error', { allowNumber: true }],
      '@typescript-eslint/no-unused-vars': [
        'error',
        { argsIgnorePattern: '^_', varsIgnorePattern: '^_' },
      ],
      'no-restricted-syntax': ['error', NO_DEFAULT_EXPORT, ...SILENT_CATCHES],
      'import-x/no-cycle': 'error',
      'import-x/no-restricted-paths': [
        'error',
        { zones: [...boundaryZones, ...platformZones, ...adapterZones, ...appZones, ...coreZones] },
      ],
    },
  },
  {
    files: ['src/**/*.{ts,tsx}'],
    ignores: ['src/platform/tauri/**'],
    rules: { 'no-restricted-imports': ['error', { patterns: [TAURI_IMPORTS] }] },
  },
  {
    // core/ is React-free so plugins and services can run headless.
    files: ['src/core/**/*.{ts,tsx}'],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          paths: [
            { name: 'react', message: 'core/ must not import React.' },
            { name: 'react-dom', message: 'core/ must not import React.' },
            { name: 'zustand', message: "Use 'zustand/vanilla' in core/." },
          ],
          patterns: [
            { group: ['react/*', 'react-dom/*'], message: 'core/ must not import React.' },
            {
              group: ['zustand/react', 'zustand/traditional'],
              message: 'core/ must be React-free.',
            },
            TAURI_IMPORTS,
          ],
        },
      ],
    },
  },
  {
    files: ['src/core/stores/**/*.{ts,tsx}', 'src/core/persistence/**/*.{ts,tsx}'],
    ignores: ['src/**/*.test.{ts,tsx}'],
    rules: {
      '@typescript-eslint/no-restricted-imports': ['error', { patterns: [BACKEND_VALUES] }],
    },
  },
  {
    // Tests may reach for the mock adapter directly; all other boundaries still apply.
    files: ['src/**/*.test.{ts,tsx}', 'src/test/**/*.{ts,tsx}'],
    rules: {
      'import-x/no-restricted-paths': ['error', { zones: [...boundaryZones, ...platformZones] }],
      '@typescript-eslint/no-non-null-assertion': 'off',
      // Tests may swallow on purpose (a promise they assert about elsewhere).
      'no-restricted-syntax': ['error', NO_DEFAULT_EXPORT],
    },
  },
  {
    files: ['vite.config.ts', 'eslint.config.js', 'native/oracle/vitest.config.ts'],
    languageOptions: { globals: globals.node },
    rules: { 'no-restricted-syntax': 'off' },
  },
  {
    // Scripts that record what the app's code answers, to odd input on purpose.
    files: ['native/oracle/**/*.ts'],
    rules: {
      '@typescript-eslint/no-non-null-assertion': 'off',
      '@typescript-eslint/no-dynamic-delete': 'off',
      '@typescript-eslint/no-misused-spread': 'off',
      '@typescript-eslint/unbound-method': 'off',
    },
  },
  {
    files: ['**/*.js'],
    extends: [tseslint.configs.disableTypeChecked],
  },
  prettier,
);
