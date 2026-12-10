import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyFileHunksDecision,
  applyHunkDecision,
  buildUnifiedPatchFromFiles,
  buildWorkspaceTree,
  compactModelName,
  computeTotalDiffStats,
  formatInlineMarkdown,
  normalizeAppearance,
  renderMarkdownProse,
  resolveComposerPalette,
  runDeterministicBenchmarks,
  searchSymbolsBM25,
  validateWorkflowDraft,
} from './logic.mjs';

test('per-hunk accept and reject updates file content and total diff stats', () => {
  const files = [
    {
      path: 'src/usage/query.ts',
      originalContent: 'const x = 1;',
      content: 'const x = 2;\nconst y = 3;',
      hunks: [
        {
          id: 'h1',
          header: '@@ -1,1 +1,2 @@',
          status: 'pending',
          lines: [
            { kind: 'rem', text: 'const x = 1;' },
            { kind: 'add', text: 'const x = 2;' },
            { kind: 'add', text: 'const y = 3;' },
          ],
        },
      ],
    },
  ];

  assert.deepEqual(computeTotalDiffStats(files), { added: 2, removed: 1, pendingFiles: 1 });

  const rejected = applyHunkDecision(files, 'src/usage/query.ts', 'h1', 'rejected');
  assert.equal(rejected[0].content, 'const x = 1;');
  assert.deepEqual(computeTotalDiffStats(rejected), { added: 0, removed: 0, pendingFiles: 0 });

  const accepted = applyFileHunksDecision(files, 'src/usage/query.ts', 'accepted');
  assert.equal(accepted[0].content, 'const x = 2;\nconst y = 3;');
  assert.deepEqual(computeTotalDiffStats(accepted), { added: 0, removed: 0, pendingFiles: 0 });
});

test('workspace tree groups nested folders and pins changed files', () => {
  const paths = ['README.md', 'src/usage/query.ts', 'src/usage/dashboard.tsx', 'docs/brief.md'];
  const tree = buildWorkspaceTree(paths, new Set(['src/usage/query.ts']));
  assert.deepEqual(tree.changed, ['src/usage/query.ts']);
  assert.deepEqual(tree.rootFiles, ['README.md']);
  assert.equal(tree.folders.length, 2);
  assert.equal(tree.folders[1].name, 'src');
  assert.equal(tree.folders[1].count, 2);
});

test('composer palette resolves slash commands and @file mentions', () => {
  const cmds = [
    { cmd: '/diff', desc: 'Open diffs' },
    { cmd: '/preview', desc: 'Open live HTML preview' },
  ];
  const files = ['src/usage/query.ts', 'src/usage/dashboard.tsx'];

  const slash = resolveComposerPalette('/pr', cmds, files);
  assert.equal(slash.mode, 'slash');
  assert.equal(slash.items.length, 1);
  assert.equal(slash.items[0].value, '/preview');

  const at = resolveComposerPalette('inspect @dash', cmds, files);
  assert.equal(at.mode, 'at');
  assert.equal(at.items[0].value, 'src/usage/dashboard.tsx');
});

test('nested bold + inline code formats cleanly without stray backticks', () => {
  const html = formatInlineMarkdown('Open **`index.html`** and check `style.css`');
  assert.equal(
    html,
    'Open <strong><code class="cf-inline-code">index.html</code></strong> and check <code class="cf-inline-code">style.css</code>'
  );
});

test('compactModelName strips provider prefix and caps long model slugs', () => {
  assert.equal(compactModelName('nvidia/nemotron-3.5-super-vl-120b-a12b'), 'nemotron-3.5-super-vl-120…');
  assert.equal(compactModelName('anthropic/claude-sonnet-4-5'), 'claude-sonnet-4-5');
});

test('appearance preset normalization protects invalid values and keeps valid ones', () => {
  const fallback = normalizeAppearance({ theme: 'neon-garbage', accent: 'unknown', uiFont: 'comic' });
  assert.equal(fallback.theme, 'light');
  assert.equal(fallback.accent, 'ink');
  assert.equal(fallback.uiFont, 'jakarta');

  const custom = normalizeAppearance({ theme: 'slate', accent: 'indigo', uiFont: 'dmsans', monoFont: 'ibmplex', measure: 'wide', density: 'compact', sidebarWidth: '268px' });
  assert.equal(custom.theme, 'slate');
  assert.equal(custom.accent, 'indigo');
  assert.equal(custom.uiFont, 'dmsans');
  assert.equal(custom.monoFont, 'ibmplex');
  assert.equal(custom.measure, 'wide');
  assert.equal(custom.density, 'compact');
  assert.equal(custom.sidebarWidth, '268px');
});

test('BM25 symbol search ranks declaration files above secondary references', () => {
  const files = [
    { path: 'src/usage/dashboard.tsx', content: "import { exportUsageCsv } from './export';\nexport function UsageDashboard() { exportUsageCsv([]); }" },
    { path: 'src/usage/export.ts', content: 'export function exportUsageCsv(rows) {\n  return rows.join(",");\n}' },
  ];
  const hits = searchSymbolsBM25(files, 'exportUsageCsv');
  assert.equal(hits.length, 2);
  assert.equal(hits[0].path, 'src/usage/export.ts');
  assert.ok(hits[0].symbols.includes('exportUsageCsv'));
});

test('workflow draft validator rejects blank inputs and creates structured DAG on valid input', () => {
  const bad = validateWorkflowDraft({ name: 'a', schedule: '', command: '' });
  assert.equal(bad.ok, false);

  const ok = validateWorkflowDraft({ name: 'PR Lint & Security Gate', schedule: 'On push', command: 'cargo clippy' });
  assert.equal(ok.ok, true);
  assert.equal(ok.workflow.nodes.length, 3);
  assert.equal(ok.workflow.enabled, true);
});

test('deterministic benchmarks pass end-to-end on seeded and real non-demo workspace files', () => {
  const files = [
    { path: 'src/usage/export.ts', content: 'export function exportUsageCsv(rows) { return rows; }' },
    { path: 'src/usage/dashboard.tsx', content: 'export function UsageDashboard() {}' },
  ];
  const result = runDeterministicBenchmarks(files);
  assert.equal(result.passedCount, result.totalCount);
  assert.equal(result.totalCount, 5);

  const realRepoSample = [
    { path: 'src/main.rs', content: 'fn main() { println!("castforge"); }' },
    { path: 'web-preview/server.mjs', content: 'export function createPreviewServer() { return null; }' },
  ];
  const realResult = runDeterministicBenchmarks(realRepoSample);
  assert.equal(realResult.passedCount, realResult.totalCount);
  assert.equal(realResult.totalCount, 5);
});

test('renderMarkdownProse formats bullet lists, numbered lists, callouts, and escapes HTML safely', () => {
  const md = [
    '### Summary',
    '',
    '- Created `index.html`',
    '- Verified **syntax** cleanly',
    '',
    '> Guardrail notice <script>alert(1)</script>',
  ].join('\n');
  const html = renderMarkdownProse(md);
  assert.equal(html.includes('<h3 class="prose-heading">Summary</h3>'), true);
  assert.equal(html.includes('<ul class="prose-list"><li>Created <code class="cf-inline-code">index.html</code></li><li>Verified <strong>syntax</strong> cleanly</li></ul>'), true);
  assert.equal(html.includes('<div class="prose-callout">'), true);
  assert.equal(html.includes('<script>'), false);
});

test('buildUnifiedPatchFromFiles exports portable unified diff patch text', () => {
  const patch = buildUnifiedPatchFromFiles([
    {
      path: 'src/app.js',
      hunks: [
        {
          header: '@@ -1,1 +1,1 @@',
          lines: [
            { kind: 'rem', text: 'const v = 1;' },
            { kind: 'add', text: 'const v = 2;' },
          ],
        },
      ],
    },
  ]);
  assert.equal(patch.includes('--- a/src/app.js'), true);
  assert.equal(patch.includes('+++ b/src/app.js'), true);
  assert.equal(patch.includes('-const v = 1;\n+const v = 2;'), true);
});

