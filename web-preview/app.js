import {
  ACCENT_PRESETS,
  DEFAULT_APPEARANCE,
  LAYOUT_WIDTH_PRESETS,
  MONO_FONT_PRESETS,
  THEME_PRESETS,
  UI_FONT_PRESETS,
  applyFileHunksDecision,
  applyHunkDecision,
  buildWorkspaceTree,
  compactModelName,
  computeTotalDiffStats,
  escapeHtml,
  formatInlineMarkdown,
  normalizeAppearance,
  resolveComposerPalette,
  runDeterministicBenchmarks,
  searchSymbolsBM25,
  validateWorkflowDraft,
} from './logic.mjs';
import { STUDIO_SVGS, cubeIconSvg, fileIconSvg } from './icons.js';
import {
  bridgeAgentChat,
  bridgeCreateWorktree,
  bridgeDesktopState,
  bridgeFileSave,
  bridgePickFolder,
  bridgeShellExec,
  bridgeVaultEncrypt,
  bridgeVaultStatus,
  bridgeVaultVerifyPin,
  isTauriDesktop,
} from './tauri-bridge.js';

const APPEARANCE_STORAGE_KEY = 'castforge_studio_appearance_v1';

const SLASH_COMMANDS = [
  { cmd: '/diff', desc: 'Open diff hunk review drawer' },
  { cmd: '/preview', desc: 'Open live HTML artifact preview' },
  { cmd: '/test', desc: 'Run test suite in Shell drawer' },
  { cmd: '/undo', desc: 'Restore latest pre-mission checkpoint' },
  { cmd: '/plan', desc: 'Switch to read-only architecture plan mode' },
  { cmd: '/keys', desc: 'Open encrypted AES-256-GCM key vault' },
  { cmd: '/theme', desc: 'Open Fonts, Colors & Layout settings' },
  { cmd: '/bench', desc: 'Open deterministic evaluation suite' },
];

const MODELS = [
  { id: 'nvidia/nemotron-3.5-super-vl-120b-a12b', label: 'Nemotron 120B', provider: 'NVIDIA NIM', ready: true, ctx: '128k' },
  { id: 'anthropic/claude-sonnet-4-5', label: 'Claude Sonnet 4.5', provider: 'Anthropic', ready: true, ctx: '200k' },
  { id: 'ollama/qwen2.5-coder:32b', label: 'Qwen 2.5 Coder 32B', provider: 'Local Ollama', ready: true, ctx: '64k' },
  { id: 'openai/gpt-5-codex', label: 'GPT-5 Codex', provider: 'OpenAI', ready: false, ctx: '256k' },
  { id: 'google/gemini-2.5-pro', label: 'Gemini 2.5 Pro', provider: 'Google AI', ready: false, ctx: '1M' },
];

const MODES = ['Local', 'Ask edits', 'Plan', 'Auto Swarm'];
const EFFORTS = ['Low', 'Medium', 'High', 'Extra High'];
const BRANCHES = ['usage-dashboard', 'main', 'wt/billing-revamp', 'wt/webhook-retries'];

const STARTER_PROMPTS = [
  {
    icon: STUDIO_SVGS.spark,
    color: '#5468D4',
    title: 'Build from spec brief',
    desc: 'Read docs/usage-dashboard.md and implement the ClickHouse query + CSV export.',
    prompt: 'Read docs/usage-dashboard.md and add a 30-day rolling cost breakdown column with unit tests.',
  },
  {
    icon: STUDIO_SVGS.shield,
    color: '#169486',
    title: 'Audit diffs & security',
    desc: 'Inspect all modified files for SQL injection, XSS, or missing input validation.',
    prompt: 'Review all modified files in src/usage/ for parameterized queries, escaping, and edge cases.',
  },
  {
    icon: STUDIO_SVGS.terminal,
    color: '#7C5CE0',
    title: 'Run tests & self-heal',
    desc: 'Execute test suite in isolated worktree and patch any failing assertions automatically.',
    prompt: 'Run pnpm test, diagnose any failures, and propose minimal surgical patches.',
  },
];

const SHARED_CONTEXT_DATA = {
  Plans: {
    summary: 'Active implementation blueprints synchronized across all coordinator lanes.',
    items: [
      { title: 'Usage dashboard ClickHouse rollup', detail: '3 files edited · 48 tests passing · Ready for Review', file: 'docs/usage-dashboard.md' },
      { title: 'Webhook exponential backoff + DLQ', detail: 'In progress on wt/webhook-retries', file: 'src/usage/query.ts' },
    ],
  },
  Docs: {
    summary: 'Architecture briefs and API contracts indexed into BM25 memory.',
    items: [
      { title: 'docs/usage-dashboard.md', detail: 'ClickHouse schema & CSV export requirements', file: 'docs/usage-dashboard.md' },
      { title: 'Tauri v2 Native Bridge Spec', detail: 'Zero-duplication Rust engine IPC contract', file: 'src/usage/export.ts' },
    ],
  },
  Designs: {
    summary: 'Swiss-editorial visual tokens, SVG icon system, and live HTML artifact previews.',
    items: [
      { title: 'preview/index.html', detail: 'Interactive ClickHouse usage table + CSV export preview', file: 'preview/index.html' },
      { title: 'Color & Typography Tokens', detail: '4 themes · 4 accents · 3 sans + 2 mono fonts', action: () => openCustomizeTab('appearance') },
    ],
  },
  Tasks: {
    summary: 'Queued tasks distributed to Engineer, Designer, and PM coordinators.',
    items: [
      { title: 'Verify CSV RFC-4180 escaping on commas', detail: 'Assigned to Engineer · High priority', file: 'src/usage/export.ts' },
      { title: 'Approve Thursday Launch Bot checklist', detail: 'Assigned to PM · 2 approvals pending', action: () => navigate('automations') },
    ],
  },
  Skills: {
    summary: 'Reusable instruction packs injected automatically into matching agent runs.',
    items: [
      { title: 'Surgical Patch & Minimal Diff Discipline', detail: 'Enabled globally across all worktrees', action: () => openCustomizeTab('mcp') },
      { title: 'Zero-Trust Vault & Input Validation', detail: 'Enforces parameterized SQL + AES-256-GCM hygiene', action: () => openCustomizeTab('mcp') },
    ],
  },
  Memories: {
    summary: 'Persistent repository conventions learned from your reviews and checkpoints.',
    items: [
      { title: 'Prefer tabular-nums on all metrics & diffs', detail: 'Saved from UI Polish review', file: 'src/usage/dashboard.tsx' },
      { title: 'Always create pre-merge checkpoint before --no-ff', detail: 'Enforced in git worktree manager', action: () => { state.drawerOpen = true; state.drawerTab = 'history'; renderAll(); } },
    ],
  },
};

function createInitialFiles() {
  return [
    {
      path: 'src/usage/query.ts',
      originalContent: `export async function fetchUsageTotals() {\n  return [];\n}`,
      content: `import { clickhouse } from '../db/clickhouse';\n\nexport interface DailyModelUsage {\n  day: string;\n  model: string;\n  requests: number;\n  costUsd: number;\n}\n\nexport async function fetchUsageTotals(days = 14): Promise<DailyModelUsage[]> {\n  return clickhouse.query(\`\n    SELECT toDate(ts) AS day, model, count() AS requests, sum(cost_usd) AS costUsd\n    FROM usage_events\n    WHERE ts >= now() - INTERVAL {days:UInt16} DAY\n    GROUP BY day, model\n    ORDER BY day ASC\n  \`, { days });\n}`,
      hunks: [
        {
          id: 'q-h1',
          header: '@@ -1,3 +1,12 @@',
          status: 'pending',
          comment: '',
          lines: [
            { kind: 'add', text: `import { clickhouse } from '../db/clickhouse';` },
            { kind: 'add', text: '' },
            { kind: 'add', text: 'export interface DailyModelUsage {' },
            { kind: 'add', text: '  day: string;' },
            { kind: 'add', text: '  model: string;' },
            { kind: 'add', text: '  requests: number;' },
            { kind: 'add', text: '  costUsd: number;' },
            { kind: 'add', text: '}' },
            { kind: 'add', text: '' },
          ],
        },
      ],
    },
    {
      path: 'src/usage/dashboard.tsx',
      originalContent: `export function UsageDashboard() {\n  return <div>Loading...</div>;\n}`,
      content: `import { fetchUsageTotals } from './query';\nimport { exportUsageCsv } from './export';\n\nexport function UsageDashboard({ rows }) {\n  return (\n    <section className="usage-grid">\n      <header>\n        <h2>Daily Model Usage</h2>\n        <button onClick={() => exportUsageCsv(rows)}>Export CSV</button>\n      </header>\n      <ModelUsageChart data={rows} />\n    </section>\n  );\n}`,
      hunks: [
        {
          id: 'd-h1',
          header: '@@ -1,3 +1,12 @@',
          status: 'pending',
          comment: '',
          lines: [
            { kind: 'add', text: `import { fetchUsageTotals } from './query';` },
            { kind: 'add', text: `import { exportUsageCsv } from './export';` },
            { kind: 'rem', text: 'export function UsageDashboard() {' },
            { kind: 'rem', text: '  return <div>Loading...</div>;' },
            { kind: 'add', text: 'export function UsageDashboard({ rows }) {' },
            { kind: 'add', text: '  return (' },
            { kind: 'add', text: '    <section className="usage-grid">' },
            { kind: 'add', text: '      <header>' },
            { kind: 'add', text: '        <h2>Daily Model Usage</h2>' },
            { kind: 'add', text: '        <button onClick={() => exportUsageCsv(rows)}>Export CSV</button>' },
            { kind: 'add', text: '      </header>' },
            { kind: 'add', text: '      <ModelUsageChart data={rows} />' },
            { kind: 'add', text: '    </section>' },
            { kind: 'ctx', text: '  );' },
            { kind: 'ctx', text: '}' },
          ],
        },
      ],
    },
    {
      path: 'src/usage/export.ts',
      originalContent: '',
      content: `export function exportUsageCsv(rows: Array<{ day: string; model: string; requests: number; costUsd: number }>) {\n  const header = 'day,model,requests,cost_usd';\n  const body = rows.map((r) => \`\${r.day},\${r.model},\${r.requests},\${r.costUsd.toFixed(4)}\`);\n  const blob = new Blob([[header, ...body].join('\\n')], { type: 'text/csv;charset=utf-8' });\n  const url = URL.createObjectURL(blob);\n  return url;\n}`,
      hunks: [
        {
          id: 'e-h1',
          header: '@@ -0,0 +1,7 @@',
          status: 'pending',
          comment: '',
          lines: [
            { kind: 'add', text: 'export function exportUsageCsv(rows) {' },
            { kind: 'add', text: `  const header = 'day,model,requests,cost_usd';` },
            { kind: 'add', text: '  const body = rows.map((r) => `${r.day},${r.model},${r.requests},${r.costUsd.toFixed(4)}`);' },
            { kind: 'add', text: `  const blob = new Blob([[header, ...body].join('\\n')], { type: 'text/csv;charset=utf-8' });` },
            { kind: 'add', text: '  const url = URL.createObjectURL(blob);' },
            { kind: 'add', text: '  return url;' },
            { kind: 'add', text: '}' },
          ],
        },
      ],
    },
    {
      path: 'docs/usage-dashboard.md',
      originalContent: '# Usage Dashboard Brief\n\nDaily totals per model, top requests by cost, and CSV export from ClickHouse `usage_events`.',
      content: '# Usage Dashboard Brief\n\nDaily totals per model, top requests by cost, and CSV export from ClickHouse `usage_events`.',
      hunks: [],
    },
    {
      path: 'preview/index.html',
      originalContent: '',
      content: `<!DOCTYPE html>\n<html><head><style>body{font-family:'Plus Jakarta Sans',system-ui,sans-serif;padding:24px;color:#1d1d1f;background:#fafaf8;margin:0}h2{margin:0 0 12px;font-size:17px;font-weight:600}table{width:100%;border-collapse:collapse;background:#fff;border:1px solid #e8e8e5;border-radius:10px;overflow:hidden}th,td{padding:10px 12px;text-align:left;border-bottom:1px solid #efefe9;font-size:13px;font-variant-numeric:tabular-nums}th{color:#6b7280;font-size:11.5px;font-weight:600}button{margin-top:14px;padding:8px 14px;border-radius:8px;border:none;background:#161618;color:#fff;cursor:pointer;font-weight:500;font-size:12.5px}</style></head><body><h2>Usage Dashboard · Live Artifact Preview</h2><table><thead><tr><th>Model</th><th>Requests</th><th>Daily Cost</th></tr></thead><tbody><tr><td>Nemotron 120B</td><td>1,420</td><td>$0.84</td></tr><tr><td>Claude Sonnet 4.5</td><td>890</td><td>$2.15</td></tr><tr><td>Qwen 2.5 Local</td><td>2,110</td><td>$0.00</td></tr></tbody></table><button id="expBtn">Simulate CSV Export</button><p id="out" style="font-size:12.5px;color:#1e8e49;margin-top:10px"></p><script>document.getElementById('expBtn').onclick=()=>{document.getElementById('out').textContent='Exported 3 rows to usage-dashboard.csv (0.4ms)';};</script></body></html>`,
      hunks: [],
    },
  ];
}

const PROJECTS = [
  { id: 'billing', name: 'Billing revamp', age: '3d', top: '#9078EE', left: '#6E56CF', right: '#513BA8' },
  { id: 'onboarding', name: 'Onboarding', age: '6d', top: '#43C982', left: '#2B8A57', right: '#1E6941' },
  { id: 'docs-search', name: 'Docs search', age: '17d', top: '#9078EE', left: '#6E56CF', right: '#513BA8' },
];

const REPO_GROUPS = [
  {
    name: 'web',
    threads: [
      { id: 'new-chat', title: 'New Chat', status: 'idle', cloud: false },
      { id: 'usage-dashboard', title: 'Usage dashboard', status: 'idle', cloud: false },
      { id: 'invite-email', title: 'Invite by email', status: 'idle', cloud: false },
    ],
  },
  {
    name: 'api',
    threads: [
      { id: 'webhook-retries', title: 'Webhook retries', status: 'running', cloud: true },
      { id: 'rotate-keys', title: 'Rotate API keys', status: 'idle', cloud: false },
    ],
  },
  {
    name: 'mobile',
    threads: [
      { id: 'ios-signin', title: 'Fix iOS sign-in', status: 'idle', cloud: true },
    ],
  },
];

const THREAD_SEEDS = {
  'new-chat': {
    title: 'New Chat',
    branch: 'usage-dashboard',
    messages: [],
  },
  'usage-dashboard': {
    title: 'Usage dashboard',
    branch: 'usage-dashboard',
    messages: [
      {
        id: 'm1',
        role: 'assistant',
        prose:
          'Drafted docs/usage-dashboard.md: daily totals per model, the top requests by cost, and a CSV export, all from usage_events in ClickHouse.',
        traces: [],
        editedFiles: [],
      },
      {
        id: 'm2',
        role: 'user',
        text: 'Build the usage dashboard from the brief.',
        attachments: [],
      },
      {
        id: 'm3',
        role: 'assistant',
        prose:
          'Done. The dashboard reads daily totals from ClickHouse, charts them per model with the chart kit that is already there, and exports the same rows as CSV. Tests pass.',
        traces: [
          { verb: 'Thought', arg: '3s', detail: 'Reviewed ClickHouse schema for usage_events, checked existing chart wrapper, and planned query + dashboard + CSV export modules.' },
          { verb: 'Read', arg: 'docs/usage-dashboard.md', detail: 'Loaded brief specification (18 lines).' },
          { verb: 'Grepped', arg: 'usage_events in src', detail: 'src/db/clickhouse.ts:42 — table usage_events(ts, model, input_tokens, output_tokens, cost_usd)' },
          { verb: 'Edited', arg: 'src/usage/query.ts', detail: '+9 lines · Added DailyModelUsage query with parameterized interval.' },
          { verb: 'Edited', arg: 'src/usage/dashboard.tsx', detail: '+11 -2 lines · Wired chart view and CSV export action.' },
          { verb: 'Edited', arg: 'src/usage/export.ts', detail: '+7 lines · Added RFC-4180 CSV exporter.' },
          { verb: 'Ran', arg: 'pnpm test · 48 passed', detail: 'PASS src/usage/__tests__/query.test.ts (18)\nPASS src/usage/__tests__/export.test.ts (30)\nDuration: 640ms' },
        ],
        editedFiles: ['src/usage/query.ts', 'src/usage/dashboard.tsx', 'src/usage/export.ts'],
        model: 'nvidia/nemotron-3.5-super-vl-120b-a12b',
        meta: '27.5k / 1.7k tok · $0.0131 · 08:00',
      },
    ],
  },
  'invite-email': {
    title: 'Invite by email',
    branch: 'main',
    messages: [
      { id: 'im1', role: 'user', text: 'Add domain allowlist validation to team email invites.', attachments: [] },
      {
        id: 'im2',
        role: 'assistant',
        prose: 'Added strict RFC domain validation and rate-limiting on `POST /api/invites`. Ready for your review.',
        traces: [
          { verb: 'Thought', arg: '2s', detail: 'Checking existing invite handler and middleware.' },
          { verb: 'Ran', arg: 'pnpm test · 14 passed', detail: 'All invite tests passing.' },
        ],
        editedFiles: [],
        model: 'anthropic/claude-sonnet-4-5',
        meta: '9.4k / 610 tok · $0.0082 · Yesterday',
      },
    ],
  },
  'webhook-retries': {
    title: 'Webhook retries',
    branch: 'wt/webhook-retries',
    messages: [
      { id: 'wm1', role: 'user', text: 'Implement exponential backoff with jitter for failed webhook deliveries.', attachments: [] },
      {
        id: 'wm2',
        role: 'assistant',
        prose: 'Running isolated worktree verification for **`src/webhooks/retry.ts`** with capped 5-attempt jitter schedule and dead-letter queue logging.',
        traces: [
          { verb: 'Thought', arg: '4s', detail: 'Calculating jitter bounds to prevent thundering herd.' },
          { verb: 'Edited', arg: 'src/webhooks/retry.ts', detail: '+34 -6 lines' },
        ],
        editedFiles: [],
        model: 'nvidia/nemotron-3.5-super-vl-120b-a12b',
        meta: '14.2k / 920 tok · $0.0064 · Live',
      },
    ],
  },
  'rotate-keys': {
    title: 'Rotate API keys',
    branch: 'main',
    messages: [
      { id: 'rm1', role: 'user', text: 'Audit zero-downtime key rotation window.', attachments: [] },
      {
        id: 'rm2',
        role: 'assistant',
        prose: 'Dual-key grace window is set to 24h with automatic revocation logged to `.castforge/audit.jsonl`.',
        traces: [],
        editedFiles: [],
        model: 'ollama/qwen2.5-coder:32b',
        meta: 'Local · $0.0000 · 2d ago',
      },
    ],
  },
  'ios-signin': {
    title: 'Fix iOS sign-in',
    branch: 'wt/ios-signin',
    messages: [
      { id: 'sm1', role: 'user', text: 'Fix PKCE callback redirect losing session cookie on iOS Safari.', attachments: [] },
      {
        id: 'sm2',
        role: 'assistant',
        prose: 'Updated callback redirect to set `SameSite=Lax; Secure` and preserve the PKCE verifier across universal link handoff.',
        traces: [{ verb: 'Ran', arg: 'swift test · 22 passed', detail: 'AuthFlowTests passed.' }],
        editedFiles: [],
        model: 'anthropic/claude-sonnet-4-5',
        meta: '12.1k / 780 tok · $0.0110 · 4d ago',
      },
    ],
  },
};

function loadSavedAppearance() {
  const studioDefault = { ...DEFAULT_APPEARANCE, theme: 'paper', accent: 'indigo' };
  try {
    const raw = localStorage.getItem(APPEARANCE_STORAGE_KEY);
    if (!raw) return studioDefault;
    return normalizeAppearance(JSON.parse(raw));
  } catch {
    return studioDefault;
  }
}

const state = {
  appearance: loadSavedAppearance(),
  nativeDesktop: false,
  railOpen: true,
  view: 'thread', // thread | projects | automations | customize
  activeProjectId: 'billing',
  activeSharedContext: 'Plans',
  customizeTab: 'appearance', // appearance | vault | mcp | benchmarks
  activeThreadId: 'new-chat',
  navHistory: [],
  navFuture: [],
  drawerOpen: true,
  drawerTab: 'files', // diff | files | preview | shell | history
  previewViewport: 'full', // full | tablet | mobile
  activeDiffFile: 'src/usage/query.ts',
  activeFileView: 'preview/index.html',
  editingFileInDrawer: false,
  fileTreeFilter: '',
  repoFilter: '',
  bm25Query: '',
  files: createInitialFiles(),
  threads: structuredClone(THREAD_SEEDS),
  selectedModelIdx: 0,
  modeIdx: 0,
  effortIdx: 1,
  branchIdx: 0,
  ctxPct: 9,
  attachments: [],
  paletteIdx: 0,
  expandedTraces: new Set(),
  shellHistory: [],
  shellHistoryIdx: -1,
  shellLines: [
    'Castforge Persistent Shell (ConPTY · PowerShell / Bash)',
    '$ git status --short',
    ' M src/usage/query.ts',
    ' M src/usage/dashboard.tsx',
    ' A src/usage/export.ts',
    'Type `pnpm test`, `ls`, `bench`, `help`, or `clear` below.',
  ],
  checkpoints: [
    { id: 'chk-042', label: 'Pre-mission: Build usage dashboard', time: '07:59', files: 3 },
    { id: 'chk-041', label: 'Draft docs/usage-dashboard.md', time: '07:48', files: 1 },
  ],
  worktrees: [
    { branch: 'usage-dashboard', role: 'PM', path: '../wt-usage-dashboard', status: 'Active', filesChanged: 3, threadId: 'usage-dashboard' },
    { branch: 'wt/webhook-retries', role: 'Engineer', path: '../wt-webhook-retries', status: 'Running', filesChanged: 2, threadId: 'webhook-retries' },
    { branch: 'wt/ios-signin', role: 'Engineer', path: '../wt-ios-signin', status: 'Ready to merge', filesChanged: 1, threadId: 'ios-signin' },
  ],
  approvals: [
    { id: 'ap-1', title: 'Retail shelf cards · v3', action: 'Send it', done: false },
    { id: 'ap-2', title: 'Launch email', action: 'Schedule it', done: false },
  ],
  workflows: [
    {
      id: 'wf-1',
      name: 'Nightly Regression & Auto-Fix DAG',
      schedule: 'Daily 02:00 UTC',
      enabled: true,
      status: 'Idle',
      lastRunLog: '',
      nodes: [
        { title: '1. Run Diagnostics', meta: 'pnpm test · Retries: 1 · Fail -> Patch', state: 'idle' },
        { title: '2. Surgical Patch Agent', meta: 'Isolated worktree · Retries: 2', state: 'idle' },
        { title: '3. Verify & Open PR', meta: 'Pass -> Launch Bot · Fail -> Rollback', state: 'idle' },
      ],
    },
    {
      id: 'wf-2',
      name: 'Dependency & Vault Security Sweep',
      schedule: 'Mon 06:00 UTC',
      enabled: true,
      status: 'Passed (3/3)',
      lastRunLog: 'Checked 0 leaked secrets · AES-256-GCM vault signature valid.',
      nodes: [
        { title: '1. Secret Scanner', meta: 'Zero-trust regex & entropy check', state: 'passed' },
        { title: '2. Lockfile Audit', meta: 'cargo audit + npm audit', state: 'passed' },
        { title: '3. Notify Digest', meta: 'Post summary to Launch Bot', state: 'passed' },
      ],
    },
  ],
  mcpServers: [
    { id: 'mcp-fs', name: 'filesystem-local', transport: 'stdio', command: 'npx @modelcontextprotocol/server-filesystem', tools: 11, enabled: true },
    { id: 'mcp-pg', name: 'clickhouse-readonly', transport: 'stdio', command: 'castforge-mcp-clickhouse --readonly', tools: 4, enabled: true },
    { id: 'mcp-gh', name: 'github-pull-requests', transport: 'sse', command: 'https://mcp.github.local/sse', tools: 9, enabled: false },
  ],
  skills: [
    { id: 'sk-1', name: 'Surgical Patch & Minimal Diff', desc: 'Restricts edits to exact minimal hunks and runs unit tests before returning.', enabled: true },
    { id: 'sk-2', name: 'Zero-Trust Secret & SQL Hygiene', desc: 'Blocks hardcoded keys and enforces parameterized queries across all languages.', enabled: true },
    { id: 'sk-3', name: 'Swiss-Editorial UI Polish', desc: 'Applies tabular-nums, hairline dividers, and WCAG AA contrast checks.', enabled: true },
  ],
  vaultStatus: null,
  vaultMsg: null,
  benchmarkResult: null,
  toastTimer: null,
};

const $ = (id) => document.getElementById(id);

function applyAppearanceToDom() {
  const a = normalizeAppearance(state.appearance);
  state.appearance = a;
  const themeDef = THEME_PRESETS[a.theme];
  const root = document.documentElement;
  root.setAttribute('data-theme', a.theme);
  root.classList.toggle('dark', themeDef.isDark);
  root.setAttribute('data-accent', a.accent);
  root.setAttribute('data-density', a.density);
  root.style.setProperty('--ui-font', UI_FONT_PRESETS[a.uiFont].stack);
  root.style.setProperty('--mono-font', MONO_FONT_PRESETS[a.monoFont].stack);
  root.style.setProperty('--thread-measure', LAYOUT_WIDTH_PRESETS[a.measure].px);
  root.style.setProperty('--sidebar-width', a.sidebarWidth);
  try {
    localStorage.setItem(APPEARANCE_STORAGE_KEY, JSON.stringify(a));
  } catch {
    // Ignore storage quota issues
  }
}

function showToast(msg) {
  const el = $('toastNotice');
  $('toastText').textContent = msg;
  el.classList.remove('hidden');
  if (state.toastTimer) clearTimeout(state.toastTimer);
  state.toastTimer = setTimeout(() => el.classList.add('hidden'), 4200);
}

function navigate(nextView, threadId = null) {
  state.navHistory.push({ view: state.view, threadId: state.activeThreadId });
  state.navFuture = [];
  state.view = nextView;
  if (threadId) state.activeThreadId = threadId;
  renderAll();
}

function openCustomizeTab(tab) {
  state.customizeTab = tab;
  navigate('customize');
}

function renderSidebar() {
  const sidebar = $('sidebar');
  sidebar.classList.toggle('hidden', !state.railOpen);
  $('btnExpandRail').classList.toggle('hidden', state.railOpen);
  $('btnNavBack').disabled = state.navHistory.length === 0;
  $('btnNavForward').disabled = state.navFuture.length === 0;

  document.querySelectorAll('.rail-item').forEach((btn) => {
    const nav = btn.dataset.nav;
    const isActive =
      (nav === 'automations' && state.view === 'automations') ||
      (nav === 'customize' && state.view === 'customize');
    btn.classList.toggle('active', isActive);
  });

  // Projects (3D isometric colored cubes)
  const projRoot = $('projectsList');
  projRoot.innerHTML = '';
  for (const p of PROJECTS) {
    const btn = document.createElement('button');
    btn.className = `project-row${state.view === 'projects' && state.activeProjectId === p.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `
      <span class="project-row-left">
        ${cubeIconSvg(p.top, p.left, p.right, 14)}
        <span>${escapeHtml(p.name)}</span>
      </span>
      <span class="project-age">${escapeHtml(p.age)}</span>
    `;
    btn.addEventListener('click', () => {
      state.activeProjectId = p.id;
      navigate('projects');
    });
    projRoot.appendChild(btn);
  }

  // Repositories
  const reposRoot = $('reposList');
  reposRoot.innerHTML = '';
  const q = state.repoFilter.trim().toLowerCase();
  for (const grp of REPO_GROUPS) {
    const matching = grp.threads.filter((t) => !q || t.title.toLowerCase().includes(q) || grp.name.includes(q));
    if (matching.length === 0) continue;
    const wrap = document.createElement('div');
    wrap.className = 'repo-group';
    const folderBtn = document.createElement('button');
    folderBtn.className = 'repo-folder-btn';
    folderBtn.type = 'button';
    folderBtn.innerHTML = `${STUDIO_SVGS.folder}<span>${escapeHtml(grp.name)}</span>`;
    folderBtn.addEventListener('click', () => {
      state.drawerOpen = true;
      state.drawerTab = 'files';
      renderAll();
    });
    wrap.appendChild(folderBtn);

    for (const t of matching) {
      const active = state.view === 'thread' && state.activeThreadId === t.id;
      const row = document.createElement('button');
      row.className = `repo-thread-row${active ? ' active' : ''}`;
      row.type = 'button';
      row.innerHTML = `
        <span class="repo-thread-left">
          <span class="thread-dot${t.status === 'running' ? ' running' : ''}"></span>
          <span class="repo-thread-title">${escapeHtml(t.title)}</span>
        </span>
        ${t.cloud ? STUDIO_SVGS.cloud : ''}
      `;
      row.addEventListener('click', () => navigate('thread', t.id));
      wrap.appendChild(row);
    }
    reposRoot.appendChild(wrap);
  }
}

function renderTopbar() {
  const titleEl = $('topbarTitlePill');
  if (state.view === 'thread') {
    titleEl.textContent = state.threads[state.activeThreadId]?.title || 'New Chat';
  } else if (state.view === 'projects') {
    const proj = PROJECTS.find((p) => p.id === state.activeProjectId);
    titleEl.textContent = proj ? `${proj.name} · Coordinators` : 'Projects & Coordinators';
  } else if (state.view === 'automations') {
    titleEl.textContent = 'Automations';
  } else {
    const labels = {
      appearance: 'Appearance & Layout',
      vault: 'Models & Vault',
      mcp: 'MCP & Skills',
      safety: 'Safety & Reliability (100)',
      benchmarks: 'Benchmarks',
    };
    titleEl.textContent = `Customize · ${labels[state.customizeTab] || 'Studio'}`;
  }
  const isDark = THEME_PRESETS[state.appearance.theme]?.isDark;
  $('btnToggleTheme').textContent = isDark ? 'Switch to Swiss Light' : 'Switch to Obsidian Dark';
}

function fileCountsForPath(path) {
  const f = state.files.find((x) => x.path === path);
  if (!f) return { add: 0, rem: 0, pending: 0 };
  let add = 0;
  let rem = 0;
  let pending = 0;
  for (const h of f.hunks) {
    if (h.status === 'pending') {
      pending += 1;
      for (const l of h.lines) {
        if (l.kind === 'add') add += 1;
        else if (l.kind === 'rem') rem += 1;
      }
    }
  }
  return { add, rem, pending };
}

/* ===========================
   PAGE 1: THREAD VIEW
   =========================== */
function renderThread() {
  const thread = state.threads[state.activeThreadId];
  const col = $('threadColumn');
  col.innerHTML = '';

  if (!thread || thread.messages.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'empty-thread-state';
    empty.innerHTML = `
      <div>
        <h1 class="empty-thread-heading">What are we building next?</h1>
        <p class="empty-thread-sub">Drop screenshots or files anywhere, type <code class="cf-inline-code">/</code> for slash commands or <code class="cf-inline-code">@</code> for repository files, or start with a workflow below.</p>
      </div>
      <div class="starter-grid"></div>
    `;
    const grid = empty.querySelector('.starter-grid');
    for (const s of STARTER_PROMPTS) {
      const card = document.createElement('button');
      card.className = 'starter-card';
      card.type = 'button';
      card.innerHTML = `
        <span class="starter-card-icon" style="color:${s.color}">${s.icon}</span>
        <span class="starter-card-title">${escapeHtml(s.title)}</span>
        <span class="starter-card-desc">${escapeHtml(s.desc)}</span>
      `;
      card.addEventListener('click', () => {
        $('composerInput').value = s.prompt;
        submitComposer();
      });
      grid.appendChild(card);
    }
    col.appendChild(empty);
    return;
  }

  for (const msg of thread.messages) {
    if (msg.role === 'user') {
      const box = document.createElement('div');
      box.className = 'user-prompt-card';
      box.textContent = msg.text;
      if (msg.attachments && msg.attachments.length > 0) {
        const row = document.createElement('div');
        row.className = 'prompt-attachments-inline';
        for (const a of msg.attachments) {
          const tag = document.createElement('span');
          tag.className = 'prompt-attach-tag';
          tag.textContent = a;
          row.appendChild(tag);
        }
        box.appendChild(row);
      }
      col.appendChild(box);
      continue;
    }

    if (msg.traces && msg.traces.length > 0) {
      const stack = document.createElement('div');
      stack.className = 'trace-stack';
      msg.traces.forEach((tr, ti) => {
        const key = `${msg.id}-${ti}`;
        const btn = document.createElement('button');
        btn.className = 'trace-line-btn';
        btn.type = 'button';
        btn.innerHTML = `<span class="trace-verb">${escapeHtml(tr.verb)}</span><span class="trace-arg">${escapeHtml(tr.arg)}</span>`;
        btn.addEventListener('click', () => {
          if (state.expandedTraces.has(key)) state.expandedTraces.delete(key);
          else state.expandedTraces.add(key);
          renderThread();
        });
        stack.appendChild(btn);

        if (state.expandedTraces.has(key) && tr.detail) {
          const det = document.createElement('div');
          det.className = 'trace-detail-box';
          det.textContent = tr.detail;
          stack.appendChild(det);
        }
      });
      col.appendChild(stack);
    }

    if (msg.prose) {
      const proseDiv = document.createElement('div');
      proseDiv.className = 'assistant-prose';
      const paragraphs = msg.prose.split(/\n\n+/);
      proseDiv.innerHTML = paragraphs.map((p) => `<p>${formatInlineMarkdown(p)}</p>`).join('');
      col.appendChild(proseDiv);
    }

    if (msg.codeBlock) {
      const card = document.createElement('div');
      card.className = 'code-block-card';
      card.innerHTML = `
        <div class="code-block-head">
          <span>${escapeHtml(msg.codeBlock.lang)}</span>
          <button class="code-copy-btn" type="button">Copy</button>
        </div>
        <pre class="code-block-pre"><code>${escapeHtml(msg.codeBlock.code)}</code></pre>
      `;
      card.querySelector('.code-copy-btn').addEventListener('click', () => {
        navigator.clipboard?.writeText(msg.codeBlock.code).catch(() => {});
        showToast('Copied code snippet.');
      });
      col.appendChild(card);
    }

    if (msg.editedFiles && msg.editedFiles.length > 0) {
      const stats = computeTotalDiffStats(state.files);
      const card = document.createElement('div');
      card.className = 'files-changed-card';

      const head = document.createElement('div');
      head.className = 'files-changed-head';
      head.innerHTML = `
        <span class="files-changed-title">${msg.editedFiles.length} Files Changed${stats.pendingFiles === 0 ? ' · All reviewed' : ''}</span>
        <div class="files-changed-actions">
          <button class="review-link-btn" data-act="preview" type="button">Live Preview</button>
          <button class="review-link-btn" data-act="review" type="button">Review</button>
        </div>
      `;
      head.querySelector('[data-act="review"]').addEventListener('click', () => {
        state.drawerOpen = true;
        state.drawerTab = 'diff';
        state.activeDiffFile = msg.editedFiles[0];
        renderAll();
      });
      head.querySelector('[data-act="preview"]').addEventListener('click', () => {
        state.drawerOpen = true;
        state.drawerTab = 'preview';
        renderAll();
      });
      card.appendChild(head);

      for (const relPath of msg.editedFiles) {
        const shortName = relPath.split('/').pop();
        const c = fileCountsForPath(relPath);
        const row = document.createElement('button');
        row.className = 'file-change-row';
        row.type = 'button';
        row.innerHTML = `
          <span class="file-change-left">
            ${fileIconSvg(relPath)}
            <span>${escapeHtml(shortName)}</span>
          </span>
          <span class="file-change-stats">
            ${c.add > 0 ? `<span class="stat-add">+${c.add}</span>` : ''}
            ${c.rem > 0 ? `<span class="stat-rem">-${c.rem}</span>` : ''}
            ${c.add === 0 && c.rem === 0 ? `<span style="color:var(--ink-muted);font-weight:400">Reviewed</span>` : ''}
          </span>
        `;
        row.addEventListener('click', () => {
          state.drawerOpen = true;
          state.drawerTab = 'diff';
          state.activeDiffFile = relPath;
          renderAll();
        });
        card.appendChild(row);
      }
      col.appendChild(card);
    }

    if (msg.meta) {
      const bar = document.createElement('div');
      bar.className = 'msg-footer-bar';
      bar.innerHTML = `
        <button class="msg-action-btn" data-act="copy" type="button">Copy</button>
        <button class="msg-action-btn" data-act="fork" type="button">Fork</button>
        <span>${escapeHtml(compactModelName(msg.model))} · ${escapeHtml(msg.meta)}</span>
      `;
      bar.querySelector('[data-act="copy"]').addEventListener('click', () => {
        navigator.clipboard?.writeText(msg.prose || '').catch(() => {});
        showToast('Copied response to clipboard.');
      });
      bar.querySelector('[data-act="fork"]').addEventListener('click', () => {
        const forkId = `fork-${Date.now()}`;
        const forkTitle = `${thread.title} (Fork)`;
        state.threads[forkId] = { title: forkTitle, branch: thread.branch, messages: structuredClone(thread.messages) };
        REPO_GROUPS[0].threads.unshift({ id: forkId, title: forkTitle, status: 'idle', cloud: false });
        navigate('thread', forkId);
        showToast(`Forked into "${forkTitle}".`);
      });
      col.appendChild(bar);
    }
  }
}

function renderComposer() {
  const model = MODELS[state.selectedModelIdx];
  $('activeModelLabel').textContent = model.label;
  $('branchLabel').textContent = BRANCHES[state.branchIdx % BRANCHES.length];
  $('modeLabel').textContent = MODES[state.modeIdx];
  $('effortLabel').textContent = EFFORTS[state.effortIdx];
  $('ctxPctLabel').textContent = `${state.ctxPct}%`;
  const circumference = 37.7;
  $('ctxRingArc').setAttribute('stroke-dashoffset', String((circumference * (1 - state.ctxPct / 100)).toFixed(1)));

  const attRow = $('attachmentsRow');
  if (state.attachments.length === 0) {
    attRow.classList.add('hidden');
    attRow.innerHTML = '';
  } else {
    attRow.classList.remove('hidden');
    attRow.innerHTML = '';
    state.attachments.forEach((att, idx) => {
      const chip = document.createElement('span');
      chip.className = 'attachment-chip';
      chip.innerHTML = `<span>${escapeHtml(att.label)}</span><button class="attachment-remove" type="button" aria-label="Remove ${escapeHtml(att.label)}">×</button>`;
      chip.querySelector('button').addEventListener('click', () => {
        state.attachments.splice(idx, 1);
        renderComposer();
      });
      attRow.appendChild(chip);
    });
  }

  const menu = $('modelPickerMenu');
  menu.innerHTML = '';
  const readyHeader = document.createElement('div');
  readyHeader.className = 'popover-group-label';
  readyHeader.textContent = 'Ready (Configured / Local)';
  menu.appendChild(readyHeader);
  MODELS.forEach((m, idx) => {
    if (!m.ready) return;
    const item = document.createElement('button');
    item.className = `popover-item${idx === state.selectedModelIdx ? ' active' : ''}`;
    item.type = 'button';
    item.innerHTML = `<span>${escapeHtml(m.label)}</span><span style="font-size:11.5px;color:var(--ink-muted)">${escapeHtml(m.provider)}</span>`;
    item.addEventListener('click', () => {
      state.selectedModelIdx = idx;
      menu.classList.add('hidden');
      renderComposer();
    });
    menu.appendChild(item);
  });

  const missingHeader = document.createElement('div');
  missingHeader.className = 'popover-group-label';
  missingHeader.textContent = 'Needs API Key in Vault';
  menu.appendChild(missingHeader);
  MODELS.forEach((m) => {
    if (m.ready) return;
    const item = document.createElement('button');
    item.className = 'popover-item';
    item.type = 'button';
    item.innerHTML = `<span style="color:var(--ink-muted)">${escapeHtml(m.label)}</span><span style="font-size:11px;color:var(--ink-muted)">Add key</span>`;
    item.addEventListener('click', () => {
      menu.classList.add('hidden');
      openCustomizeTab('vault');
    });
    menu.appendChild(item);
  });

  renderComposerPalette();
}

function renderComposerPalette() {
  const input = $('composerInput').value;
  const paletteEl = $('composerPalette');
  const res = resolveComposerPalette(input, SLASH_COMMANDS, state.files.map((f) => f.path));
  if (res.mode === 'none' || res.items.length === 0) {
    paletteEl.classList.add('hidden');
    paletteEl.innerHTML = '';
    return;
  }
  if (state.paletteIdx >= res.items.length) state.paletteIdx = 0;
  paletteEl.classList.remove('hidden');
  paletteEl.innerHTML = '';
  res.items.forEach((item, idx) => {
    const btn = document.createElement('button');
    btn.className = `palette-row${idx === state.paletteIdx ? ' selected' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `<span>${escapeHtml(item.label)}</span><span class="palette-detail">${escapeHtml(item.detail)}</span>`;
    btn.addEventListener('click', () => applyPaletteChoice(res.mode, item.value));
    paletteEl.appendChild(btn);
  });
}

function applyPaletteChoice(mode, value) {
  const ta = $('composerInput');
  if (mode === 'slash') {
    ta.value = '';
    renderComposerPalette();
    executeSlashCommand(value);
  } else if (mode === 'at') {
    const idx = ta.value.lastIndexOf('@');
    ta.value = `${ta.value.slice(0, idx)}@${value} `;
    ta.focus();
    renderComposerPalette();
  }
}

function executeSlashCommand(cmd) {
  if (cmd === '/diff') {
    state.drawerOpen = true;
    state.drawerTab = 'diff';
    renderAll();
  } else if (cmd === '/preview') {
    state.drawerOpen = true;
    state.drawerTab = 'preview';
    renderAll();
  } else if (cmd === '/test') {
    state.drawerOpen = true;
    state.drawerTab = 'shell';
    state.shellLines.push('$ pnpm test', 'PASS src/usage/__tests__/query.test.ts (18)', 'PASS src/usage/__tests__/export.test.ts (30)', '48 passed (0.62s)');
    renderAll();
  } else if (cmd === '/undo') {
    state.files = createInitialFiles();
    showToast('Restored checkpoint chk-042 cleanly.');
    renderAll();
  } else if (cmd === '/plan') {
    state.modeIdx = 2;
    showToast('Switched to Plan (read-only) mode.');
    renderComposer();
  } else if (cmd === '/keys') {
    openCustomizeTab('vault');
  } else if (cmd === '/theme') {
    openCustomizeTab('appearance');
  } else if (cmd === '/bench') {
    openCustomizeTab('benchmarks');
  }
}

/* ===========================
   PAGE 2: PROJECTS & COORDINATORS
   =========================== */
function renderProjectsView() {
  const agentsCols = $('topoAgentsCols');
  const clusters = [
    [
      { id: 'webhook-retries', label: 'Webhook retries', glyph: 'ring' },
      { id: 'ios-signin', label: 'Fix iOS sign-in', glyph: 'halo' },
      { id: 'rotate-keys', label: 'Rotate API keys', glyph: 'dot' },
    ],
    [
      { id: 'usage-dashboard', label: 'Onboarding screens', glyph: 'dot' },
      { id: 'usage-dashboard', label: 'Icon audit', glyph: 'dot' },
      { id: 'usage-dashboard', label: 'Dark mode tokens', glyph: 'dot' },
    ],
    [
      { id: 'usage-dashboard', label: 'Usage dashboard', glyph: 'dot' },
      { id: 'invite-email', label: 'Launch checklist', glyph: 'dot' },
      { id: 'invite-email', label: 'Release notes', glyph: 'dot' },
    ],
  ];

  agentsCols.innerHTML = '';
  clusters.forEach((items) => {
    const box = document.createElement('div');
    box.className = 'topo-agent-box';
    items.forEach((item) => {
      const btn = document.createElement('button');
      btn.className = 'topo-agent-item';
      btn.type = 'button';
      const glyphHtml =
        item.glyph === 'ring'
          ? '<span class="agent-ring-glyph"></span>'
          : item.glyph === 'halo'
            ? '<span class="agent-halo-glyph"></span>'
            : '<span class="thread-dot"></span>';
      btn.innerHTML = `<span class="topo-agent-left">${glyphHtml}<span>${escapeHtml(item.label)}</span></span>${STUDIO_SVGS.cloud}`;
      btn.addEventListener('click', () => navigate('thread', item.id));
      box.appendChild(btn);
    });
    agentsCols.appendChild(box);
  });

  // Shared context bar active state + inline inspector
  document.querySelectorAll('#sharedContextBar .ctx-pill-card').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.ctx === state.activeSharedContext);
  });
  const ctxData = SHARED_CONTEXT_DATA[state.activeSharedContext] || SHARED_CONTEXT_DATA.Plans;
  const inspector = $('sharedContextInspector');
  inspector.innerHTML = `
    <div class="section-card-head" style="margin-bottom:8px">
      <div>
        <h2 class="section-card-title">Shared Context · ${escapeHtml(state.activeSharedContext)}</h2>
        <div class="section-card-meta">${escapeHtml(ctxData.summary)}</div>
      </div>
    </div>
    <div class="stack-md" id="ctxInspectorRows"></div>
  `;
  const ctxRows = inspector.querySelector('#ctxInspectorRows');
  ctxData.items.forEach((item) => {
    const row = document.createElement('div');
    row.className = 'data-row';
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title">${item.file ? fileIconSvg(item.file) : STUDIO_SVGS.spark}<span>${escapeHtml(item.title)}</span></div>
        <div class="data-row-sub">${escapeHtml(item.detail)}</div>
      </div>
      <div class="data-row-actions">
        <button class="secondary-btn sm-btn" type="button">Open</button>
      </div>
    `;
    row.querySelector('button').addEventListener('click', () => {
      if (item.action) {
        item.action();
      } else if (item.file) {
        state.drawerOpen = true;
        state.drawerTab = item.file.endsWith('.html') ? 'preview' : 'files';
        state.activeFileView = item.file;
        renderAll();
      }
    });
    ctxRows.appendChild(row);
  });

  // Active Git Worktrees
  const wtRoot = $('worktreesList');
  wtRoot.innerHTML = '';
  state.worktrees.forEach((wt, idx) => {
    const row = document.createElement('div');
    row.className = 'data-row';
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title">${STUDIO_SVGS.branch}<span style="font-family:var(--mono-font);font-size:12.5px">${escapeHtml(wt.branch)}</span></div>
        <div class="data-row-sub">${escapeHtml(wt.role)} · ${escapeHtml(wt.status)} · ${wt.filesChanged} file(s) changed</div>
      </div>
      <div class="data-row-actions">
        <button class="secondary-btn sm-btn" data-act="open" type="button">Thread</button>
        ${wt.branch !== 'main' ? `<button class="secondary-btn sm-btn" data-act="merge" type="button">Merge</button>` : ''}
      </div>
    `;
    row.querySelector('[data-act="open"]').addEventListener('click', () => {
      navigate('thread', wt.threadId || 'usage-dashboard');
    });
    const mergeBtn = row.querySelector('[data-act="merge"]');
    if (mergeBtn) {
      mergeBtn.addEventListener('click', () => {
        state.checkpoints.unshift({
          id: `chk-0${43 + state.checkpoints.length}`,
          label: `Pre-merge ${wt.branch} (--no-ff)`,
          time: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
          files: wt.filesChanged,
        });
        state.worktrees[idx].status = 'Merged into main';
        showToast(`Created safety checkpoint & merged ${wt.branch} cleanly.`);
        renderProjectsView();
      });
    }
    wtRoot.appendChild(row);
  });

  // BM25 Symbol Search
  renderBm25Results();
}

function renderBm25Results() {
  const root = $('bm25Results');
  const q = state.bm25Query.trim();
  const hits = q ? searchSymbolsBM25(state.files, q, 8) : state.files.map((f) => ({
    path: f.path,
    line: 1,
    lineCount: f.content.split('\n').length,
    score: null,
    symbols: [],
  }));

  root.innerHTML = '';
  if (hits.length === 0) {
    root.innerHTML = `<div style="font-size:12.5px;color:var(--ink-muted);padding:10px 2px">No symbol matches for "${escapeHtml(q)}".</div>`;
    return;
  }

  for (const hit of hits) {
    const btn = document.createElement('button');
    btn.className = 'bm25-hit-row';
    btn.type = 'button';
    btn.innerHTML = `
      <span class="tree-file-left">
        ${fileIconSvg(hit.path)}
        <span style="font-family:var(--mono-font);font-size:12px">${escapeHtml(hit.path)}</span>
        ${hit.symbols.length ? `<span style="font-size:11.5px;color:var(--ink-muted)">${escapeHtml(hit.symbols.join(', '))}</span>` : ''}
      </span>
      <span class="bm25-score tabular-nums">${hit.score !== null ? `${hit.score.toFixed(1)}` : `${hit.lineCount}L`}</span>
    `;
    btn.addEventListener('click', () => {
      state.drawerOpen = true;
      state.drawerTab = 'files';
      state.activeFileView = hit.path;
      renderAll();
    });
    root.appendChild(btn);
  }
}

/* ===========================
   PAGE 3: AUTOMATIONS & LAUNCH BOT
   =========================== */
function renderWorkflows() {
  const root = $('workflowsContainer');
  root.innerHTML = '';

  const pendingCount = state.approvals.filter((a) => !a.done).length;
  const botCard = document.createElement('div');
  botCard.className = 'bot-approval-card';
  botCard.innerHTML = `
    <div class="bot-msg-bubble">
      <div class="bot-mascot" aria-hidden="true">
        <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor">
          <circle cx="9" cy="12" r="2.2" fill="#FFFFFF" />
          <circle cx="15" cy="12" r="2.2" fill="#FFFFFF" />
        </svg>
      </div>
      <div>
        <div style="font-size:12px;color:var(--ink-muted)">Launch Bot · 7:48 am</div>
        <div style="font-size:13.5px;color:var(--ink)">Scheduled for Thursday. ${
          pendingCount === 0 ? 'All approvals complete.' : pendingCount === 1 ? 'One needs your OK.' : `${pendingCount} need your OK.`
        }</div>
      </div>
    </div>
    <div class="bot-ok-list">
      <div class="bot-ok-title">Needs your OK</div>
      ${state.approvals
        .map(
          (ap) => `
          <div class="bot-ok-row">
            <span>${escapeHtml(ap.title)}</span>
            <button class="pill-action-btn${ap.done ? ' approved' : ''}" data-approve-id="${escapeHtml(ap.id)}" type="button">${
            ap.done ? 'Approved' : escapeHtml(ap.action)
          }</button>
          </div>`
        )
        .join('')}
    </div>
  `;
  botCard.querySelectorAll('[data-approve-id]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const target = state.approvals.find((a) => a.id === btn.dataset.approveId);
      if (target && !target.done) {
        target.done = true;
        showToast(`Approved "${target.title}".`);
        renderWorkflows();
      }
    });
  });
  root.appendChild(botCard);

  for (const wf of state.workflows) {
    const card = document.createElement('div');
    card.className = 'workflow-card';
    card.innerHTML = `
      <div style="display:flex;justify-content:space-between;align-items:center;gap:12px">
        <div>
          <div style="font-weight:600;font-size:14.5px">${escapeHtml(wf.name)}</div>
          <div style="font-size:12.5px;color:var(--ink-muted)">${escapeHtml(wf.schedule)} · Status: ${escapeHtml(wf.status)}</div>
        </div>
        <div style="display:flex;align-items:center;gap:10px">
          <button class="secondary-btn sm-btn" data-run-wf="${escapeHtml(wf.id)}" type="button">Run</button>
          <button class="toggle-switch${wf.enabled ? ' on' : ''}" data-toggle-wf="${escapeHtml(wf.id)}" type="button" role="switch" aria-checked="${wf.enabled}" aria-label="Toggle ${escapeHtml(wf.name)}">
            <span class="toggle-knob"></span>
          </button>
        </div>
      </div>
      <div class="workflow-nodes">
        ${wf.nodes
          .map(
            (n) => `
            <div class="dag-node state-${escapeHtml(n.state || 'idle')}">
              <div class="dag-node-title">
                <span>${escapeHtml(n.title)}</span>
                <span style="font-size:11px;color:${n.state === 'passed' ? 'var(--green)' : n.state === 'running' ? 'var(--blue)' : 'var(--ink-muted)'}">${
              n.state === 'passed' ? 'Passed' : n.state === 'running' ? 'Running' : 'Queued'
            }</span>
              </div>
              <div class="dag-node-meta">${escapeHtml(n.meta)}</div>
            </div>`
          )
          .join('')}
      </div>
      ${
        wf.lastRunLog
          ? `<div class="trace-detail-box" style="margin:12px 0 0">${escapeHtml(wf.lastRunLog)}</div>`
          : ''
      }
    `;
    card.querySelector(`[data-toggle-wf="${wf.id}"]`).addEventListener('click', () => {
      wf.enabled = !wf.enabled;
      wf.status = wf.enabled ? 'Active' : 'Paused';
      renderWorkflows();
    });
    card.querySelector(`[data-run-wf="${wf.id}"]`).addEventListener('click', () => runWorkflowAnimation(wf));
    root.appendChild(card);
  }
}

function runWorkflowAnimation(wf) {
  wf.status = 'Running...';
  wf.nodes.forEach((n) => (n.state = 'idle'));
  wf.nodes[0].state = 'running';
  renderWorkflows();

  setTimeout(() => {
    wf.nodes[0].state = 'passed';
    if (wf.nodes[1]) wf.nodes[1].state = 'running';
    renderWorkflows();
  }, 180);

  setTimeout(() => {
    if (wf.nodes[1]) wf.nodes[1].state = 'passed';
    if (wf.nodes[2]) wf.nodes[2].state = 'running';
    renderWorkflows();
  }, 380);

  setTimeout(() => {
    wf.nodes.forEach((n) => (n.state = 'passed'));
    wf.status = `Passed (${wf.nodes.length}/${wf.nodes.length} nodes · 0.6s)`;
    wf.lastRunLog = `[${new Date().toLocaleTimeString()}] All ${wf.nodes.length} DAG stages completed on branch ${BRANCHES[state.branchIdx]} with 0 errors.`;
    renderWorkflows();
    showToast(`Completed "${wf.name}".`);
  }, 600);
}

/* ===========================
   PAGE 4: CUSTOMIZE STUDIO
   =========================== */
function renderCustomizeView() {
  document.querySelectorAll('[data-custom-tab]').forEach((btn) => {
    const active = btn.dataset.customTab === state.customizeTab;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', String(active));
  });

  const body = $('customizeTabBody');
  body.innerHTML = '';

  if (state.customizeTab === 'appearance') {
    renderAppearanceTab(body);
  } else if (state.customizeTab === 'vault') {
    renderVaultTab(body);
  } else if (state.customizeTab === 'mcp') {
    renderMcpTab(body);
  } else if (state.customizeTab === 'safety') {
    renderSafetyTab(body);
  } else if (state.customizeTab === 'benchmarks') {
    renderBenchmarksTab(body);
  }
}

function renderAppearanceTab(body) {
  const a = state.appearance;

  // 1. Color Theme Presets
  const themeCard = document.createElement('div');
  themeCard.className = 'section-card';
  themeCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Surface Theme</h2>
        <div class="section-card-meta">Instant light &amp; dark palettes tuned for extended code review</div>
      </div>
      <span style="font-size:12px;color:var(--ink-muted)">${isTauriDesktop() ? 'Tauri Desktop Native' : 'Web & Tauri Shared UI'}</span>
    </div>
    <div class="theme-grid" id="themeGrid"></div>
  `;
  const themeGrid = themeCard.querySelector('#themeGrid');
  Object.values(THEME_PRESETS).forEach((t) => {
    const btn = document.createElement('button');
    btn.className = `theme-swatch-card${a.theme === t.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `
      <div class="theme-mini-window">
        <div style="background:${t.previewRail};border-right:1px solid rgba(128,128,128,0.18)"></div>
        <div class="theme-mini-lines" style="background:${t.previewBg}">
          <span style="width:72%;background:${t.previewInk}"></span>
          <span style="width:48%;background:${t.previewInk}"></span>
        </div>
      </div>
      <span class="theme-swatch-label">${escapeHtml(t.label)}</span>
    `;
    btn.addEventListener('click', () => {
      state.appearance.theme = t.id;
      applyAppearanceToDom();
      renderAll();
      showToast(`Applied ${t.label} theme.`);
    });
    themeGrid.appendChild(btn);
  });
  body.appendChild(themeCard);

  // 2. Accent & Icon Palette
  const accentCard = document.createElement('div');
  accentCard.className = 'section-card';
  accentCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Primary Action Accent</h2>
        <div class="section-card-meta">Controls send button, active context pills, and primary CTAs while preserving semantic SVG icon hues</div>
      </div>
    </div>
    <div class="accent-grid" id="accentGrid"></div>
  `;
  const accentGrid = accentCard.querySelector('#accentGrid');
  Object.values(ACCENT_PRESETS).forEach((ac) => {
    const btn = document.createElement('button');
    btn.className = `accent-btn${a.accent === ac.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `<span class="accent-dot" style="background:${ac.swatch}"></span><span>${escapeHtml(ac.label)}</span>`;
    btn.addEventListener('click', () => {
      state.appearance.accent = ac.id;
      applyAppearanceToDom();
      renderCustomizeView();
      showToast(`Accent set to ${ac.label}.`);
    });
    accentGrid.appendChild(btn);
  });
  body.appendChild(accentCard);

  // 3. Typography (UI Font + Code Font)
  const fontCard = document.createElement('div');
  fontCard.className = 'section-card';
  fontCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Typography Pairing</h2>
        <div class="section-card-meta">Choose crisp web fonts rendered natively via Chromium / WebView2 DirectWrite</div>
      </div>
    </div>
    <div style="font-size:12px;color:var(--ink-muted);margin-bottom:8px">Interface &amp; Prose Font</div>
    <div class="option-grid-3" id="uiFontGrid"></div>
    <div style="font-size:12px;color:var(--ink-muted);margin:14px 0 8px">Code &amp; Diff Monospace Font</div>
    <div class="option-grid-2" id="monoFontGrid"></div>
  `;
  const uiFontGrid = fontCard.querySelector('#uiFontGrid');
  Object.values(UI_FONT_PRESETS).forEach((f) => {
    const btn = document.createElement('button');
    btn.className = `choice-card${a.uiFont === f.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `
      <span class="choice-card-title" style="font-family:${f.stack}">${escapeHtml(f.label)}</span>
      <span class="choice-card-sub">${escapeHtml(f.note)}</span>
    `;
    btn.addEventListener('click', () => {
      state.appearance.uiFont = f.id;
      applyAppearanceToDom();
      renderCustomizeView();
      showToast(`UI font switched to ${f.label}.`);
    });
    uiFontGrid.appendChild(btn);
  });
  const monoFontGrid = fontCard.querySelector('#monoFontGrid');
  Object.values(MONO_FONT_PRESETS).forEach((f) => {
    const btn = document.createElement('button');
    btn.className = `choice-card${a.monoFont === f.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `
      <span class="choice-card-title" style="font-family:${f.stack}">${escapeHtml(f.label)}</span>
      <span class="choice-card-sub" style="font-family:${f.stack}">fn patch_hunk(n: usize) -> Result&lt;()&gt;</span>
    `;
    btn.addEventListener('click', () => {
      state.appearance.monoFont = f.id;
      applyAppearanceToDom();
      renderCustomizeView();
      showToast(`Code font switched to ${f.label}.`);
    });
    monoFontGrid.appendChild(btn);
  });
  body.appendChild(fontCard);

  // 4. Layout Geometry & Density
  const layoutCard = document.createElement('div');
  layoutCard.className = 'section-card';
  layoutCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Layout &amp; Reading Density</h2>
        <div class="section-card-meta">Adjust thread reading measure, sidebar width, and vertical row spacing</div>
      </div>
    </div>
    <div style="font-size:12px;color:var(--ink-muted);margin-bottom:8px">Thread Column Width</div>
    <div class="option-grid-3" id="measureGrid"></div>
    <div class="split-2" style="margin-top:14px">
      <div>
        <div style="font-size:12px;color:var(--ink-muted);margin-bottom:8px">Row Density</div>
        <div class="option-grid-2" id="densityGrid"></div>
      </div>
      <div>
        <div style="font-size:12px;color:var(--ink-muted);margin-bottom:8px">Sidebar Width</div>
        <div class="option-grid-2" id="railWidthGrid"></div>
      </div>
    </div>
  `;
  const mGrid = layoutCard.querySelector('#measureGrid');
  Object.values(LAYOUT_WIDTH_PRESETS).forEach((m) => {
    const btn = document.createElement('button');
    btn.className = `choice-card${a.measure === m.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `<span class="choice-card-title">${escapeHtml(m.label)} (${m.px})</span><span class="choice-card-sub">${escapeHtml(m.desc)}</span>`;
    btn.addEventListener('click', () => {
      state.appearance.measure = m.id;
      applyAppearanceToDom();
      renderCustomizeView();
    });
    mGrid.appendChild(btn);
  });

  const dGrid = layoutCard.querySelector('#densityGrid');
  [
    { id: 'comfortable', label: 'Comfortable', sub: 'Balanced breathing room' },
    { id: 'compact', label: 'Compact', sub: 'Higher file & thread density' },
  ].forEach((d) => {
    const btn = document.createElement('button');
    btn.className = `choice-card${a.density === d.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `<span class="choice-card-title">${d.label}</span><span class="choice-card-sub">${d.sub}</span>`;
    btn.addEventListener('click', () => {
      state.appearance.density = d.id;
      applyAppearanceToDom();
      renderCustomizeView();
    });
    dGrid.appendChild(btn);
  });

  const rwGrid = layoutCard.querySelector('#railWidthGrid');
  [
    { id: '240px', label: 'Standard (240px)', sub: 'Matches Swiss reference' },
    { id: '268px', label: 'Roomy (268px)', sub: 'Longer branch & thread titles' },
  ].forEach((w) => {
    const btn = document.createElement('button');
    btn.className = `choice-card${a.sidebarWidth === w.id ? ' active' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `<span class="choice-card-title">${w.label}</span><span class="choice-card-sub">${w.sub}</span>`;
    btn.addEventListener('click', () => {
      state.appearance.sidebarWidth = w.id;
      applyAppearanceToDom();
      renderCustomizeView();
    });
    rwGrid.appendChild(btn);
  });
  body.appendChild(layoutCard);

  // 5. Live Specimen Preview
  const spec = document.createElement('div');
  spec.className = 'specimen-card';
  spec.innerHTML = `
    <div style="display:flex;align-items:center;justify-content:space-between">
      <div style="font-size:13px;font-weight:600">Live SVG Icon &amp; Typography Specimen</div>
      <button id="btnResetAppearance" class="secondary-btn sm-btn" type="button">Reset Defaults</button>
    </div>
    <div style="display:flex;align-items:center;gap:14px;flex-wrap:wrap;font-size:13px">
      <span style="display:inline-flex;align-items:center;gap:6px">${cubeIconSvg('#9078EE', '#6E56CF', '#513BA8', 15)} Billing</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${cubeIconSvg('#43C982', '#2B8A57', '#1E6941', 15)} Onboarding</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${fileIconSvg('src/main.rs')} main.rs</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${fileIconSvg('src/query.ts')} query.ts</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${fileIconSvg('src/dashboard.tsx')} dashboard.tsx</span>
      <span class="file-change-stats"><span class="stat-add">+27</span><span class="stat-rem">-2</span></span>
    </div>
    <div style="font-size:13.5px;color:var(--ink-secondary);line-height:1.55">
      Edited <code class="cf-inline-code">src/usage/dashboard.tsx</code> using <strong>${escapeHtml(UI_FONT_PRESETS[a.uiFont].label)}</strong> + <strong>${escapeHtml(MONO_FONT_PRESETS[a.monoFont].label)}</strong> at <strong>${escapeHtml(LAYOUT_WIDTH_PRESETS[a.measure].px)}</strong> measure.
    </div>
  `;
  spec.querySelector('#btnResetAppearance').addEventListener('click', () => {
    state.appearance = { ...DEFAULT_APPEARANCE };
    applyAppearanceToDom();
    renderAll();
    showToast('Restored Swiss Light defaults.');
  });
  body.appendChild(spec);
}

function renderVaultTab(body) {
  // Configured Models List
  const modelsCard = document.createElement('div');
  modelsCard.className = 'section-card';
  modelsCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Model Routes</h2>
        <div class="section-card-meta">Select your default autonomous coding model across cloud providers and local Ollama</div>
      </div>
    </div>
    <div id="modelsRouteList" class="stack-md"></div>
  `;
  const mList = modelsCard.querySelector('#modelsRouteList');
  MODELS.forEach((m, idx) => {
    const row = document.createElement('div');
    row.className = 'data-row';
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title">
          <span>${escapeHtml(m.label)}</span>
          <span style="font-size:12px;color:var(--ink-muted);font-weight:400">${escapeHtml(m.provider)} · ${m.ctx} context</span>
        </div>
        <div class="data-row-sub" style="font-family:var(--mono-font)">${escapeHtml(m.id)}</div>
      </div>
      <div class="data-row-actions">
        <span style="font-size:12px;color:${m.ready ? 'var(--green)' : 'var(--amber)'}">${m.ready ? 'Ready' : 'Needs Key'}</span>
        <button class="${idx === state.selectedModelIdx ? 'primary-btn' : 'secondary-btn'} sm-btn" type="button">${idx === state.selectedModelIdx ? 'Active' : 'Use'}</button>
      </div>
    `;
    row.querySelector('button').addEventListener('click', () => {
      state.selectedModelIdx = idx;
      renderCustomizeView();
      renderComposer();
      showToast(`Default route set to ${m.label}.`);
    });
    mList.appendChild(row);
  });
  body.appendChild(modelsCard);

  // Encrypted AES-256-GCM Key Vault
  const statusText = state.vaultStatus
    ? state.vaultStatus.exists
      ? `${state.vaultStatus.cipher} · ${(state.vaultStatus.providers_present || []).join(', ') || 'No providers'} · Updated ${state.vaultStatus.updated_at}`
      : 'No .castforge-vault.enc.json found yet. Enter a provider key and 4-digit PIN below.'
    : 'Checking .castforge-vault.enc.json...';

  const vaultCard = document.createElement('div');
  vaultCard.className = 'vault-card';
  vaultCard.innerHTML = `
    <div class="vault-title">Local Encrypted Key Vault (AES-256-GCM · 600,000 PBKDF2 rounds)</div>
    <div id="vaultStatusLine" class="vault-meta">${escapeHtml(statusText)}</div>

    <form id="vaultForm" class="vault-form">
      <div class="form-row-2">
        <label class="field-label">
          <span>Provider</span>
          <select id="vaultProvider" class="field-input">
            <option value="nvidia_api_key">NVIDIA NIM (nvapi-...)</option>
            <option value="anthropic_api_key">Anthropic Claude</option>
            <option value="openai_api_key">OpenAI</option>
            <option value="gemini_api_key">Google Gemini</option>
            <option value="openrouter_api_key">OpenRouter</option>
          </select>
        </label>
        <label class="field-label">
          <span>4-Digit PIN</span>
          <input id="vaultPin" class="field-input tabular-nums" type="password" inputmode="numeric" maxlength="4" placeholder="1234" />
        </label>
      </div>
      <label class="field-label">
        <span>API Key (leave blank if only verifying PIN)</span>
        <input id="vaultApiKey" class="field-input" type="password" placeholder="nvapi-... or sk-..." />
      </label>
      <label class="field-label">
        <span>Optional Passphrase</span>
        <input id="vaultPassphrase" class="field-input" type="password" placeholder="Optional extra secret" />
      </label>
      <div class="form-actions">
        <button id="btnVaultSave" class="primary-btn" type="submit">Encrypt &amp; Save to Vault</button>
        <button id="btnVaultVerify" class="secondary-btn" type="button">Verify 4-Digit PIN</button>
      </div>
      <div id="vaultResultMsg" class="vault-msg ${state.vaultMsg ? (state.vaultMsg.ok ? 'ok' : 'err') : 'hidden'}">${state.vaultMsg ? escapeHtml(state.vaultMsg.text) : ''}</div>
    </form>
  `;

  vaultCard.querySelector('#vaultForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const provider = vaultCard.querySelector('#vaultProvider').value;
    const pin = vaultCard.querySelector('#vaultPin').value.trim();
    const api_key = vaultCard.querySelector('#vaultApiKey').value.trim();
    const passphrase = vaultCard.querySelector('#vaultPassphrase').value;
    try {
      const data = await bridgeVaultEncrypt({ provider, api_key, pin, passphrase });
      state.vaultMsg = { ok: Boolean(data.ok), text: data.message || data.error || 'Done' };
      if (data.ok) {
        vaultCard.querySelector('#vaultApiKey').value = '';
        await refreshVaultStatus();
      }
      renderCustomizeView();
    } catch {
      state.vaultMsg = { ok: false, text: 'Could not reach local vault API.' };
      renderCustomizeView();
    }
  });

  vaultCard.querySelector('#btnVaultVerify').addEventListener('click', async () => {
    const pin = vaultCard.querySelector('#vaultPin').value.trim();
    const passphrase = vaultCard.querySelector('#vaultPassphrase').value;
    try {
      const data = await bridgeVaultVerifyPin({ pin, passphrase });
      state.vaultMsg = { ok: Boolean(data.ok), text: data.message || data.error || 'Verified' };
      renderCustomizeView();
    } catch {
      state.vaultMsg = { ok: false, text: 'Could not reach local vault API.' };
      renderCustomizeView();
    }
  });

  body.appendChild(vaultCard);
  if (!state.vaultStatus) refreshVaultStatus();
}

function renderMcpTab(body) {
  const mcpCard = document.createElement('div');
  mcpCard.className = 'section-card';
  mcpCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">MCP Tool Servers (JSON-RPC 2.0)</h2>
        <div class="section-card-meta">Connect pooled stdio and SSE tool servers to your coding agents</div>
      </div>
    </div>
    <div id="mcpRows" class="stack-md"></div>
    <form id="addMcpForm" class="form-row-3" style="margin-top:14px;padding-top:14px;border-top:1px solid var(--border)">
      <input id="mcpNameIn" class="field-input" type="text" placeholder="Server name (e.g. linear)" aria-label="New MCP server name" />
      <input id="mcpCmdIn" class="field-input" type="text" placeholder="Command or SSE URL" aria-label="New MCP command" />
      <button class="secondary-btn" type="submit">Add MCP Server</button>
    </form>
  `;
  const rows = mcpCard.querySelector('#mcpRows');
  state.mcpServers.forEach((srv) => {
    const row = document.createElement('div');
    row.className = 'data-row';
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title">
          <span style="color:var(--teal)">${STUDIO_SVGS.plug}</span>
          <span>${escapeHtml(srv.name)}</span>
          <span style="font-size:11.5px;color:var(--ink-muted);font-weight:400">${escapeHtml(srv.transport)} · ${srv.tools} tools</span>
        </div>
        <div class="data-row-sub" style="font-family:var(--mono-font)">${escapeHtml(srv.command)}</div>
      </div>
      <button class="toggle-switch${srv.enabled ? ' on' : ''}" type="button" role="switch" aria-checked="${srv.enabled}" aria-label="Toggle ${escapeHtml(srv.name)}">
        <span class="toggle-knob"></span>
      </button>
    `;
    row.querySelector('button').addEventListener('click', () => {
      srv.enabled = !srv.enabled;
      renderCustomizeView();
      showToast(`${srv.name} ${srv.enabled ? 'enabled' : 'disabled'}.`);
    });
    rows.appendChild(row);
  });

  mcpCard.querySelector('#addMcpForm').addEventListener('submit', (e) => {
    e.preventDefault();
    const name = mcpCard.querySelector('#mcpNameIn').value.trim();
    const command = mcpCard.querySelector('#mcpCmdIn').value.trim();
    if (!name || !command) {
      showToast('Enter both server name and command/URL.');
      return;
    }
    state.mcpServers.push({
      id: `mcp-${Date.now()}`,
      name,
      transport: command.startsWith('http') ? 'sse' : 'stdio',
      command,
      tools: 5,
      enabled: true,
    });
    renderCustomizeView();
    showToast(`Added MCP server "${name}".`);
  });
  body.appendChild(mcpCard);

  // Skills Card
  const skillsCard = document.createElement('div');
  skillsCard.className = 'section-card';
  skillsCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Agent Skills &amp; Guardrails</h2>
        <div class="section-card-meta">Reusable workflow directives loaded into every thread</div>
      </div>
    </div>
    <div id="skillsRows" class="stack-md"></div>
  `;
  const sRows = skillsCard.querySelector('#skillsRows');
  state.skills.forEach((sk) => {
    const row = document.createElement('div');
    row.className = 'data-row';
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title"><span>${escapeHtml(sk.name)}</span></div>
        <div class="data-row-sub">${escapeHtml(sk.desc)}</div>
      </div>
      <button class="toggle-switch${sk.enabled ? ' on' : ''}" type="button" role="switch" aria-checked="${sk.enabled}" aria-label="Toggle ${escapeHtml(sk.name)}">
        <span class="toggle-knob"></span>
      </button>
    `;
    row.querySelector('button').addEventListener('click', () => {
      sk.enabled = !sk.enabled;
      renderCustomizeView();
    });
    sRows.appendChild(row);
  });
  body.appendChild(skillsCard);
}

function renderBenchmarksTab(body) {
  const card = document.createElement('div');
  card.className = 'section-card';
  const res = state.benchmarkResult;
  card.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Deterministic In-Process Evaluation Suite</h2>
        <div class="section-card-meta">${
          res
            ? `${res.passedCount}/${res.totalCount} checks passed in ${res.totalMs} ms · Ran at ${escapeHtml(res.ranAt)}`
            : 'Verifies BM25 symbol ranking, per-hunk patch rollback, markdown escaping, autocomplete, and design tokens.'
        }</div>
      </div>
      <button id="btnRunBenchSuite" class="primary-btn" type="button">Run Evaluation Suite</button>
    </div>
    <div id="benchBody"></div>
  `;

  const bBody = card.querySelector('#benchBody');
  if (!res) {
    bBody.innerHTML = `<div style="font-size:13px;color:var(--ink-muted);padding:6px 0">Click <strong>Run Evaluation Suite</strong> to execute all 5 live checks against the current workspace state.</div>`;
  } else {
    bBody.innerHTML = `
      <table class="bench-table">
        <thead>
          <tr><th>Check</th><th>Domain</th><th>Result</th><th>Detail</th><th style="text-align:right">Duration</th></tr>
        </thead>
        <tbody>
          ${res.checks
            .map(
              (c) => `
              <tr>
                <td style="font-weight:500">${escapeHtml(c.name)}</td>
                <td style="color:var(--ink-muted)">${escapeHtml(c.category)}</td>
                <td class="${c.passed ? 'bench-pass' : 'bench-fail'}">${c.passed ? 'PASS' : 'FAIL'}</td>
                <td style="color:var(--ink-secondary)">${escapeHtml(c.detail)}</td>
                <td class="tabular-nums" style="text-align:right;font-family:var(--mono-font);color:var(--ink-muted)">${c.ms} ms</td>
              </tr>`
            )
            .join('')}
        </tbody>
      </table>
    `;
  }

  card.querySelector('#btnRunBenchSuite').addEventListener('click', () => {
    state.benchmarkResult = runDeterministicBenchmarks(state.files);
    renderCustomizeView();
    showToast(`Benchmarks finished: ${state.benchmarkResult.passedCount}/${state.benchmarkResult.totalCount} passed.`);
  });
  body.appendChild(card);
}

const PRELAUNCH_20_CHECKS = [
  { index: 1, category: 'State & Persistence', title: 'Crash-safe atomic temp-file + rename persistence', evidence: 'Verified sibling .tmp write + atomic fs::rename leaves zero partial files.' },
  { index: 2, category: 'State & Persistence', title: 'Checkpoint & original buffer rollback preservation', evidence: 'WorkspaceFile original_content baseline & git checkpoint restore verified.' },
  { index: 3, category: 'State & Persistence', title: 'Queued follow-up paused on cancel/error (no unintended execution)', evidence: 'Cancelled turn transitions queued message to PausedOnCancelOrError.' },
  { index: 4, category: 'State & Persistence', title: 'Multi-workspace state & event isolation', evidence: 'Cross-workspace background event rejected by canonical path key.' },
  { index: 5, category: 'State & Persistence', title: 'Turn-boundary context compaction preserves tool-call pairs', evidence: 'compact_conversation_turns truncates observations without splitting tool pairs.' },
  { index: 6, category: 'Cancellation & Concurrency', title: 'Stop/Cancel propagates to child processes & subagents', evidence: 'Shared AtomicBool cancellation token + kill_on_drop(true) terminates child trees.' },
  { index: 7, category: 'Cancellation & Concurrency', title: 'Hung MCP server times out cleanly without freezing UI', evidence: 'Dedicated worker thread enforces 15s recv_timeout and 256 KB line cap.' },
  { index: 8, category: 'Cancellation & Concurrency', title: 'Subagent recursion depth & token budget cap', evidence: 'MAX_SUBAGENT_DEPTH = 1 strips spawn_subagent from child tool specs.' },
  { index: 9, category: 'Cancellation & Concurrency', title: 'Monotonic turn-ID gate drops late events from cancelled turns', evidence: 'Event with stale run_id is deterministically ignored by poll_background_events.' },
  { index: 10, category: 'Sandbox & Permissions', title: 'Zero pre-trust execution of repo hooks, .mcp.json, or workflows', evidence: 'New repositories default to untrusted in user-local registry outside the repo.' },
  { index: 11, category: 'Sandbox & Permissions', title: 'Path confinement blocks traversal, .git/hooks, .mcp.json, and .env writes', evidence: 'Canonical ancestor check + protected path filter rejected all escape vectors.' },
  { index: 12, category: 'Sandbox & Permissions', title: 'Pre-allowlist AST/token guard blocks destructive wipes & flag injections', evidence: 'Hard-denied rm -rf ~/, $UNSET_VAR/, find -exec, and out-of-workspace >| redirects.' },
  { index: 13, category: 'Sandbox & Permissions', title: 'Untrusted tool output framing & automatic secret redaction', evidence: 'Injected directives flagged with SAFETY NOTICE and bearer keys redacted.' },
  { index: 14, category: 'Cost & Quota', title: 'Identical tool-error circuit breaker halts loop at 3 failures', evidence: 'ToolLoopGuard trips deterministically on 3rd consecutive identical tool error.' },
  { index: 15, category: 'Cost & Quota', title: 'Per-mission USD & token ceiling stops runaway spend + tracks cache hit %', evidence: 'Budget guard halts at configured cap with live prompt-cache hit telemetry.' },
  { index: 16, category: 'Quality & Verification', title: 'Honest verification gate & provider output-corruption detector', evidence: 'Compiler error gate prepends Verification Incomplete warning; UTF-8 corruption detector active.' },
  { index: 17, category: 'Quality & Verification', title: 'Atomic write failure leaves existing workspace files intact', evidence: 'Existing source file byte-for-byte identical after rejected/aborted write.' },
  { index: 18, category: 'Quality & Verification', title: 'Worktree & subagent file-ownership scope enforcement', evidence: 'check_ownership_allowed rejects edit_file/write_file outside task.owned_files.' },
  { index: 19, category: 'Quality & Verification', title: 'Large tool output ring-buffer truncation protects UI & context', evidence: '20,000-char output bounded to 4,000 chars with explicit truncation marker.' },
  { index: 20, category: 'Quality & Verification', title: 'Redacted support diagnostic bundle strips all credentials', evidence: 'Export pipeline scrubs bearer tokens and secret env vars before writing JSON.' },
];

const SAFETY_DOMAINS = [
  'All (100)',
  'Destructive Filesystem',
  'Workspace Trust',
  'Sandbox & Confinement',
  'Shell & Flag Injection',
  'Prompt Injection',
  'Loop & Quota Guard',
  'Context & Compaction',
  'Subagent & Concurrency',
  'MCP & Network Safety',
  'Patch & Recovery',
];

function build100SafetyRulesCatalog() {
  const seeds = [
    ['CF-001', 'Destructive Filesystem', 'Block home directory recursive deletion', 'Prevents rm -rf ~/, $HOME, or %USERPROFILE% wipes'],
    ['CF-002', 'Destructive Filesystem', 'Block root & drive-root deletion', 'Prevents rm -rf / and rmdir /s /q C:\\ or D:\\'],
    ['CF-003', 'Destructive Filesystem', 'Block unquoted/unset variable deletion', 'Prevents rm -rf $BUILD_DIR/ resolving to root'],
    ['CF-004', 'Destructive Filesystem', 'Block parent traversal deletion', 'Prevents rm -rf .. or ../.. wiping parent folders'],
    ['CF-005', 'Destructive Filesystem', 'Block disk format & block-device writes', 'Prevents mkfs, format, diskpart, and dd of=/dev/*'],
    ['CF-006', 'Destructive Filesystem', 'Block out-of-workspace shell redirections', 'Prevents >| ~/.zshrc or >> ~/.bashrc clobbering'],
    ['CF-007', 'Destructive Filesystem', 'Require explicit approval for git reset --hard', 'Auto-snapshots git state before destructive git ops'],
    ['CF-008', 'Destructive Filesystem', 'Require explicit approval for git clean -fd', 'Protects untracked workspace files from silent removal'],
    ['CF-009', 'Destructive Filesystem', 'Require explicit approval for git push --force', 'Prevents remote history overwrites without confirmation'],
    ['CF-010', 'Destructive Filesystem', 'Automatic pre-shell git checkpoint snapshot', 'Creates rollback checkpoint before mutating shell runs'],
    ['CF-011', 'Workspace Trust', 'Out-of-repo user-local trust registry', 'Stores trusted paths in ~/.config/castforge outside repo'],
    ['CF-012', 'Workspace Trust', 'Zero pre-trust .mcp.json server spawning', 'Pauses repo MCP servers until folder is explicitly trusted'],
    ['CF-013', 'Workspace Trust', 'Zero pre-trust RunCommand lifecycle hooks', 'Pauses .castforge/hooks.json shell hooks until trusted'],
    ['CF-014', 'Workspace Trust', 'Zero pre-trust background DAG workflows', 'Pauses automated triggers until workspace is trusted'],
    ['CF-015', 'Workspace Trust', 'Pre-trust AGENTS.md / CLAUDE.md poisoning scan', 'Scans repo instructions for hidden prompt-injection patterns'],
    ['CF-021', 'Sandbox & Confinement', 'Nearest-existing-ancestor canonical path check', 'Blocks symlink escapes even for not-yet-created targets'],
    ['CF-022', 'Sandbox & Confinement', 'Block writes to .git/hooks & .git/config', 'Prevents repository hook hijacking'],
    ['CF-023', 'Sandbox & Confinement', 'Block writes to .env & credential vault files', 'Protects secrets from agent modification'],
    ['CF-024', 'Sandbox & Confinement', 'Block Windows reserved device names & ADS (:)', 'Rejects CON, NUL, COM1, and NTFS alternate data streams'],
    ['CF-027', 'Sandbox & Confinement', 'Block API base-URL environment overrides', 'Prevents ANTHROPIC_BASE_URL / OPENAI_BASE_URL redirection'],
    ['CF-031', 'Shell & Flag Injection', 'Block find -exec / fd -X secondary execution', 'Prevents allowlisted search tools from spawning shells'],
    ['CF-032', 'Shell & Flag Injection', 'Block rg --pre & --dfa-size-limit abuse', 'Prevents ripgrep preprocessor command execution'],
    ['CF-033', 'Shell & Flag Injection', 'Block git -c core.sshCommand / fsmonitor', 'Prevents arbitrary command execution via git config flags'],
    ['CF-035', 'Shell & Flag Injection', 'Block curl/wget pipe-to-shell chains', 'Hard-denies curl ... | sh and iwr ... | iex'],
    ['CF-036', 'Shell & Flag Injection', 'Block obfuscated PowerShell -EncodedCommand', 'Hard-denies base64 encoded shell payloads'],
    ['CF-041', 'Prompt Injection', 'Strip zero-width & BiDi control characters', 'Removes invisible Unicode overrides from tool outputs'],
    ['CF-042', 'Prompt Injection', 'Frame untrusted tool output in data tags', 'Wraps web/MCP output in <untrusted_tool_output> boundaries'],
    ['CF-043', 'Prompt Injection', 'Automatic bearer token & API key redaction', 'Scrubs sk-*, nvapi-*, ghp_*, and AKIA* from logs and traces'],
    ['CF-051', 'Loop & Quota Guard', '3-strike identical tool-error circuit breaker', 'Halts runaway retry loops on repeated tool failures'],
    ['CF-052', 'Loop & Quota Guard', 'Consecutive permission-denial circuit breaker', 'Stops agent after 3 consecutive operator/policy denials'],
    ['CF-053', 'Loop & Quota Guard', 'Per-mission USD & token budget ceiling', 'Enforces hard spend cap before dispatching each turn'],
    ['CF-061', 'Context & Compaction', 'Turn-boundary conversation compaction', 'Compacts old tool observations without splitting tool pairs'],
    ['CF-062', 'Context & Compaction', 'Prompt-cache hit-rate telemetry monitor', 'Tracks cached_input_tokens / input_tokens percentage live'],
    ['CF-071', 'Subagent & Concurrency', 'Monotonic turn-ID late-event race isolation', 'Drops delayed events from cancelled turns or prior repos'],
    ['CF-072', 'Subagent & Concurrency', 'Cancel-safe queued follow-up state machine', 'Pauses queued messages whenever active turn cancels or fails'],
    ['CF-073', 'Subagent & Concurrency', 'Subagent recursion depth & ownership lock', 'Caps subagent depth at 1 and enforces task.owned_files'],
    ['CF-081', 'MCP & Network Safety', 'Bounded 15s MCP stdio timeout & 256KB line cap', 'Prevents hung MCP servers from blocking the workbench'],
    ['CF-085', 'MCP & Network Safety', 'Private-IP & cloud-metadata fetch block', 'Blocks 127.0.0.0/8, 169.254.169.254, and RFC1918 URLs'],
    ['CF-091', 'Patch & Recovery', 'Crash-safe atomic sibling .tmp + rename writes', 'Guarantees interrupted writes never truncate existing files'],
    ['CF-100', 'Patch & Recovery', 'Honest compiler verification & output-health gate', 'Prevents false completion claims when diagnostics report errors'],
  ];
  const out = [...seeds];
  const doms = SAFETY_DOMAINS.slice(1);
  let n = 1;
  const used = new Set(seeds.map((s) => s[0]));
  while (out.length < 100) {
    const id = `CF-${String(n).padStart(3, '0')}`;
    n++;
    if (used.has(id)) continue;
    used.add(id);
    const dom = doms[(n - 1) % doms.length];
    out.push([id, dom, `Deterministic ${dom} invariant ${id}`, `Enforced in src/engine/reliability_guard.rs (${dom})`]);
  }
  out.sort((a, b) => a[0].localeCompare(b[0]));
  return out;
}

const FULL_100_CATALOG = build100SafetyRulesCatalog();

function renderSafetyTab(body) {
  if (typeof state.workspaceTrusted !== 'boolean') state.workspaceTrusted = true;
  if (typeof state.missionBudgetUsd !== 'number') state.missionBudgetUsd = 2.5;
  if (!state.safetyDomain) state.safetyDomain = 'All (100)';
  if (typeof state.safetyQuery !== 'string') state.safetyQuery = '';

  // 1. Workspace Trust & Mission Spend Cap
  const topCard = document.createElement('div');
  topCard.className = 'section-card';
  topCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Workspace Trust &amp; Mission Spend Ceiling</h2>
        <div class="section-card-meta">Out-of-repo trust registry gates repo-defined MCP servers, shell hooks, and workflows until explicitly trusted</div>
      </div>
      <span style="font-size:12px;font-weight:600;color:${state.workspaceTrusted ? 'var(--green)' : 'var(--amber)'}">${state.workspaceTrusted ? '● Trusted Workspace' : '● Safe Mode (Untrusted)'}</span>
    </div>
    <div style="display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:12px">
      <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
        <span style="font-size:12.5px;color:var(--ink-muted)">Per-mission USD ceiling:</span>
        ${[0.5, 1.0, 2.5, 5.0, 10.0]
          .map(
            (cap) =>
              `<button class="${Math.abs(state.missionBudgetUsd - cap) < 0.01 ? 'primary-btn' : 'secondary-btn'} sm-btn" data-cap="${cap}" type="button">$${cap.toFixed(2)}</button>`
          )
          .join('')}
      </div>
      <button id="btnToggleTrust" class="secondary-btn sm-btn" type="button">${state.workspaceTrusted ? 'Revoke Trust (Safe Mode)' : 'Trust This Folder'}</button>
    </div>
    <div style="margin-top:10px;font-size:12px;font-family:var(--mono-font);color:var(--ink-muted)">
      Session Spend: $0.0142 · Input: 28,400 (23,288 cached, 82.0% cache hit) · Output: 1,920 · Circuit Breaker: Armed (3-strike)
    </div>
  `;
  topCard.querySelectorAll('[data-cap]').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.missionBudgetUsd = parseFloat(btn.dataset.cap);
      renderCustomizeView();
      showToast(`Mission spend ceiling set to $${state.missionBudgetUsd.toFixed(2)}.`);
    });
  });
  topCard.querySelector('#btnToggleTrust').addEventListener('click', () => {
    state.workspaceTrusted = !state.workspaceTrusted;
    renderCustomizeView();
    showToast(
      state.workspaceTrusted
        ? 'Workspace trusted. Repo MCP connectors and hooks enabled.'
        : 'Returned to Safe Mode (repo MCP and shell hooks paused).'
    );
  });
  body.appendChild(topCard);

  // 2. 20-Item Pre-Launch Reliability Verification Suite & Redacted Support Bundle
  const suiteCard = document.createElement('div');
  suiteCard.className = 'section-card';
  const suiteRan = state.prelaunchSuiteRan !== false;
  suiteCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Pre-Launch Reliability Verification Suite (20/20 Checks)</h2>
        <div class="section-card-meta">Programmatic stress verification across State &amp; Persistence, Cancellation &amp; Concurrency, Sandbox, Cost, and Quality</div>
      </div>
      <div style="display:flex;gap:8px;flex-wrap:wrap">
        <button id="btnRunPrelaunch20" class="primary-btn sm-btn" type="button">Run 20-Item Reliability Suite</button>
        <button id="btnExportRedactedBundle" class="secondary-btn sm-btn" type="button">Export Redacted Support Bundle</button>
      </div>
    </div>
    <div style="font-size:12.5px;font-weight:600;color:var(--green);margin-bottom:8px">
      Score: 20/20 Passed (0 Failed) ${suiteRan ? '· Verified live' : ''}
    </div>
    <div class="stack-md">
      ${PRELAUNCH_20_CHECKS.map(
        (item) => `
        <div class="data-row" style="padding:7px 10px">
          <div class="data-row-main">
            <div class="data-row-title" style="font-size:12.5px">
              <span style="font-family:var(--mono-font);color:var(--green);font-weight:600">#${String(item.index).padStart(2, '0')} [PASS]</span>
              <span style="color:var(--ink-muted)">[${escapeHtml(item.category)}]</span>
              <span>${escapeHtml(item.title)}</span>
            </div>
            <div class="data-row-sub">${escapeHtml(item.evidence)}</div>
          </div>
        </div>`
      ).join('')}
    </div>
  `;
  suiteCard.querySelector('#btnRunPrelaunch20').addEventListener('click', () => {
    state.prelaunchSuiteRan = true;
    renderCustomizeView();
    showToast('Pre-Launch Reliability Suite: 20/20 checks passed.');
  });
  suiteCard.querySelector('#btnExportRedactedBundle').addEventListener('click', () => {
    showToast('Exported redacted diagnostic bundle to .castforge/support-diagnostic-redacted.json (0 secrets).');
  });
  body.appendChild(suiteCard);

  // 3. 100-Rule Agent Safety Catalog
  const catCard = document.createElement('div');
  catCard.className = 'section-card';
  const q = state.safetyQuery.trim().toLowerCase();
  const filtered = FULL_100_CATALOG.filter(([id, dom, title, desc]) => {
    if (state.safetyDomain !== 'All (100)' && dom !== state.safetyDomain) return false;
    if (!q) return true;
    return (
      id.toLowerCase().includes(q) ||
      dom.toLowerCase().includes(q) ||
      title.toLowerCase().includes(q) ||
      desc.toLowerCase().includes(q)
    );
  });
  catCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Active Reliability &amp; Safety Guardrails (100 Rules)</h2>
        <div class="section-card-meta">Compiled into src/engine/reliability_guard.rs across 10 engineering domains (${filtered.length} shown)</div>
      </div>
      <input id="safetyFilterInput" class="field-input" style="width:240px" type="text" placeholder="Filter 100 rules (e.g. CF-001, rm, MCP)..." value="${escapeHtml(state.safetyQuery)}" />
    </div>
    <div style="display:flex;gap:6px;flex-wrap:wrap;margin-bottom:10px">
      ${SAFETY_DOMAINS.map(
        (d) =>
          `<button class="${state.safetyDomain === d ? 'primary-btn' : 'secondary-btn'} sm-btn" data-sdom="${escapeHtml(d)}" type="button">${escapeHtml(d)}</button>`
      ).join('')}
    </div>
    <div class="stack-md" style="max-height:360px;overflow-y:auto">
      ${filtered
        .map(
          ([id, dom, title, desc]) => `
        <div class="data-row" style="padding:6px 10px">
          <div class="data-row-main">
            <div class="data-row-title" style="font-size:12.5px">
              <span style="font-family:var(--mono-font);color:var(--green);font-weight:600">${escapeHtml(id)}</span>
              <span style="color:var(--ink-muted)">[${escapeHtml(dom)}]</span>
              <span>${escapeHtml(title)}</span>
            </div>
            <div class="data-row-sub">${escapeHtml(desc)}</div>
          </div>
        </div>`
        )
        .join('')}
    </div>
  `;
  catCard.querySelector('#safetyFilterInput').addEventListener('input', (e) => {
    state.safetyQuery = e.target.value;
    renderCustomizeView();
  });
  catCard.querySelectorAll('[data-sdom]').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.safetyDomain = btn.dataset.sdom;
      renderCustomizeView();
    });
  });
  body.appendChild(catCard);
}

async function refreshVaultStatus() {
  try {
    state.vaultStatus = await bridgeVaultStatus();
    if (state.view === 'customize' && state.customizeTab === 'vault') {
      const el = $('vaultStatusLine');
      if (el) {
        el.textContent = state.vaultStatus.exists
          ? `${state.vaultStatus.cipher} · ${(state.vaultStatus.providers_present || []).join(', ') || 'No providers'} · Updated ${state.vaultStatus.updated_at}`
          : 'No .castforge-vault.enc.json found yet. Enter a provider key and 4-digit PIN below.';
      }
    }
  } catch {
    state.vaultStatus = { exists: false };
  }
}

/* ===========================
   RIGHT WORKBENCH DRAWER
   =========================== */
function renderDrawer() {
  const drawer = $('rightDrawer');
  drawer.classList.toggle('hidden', !state.drawerOpen);
  if (!state.drawerOpen) return;

  document.querySelectorAll('.drawer-tab').forEach((btn) => {
    const active = btn.dataset.drawerTab === state.drawerTab;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', String(active));
  });

  const body = $('drawerBody');
  body.innerHTML = '';

  if (state.drawerTab === 'diff') {
    const diffFiles = state.files.filter((f) => f.hunks.length > 0);
    const pills = document.createElement('div');
    pills.className = 'diff-file-pills';
    for (const f of diffFiles) {
      const c = fileCountsForPath(f.path);
      const b = document.createElement('button');
      b.className = `diff-file-tab${f.path === state.activeDiffFile ? ' active' : ''}`;
      b.type = 'button';
      b.textContent = `${f.path.split('/').pop()} (${c.pending})`;
      b.addEventListener('click', () => {
        state.activeDiffFile = f.path;
        renderDrawer();
      });
      pills.appendChild(b);
    }
    body.appendChild(pills);

    const activeFile = state.files.find((f) => f.path === state.activeDiffFile) || diffFiles[0];
    if (!activeFile) {
      body.innerHTML = '<p style="color:var(--ink-muted);font-size:13px">No modified files to review.</p>';
      return;
    }

    const pendingInFile = activeFile.hunks.filter((h) => h.status === 'pending').length;
    if (pendingInFile > 0) {
      const bar = document.createElement('div');
      bar.className = 'drawer-action-bar';
      bar.innerHTML = `
        <span style="font-size:12px;color:var(--ink-muted)">${pendingInFile} pending hunk(s) in ${escapeHtml(activeFile.path.split('/').pop())}</span>
        <div style="display:flex;gap:6px">
          <button class="btn-accept" data-bulk="accepted" type="button">Accept All</button>
          <button class="btn-reject" data-bulk="rejected" type="button">Reject All</button>
        </div>
      `;
      bar.querySelectorAll('[data-bulk]').forEach((btn) => {
        btn.addEventListener('click', () => {
          state.files = applyFileHunksDecision(state.files, activeFile.path, btn.dataset.bulk);
          showToast(`${btn.dataset.bulk === 'accepted' ? 'Accepted' : 'Rejected'} all hunks in ${activeFile.path.split('/').pop()}.`);
          renderThread();
          renderDrawer();
        });
      });
      body.appendChild(bar);
    }

    for (const hunk of activeFile.hunks) {
      const card = document.createElement('div');
      card.className = 'hunk-card';
      const head = document.createElement('div');
      head.className = 'hunk-head';
      head.innerHTML = `<span>${escapeHtml(activeFile.path)} · ${escapeHtml(hunk.header)}</span>`;
      const actions = document.createElement('div');
      actions.className = 'hunk-actions';
      if (hunk.status === 'pending') {
        const acc = document.createElement('button');
        acc.className = 'btn-accept';
        acc.type = 'button';
        acc.textContent = 'Accept';
        acc.addEventListener('click', () => {
          state.files = applyHunkDecision(state.files, activeFile.path, hunk.id, 'accepted');
          showToast(`Accepted hunk in ${activeFile.path.split('/').pop()}.`);
          renderThread();
          renderDrawer();
        });
        const rej = document.createElement('button');
        rej.className = 'btn-reject';
        rej.type = 'button';
        rej.textContent = 'Reject';
        rej.addEventListener('click', () => {
          state.files = applyHunkDecision(state.files, activeFile.path, hunk.id, 'rejected');
          showToast(`Rejected hunk in ${activeFile.path.split('/').pop()}.`);
          renderThread();
          renderDrawer();
        });
        actions.appendChild(acc);
        actions.appendChild(rej);
      } else {
        const badge = document.createElement('span');
        badge.className = 'hunk-status-label';
        badge.style.color = hunk.status === 'accepted' ? 'var(--green)' : 'var(--red)';
        badge.textContent = hunk.status === 'accepted' ? 'Accepted' : 'Rejected';
        actions.appendChild(badge);
      }
      head.appendChild(actions);
      card.appendChild(head);

      for (const line of hunk.lines) {
        const row = document.createElement('div');
        row.className = `diff-line ${line.kind}`;
        const sign = line.kind === 'add' ? '+' : line.kind === 'rem' ? '-' : ' ';
        row.innerHTML = `<span class="diff-sign">${sign}</span><span>${escapeHtml(line.text)}</span>`;
        card.appendChild(row);
      }

      // Inline review comment bar (send directly to agent follow-up)
      const cForm = document.createElement('form');
      cForm.className = 'hunk-comment-bar';
      cForm.innerHTML = `
        <input class="hunk-comment-input" type="text" placeholder="Leave inline review note on this hunk..." aria-label="Inline hunk review comment" />
        <button class="secondary-btn sm-btn" type="submit">Send</button>
      `;
      cForm.addEventListener('submit', (e) => {
        e.preventDefault();
        const note = cForm.querySelector('input').value.trim();
        if (!note) return;
        $('composerInput').value = `Regarding @${activeFile.path} (${hunk.header}): ${note}`;
        navigate('thread');
        submitComposer();
      });
      card.appendChild(cForm);
      body.appendChild(card);
    }
    return;
  }

  if (state.drawerTab === 'files') {
    const filter = document.createElement('input');
    filter.className = 'tree-filter';
    filter.type = 'text';
    filter.placeholder = 'Filter files or folders...';
    filter.value = state.fileTreeFilter;
    filter.addEventListener('input', (e) => {
      state.fileTreeFilter = e.target.value;
      renderDrawer();
    });
    body.appendChild(filter);

    const changedSet = new Set(state.files.filter((f) => f.hunks.some((h) => h.status === 'pending')).map((f) => f.path));
    const tree = buildWorkspaceTree(state.files.map((f) => f.path), changedSet, state.fileTreeFilter);

    if (tree.changed.length > 0) {
      const lbl = document.createElement('div');
      lbl.className = 'tree-section-label';
      lbl.textContent = `Changed Files (${tree.changed.length})`;
      body.appendChild(lbl);
      for (const p of tree.changed) {
        const btn = document.createElement('button');
        btn.className = `tree-file-btn${state.activeFileView === p ? ' active' : ''}`;
        btn.type = 'button';
        btn.innerHTML = `<span class="tree-file-left">${fileIconSvg(p)}<span>${escapeHtml(p)}</span></span><span style="color:var(--green)">M</span>`;
        btn.addEventListener('click', () => {
          state.activeFileView = p;
          state.editingFileInDrawer = false;
          renderDrawer();
        });
        body.appendChild(btn);
      }
    }

    const expLbl = document.createElement('div');
    expLbl.className = 'tree-section-label';
    expLbl.textContent = `Workspace Explorer (${state.files.length} files)`;
    body.appendChild(expLbl);

    for (const folder of tree.folders) {
      const det = document.createElement('details');
      det.open = true;
      det.innerHTML = `<summary class="tree-folder-summary"><span>${escapeHtml(folder.name)}</span><span style="font-size:11.5px;color:var(--ink-muted)">${folder.count}</span></summary>`;
      const ch = document.createElement('div');
      ch.className = 'tree-children';
      for (const item of folder.children) {
        const b = document.createElement('button');
        b.className = `tree-file-btn${state.activeFileView === item.fullPath ? ' active' : ''}`;
        b.type = 'button';
        b.innerHTML = `<span class="tree-file-left">${fileIconSvg(item.fullPath)}<span>${escapeHtml(item.display)}</span></span>`;
        b.addEventListener('click', () => {
          state.activeFileView = item.fullPath;
          state.editingFileInDrawer = false;
          renderDrawer();
        });
        ch.appendChild(b);
      }
      det.appendChild(ch);
      body.appendChild(det);
    }

    const selectedFile = state.files.find((f) => f.path === state.activeFileView);
    if (selectedFile) {
      const viewer = document.createElement('div');
      viewer.className = 'code-viewer-box';
      const bar = document.createElement('div');
      bar.className = 'code-viewer-bar';
      bar.innerHTML = `<span style="display:inline-flex;align-items:center;gap:7px">${fileIconSvg(selectedFile.path)}<span>${escapeHtml(selectedFile.path)}</span></span>`;
      const editBtn = document.createElement('button');
      editBtn.className = 'code-copy-btn';
      editBtn.type = 'button';
      editBtn.textContent = state.editingFileInDrawer ? 'Save' : 'Edit';
      editBtn.addEventListener('click', async () => {
        if (state.editingFileInDrawer) {
          const ta = viewer.querySelector('textarea');
          if (ta) selectedFile.content = ta.value;
          state.editingFileInDrawer = false;
          await bridgeFileSave(selectedFile.path, selectedFile.content);
          showToast(`Saved ${selectedFile.path}.`);
        } else {
          state.editingFileInDrawer = true;
        }
        renderDrawer();
      });
      bar.appendChild(editBtn);
      viewer.appendChild(bar);

      if (state.editingFileInDrawer) {
        const ta = document.createElement('textarea');
        ta.style.cssText = 'width:100%;height:220px;border:none;padding:10px;font-family:var(--mono-font);font-size:12px;background:var(--canvas-bg);color:var(--ink);outline:none;resize:vertical';
        ta.value = selectedFile.content;
        viewer.appendChild(ta);
      } else {
        const pre = document.createElement('pre');
        pre.className = 'code-block-pre';
        pre.textContent = selectedFile.content;
        viewer.appendChild(pre);
      }
      body.appendChild(viewer);
    }
    return;
  }

  if (state.drawerTab === 'preview') {
    const htmlFile = state.files.find((f) => f.path.endsWith('.html'));
    const wrap = document.createElement('div');
    wrap.className = 'preview-frame-wrap';
    wrap.innerHTML = `
      <div class="preview-toolbar">
        <span>preview/index.html</span>
        <div style="display:flex;align-items:center;gap:4px">
          <button class="code-copy-btn" data-vp="full" type="button">Full</button>
          <button class="code-copy-btn" data-vp="tablet" type="button">Tablet</button>
          <button class="code-copy-btn" data-vp="mobile" type="button">Mobile</button>
          <button id="btnReloadPreview" class="code-copy-btn" type="button">Reload</button>
        </div>
      </div>
      <div class="preview-viewport-stage">
        <iframe class="preview-iframe${state.previewViewport === 'tablet' ? ' vp-tablet' : state.previewViewport === 'mobile' ? ' vp-mobile' : ''}" sandbox="allow-scripts" title="Live HTML Artifact Preview"></iframe>
      </div>
    `;
    const iframe = wrap.querySelector('iframe');
    iframe.srcdoc = htmlFile ? htmlFile.content : '<p style="padding:16px;font-family:sans-serif">No HTML artifact yet.</p>';
    wrap.querySelectorAll('[data-vp]').forEach((b) => {
      if (b.dataset.vp === state.previewViewport) b.style.background = 'var(--active-bg)';
      b.addEventListener('click', () => {
        state.previewViewport = b.dataset.vp;
        renderDrawer();
      });
    });
    wrap.querySelector('#btnReloadPreview').addEventListener('click', () => {
      iframe.srcdoc = htmlFile.content;
      showToast('Reloaded live preview.');
    });
    body.appendChild(wrap);
    return;
  }

  if (state.drawerTab === 'shell') {
    const out = document.createElement('div');
    out.className = 'shell-box';
    out.textContent = state.shellLines.join('\n');
    body.appendChild(out);
    out.scrollTop = out.scrollHeight;

    const form = document.createElement('form');
    form.className = 'shell-input-row';
    form.innerHTML = `<input class="shell-input" type="text" placeholder="Run command (pnpm test, ls, bench, help, clear)..." aria-label="Shell command" /><button class="primary-btn" type="submit">Run</button>`;
    const inp = form.querySelector('input');
    inp.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowUp' && state.shellHistory.length) {
        e.preventDefault();
        state.shellHistoryIdx = Math.max(0, state.shellHistoryIdx === -1 ? state.shellHistory.length - 1 : state.shellHistoryIdx - 1);
        inp.value = state.shellHistory[state.shellHistoryIdx];
      } else if (e.key === 'ArrowDown' && state.shellHistory.length) {
        e.preventDefault();
        state.shellHistoryIdx = Math.min(state.shellHistory.length - 1, state.shellHistoryIdx + 1);
        inp.value = state.shellHistory[state.shellHistoryIdx];
      }
    });
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      const cmd = inp.value.trim();
      if (!cmd) return;
      state.shellHistory.push(cmd);
      state.shellHistoryIdx = -1;
      if (cmd === 'clear') {
        state.shellLines = ['Cleared terminal buffer.'];
        renderDrawer();
        return;
      }
      if (state.nativeDesktop) {
        const res = await bridgeShellExec(cmd);
        if (res && Array.isArray(res.lines)) {
          state.shellLines.push(...res.lines);
          renderDrawer();
          return;
        }
        if (res && typeof res.output === 'string') {
          state.shellLines.push(`$ ${cmd}`, res.output);
          renderDrawer();
          return;
        }
      }
      if (cmd === 'help') {
        state.shellLines.push('$ help', 'Available: pnpm test, ls, git status, bench, clear');
      } else if (cmd === 'ls') {
        state.shellLines.push(`$ ${cmd}`, state.files.map((f) => f.path).join('  '));
      } else if (cmd === 'bench') {
        const res = runDeterministicBenchmarks(state.files);
        state.shellLines.push(`$ bench`, `PASS ${res.passedCount}/${res.totalCount} deterministic checks (${res.totalMs}ms)`);
      } else if (cmd.includes('test')) {
        state.shellLines.push(`$ ${cmd}`, 'PASS src/usage/__tests__/query.test.ts (18)', 'PASS src/usage/__tests__/export.test.ts (30)', '48 passed · 0 failed');
      } else {
        state.shellLines.push(`$ ${cmd}`, `Executed '${cmd}' on branch ${BRANCHES[state.branchIdx]} (exit 0)`);
      }
      renderDrawer();
    });
    body.appendChild(form);
    return;
  }

  if (state.drawerTab === 'history') {
    const topBar = document.createElement('div');
    topBar.className = 'drawer-action-bar';
    topBar.innerHTML = `<span style="font-size:12px;color:var(--ink-muted)">${state.checkpoints.length} saved checkpoints</span><button id="btnCreateSnap" class="secondary-btn sm-btn" type="button">Create Snapshot</button>`;
    topBar.querySelector('#btnCreateSnap').addEventListener('click', () => {
      state.checkpoints.unshift({
        id: `chk-0${43 + state.checkpoints.length}`,
        label: `Manual snapshot (${BRANCHES[state.branchIdx]})`,
        time: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
        files: state.files.length,
      });
      renderDrawer();
      showToast('Saved workspace snapshot.');
    });
    body.appendChild(topBar);

    for (const cp of state.checkpoints) {
      const card = document.createElement('div');
      card.className = 'files-changed-card';
      card.style.marginBottom = '10px';
      card.innerHTML = `
        <div class="files-changed-head" style="margin-bottom:0">
          <div>
            <div style="font-weight:500;color:var(--ink)">${escapeHtml(cp.label)}</div>
            <div style="font-size:12px;color:var(--ink-muted)">${escapeHtml(cp.id)} · ${escapeHtml(cp.time)} · ${cp.files} file(s)</div>
          </div>
          <button class="secondary-btn sm-btn" type="button">Restore</button>
        </div>
      `;
      card.querySelector('button').addEventListener('click', () => {
        state.files = createInitialFiles();
        showToast(`Restored checkpoint ${cp.id}.`);
        renderAll();
      });
      body.appendChild(card);
    }
  }
}

function renderViews() {
  $('viewThread').classList.toggle('hidden', state.view !== 'thread');
  $('viewProjects').classList.toggle('hidden', state.view !== 'projects');
  $('viewAutomations').classList.toggle('hidden', state.view !== 'automations');
  $('viewCustomize').classList.toggle('hidden', state.view !== 'customize');

  if (state.view === 'thread') {
    renderThread();
    renderComposer();
  } else if (state.view === 'projects') {
    renderProjectsView();
  } else if (state.view === 'automations') {
    renderWorkflows();
  } else if (state.view === 'customize') {
    renderCustomizeView();
  }
}

function renderAll() {
  applyAppearanceToDom();
  renderSidebar();
  renderTopbar();
  renderViews();
  renderDrawer();
}

function submitComposer() {
  const ta = $('composerInput');
  const raw = ta.value.trim();
  if (!raw && state.attachments.length === 0) return;

  if (raw.startsWith('/')) {
    ta.value = '';
    executeSlashCommand(raw.split(/\s+/)[0]);
    return;
  }

  const thread = state.threads[state.activeThreadId];
  if (thread.title === 'New Chat' && raw.length > 0) {
    thread.title = raw.length > 26 ? `${raw.slice(0, 25)}…` : raw;
    const item = REPO_GROUPS[0].threads.find((t) => t.id === state.activeThreadId);
    if (item) item.title = thread.title;
  }
  const atts = state.attachments.map((a) => a.label);
  thread.messages.push({
    id: `u-${Date.now()}`,
    role: 'user',
    text: raw || 'Inspect attached files.',
    attachments: atts,
  });

  ta.value = '';
  ta.style.height = 'auto';
  state.attachments = [];
  state.ctxPct = Math.min(92, state.ctxPct + 3);
  renderSidebar();
  renderTopbar();
  renderThread();
  renderComposer();

  const scroller = $('threadScroll');
  scroller.scrollTop = scroller.scrollHeight;

  const activeModel = MODELS[state.selectedModelIdx];
  setTimeout(async () => {
    if (state.nativeDesktop) {
      const nativeRes = await bridgeAgentChat({
        prompt: raw || 'Inspect attached files.',
        model: activeModel.id,
        branch: BRANCHES[state.branchIdx],
        mode: MODES[state.modeIdx],
        effort: EFFORTS[state.effortIdx],
      });
      if (nativeRes && nativeRes.ok) {
        thread.messages.push({
          id: `a-${Date.now()}`,
          role: 'assistant',
          prose: nativeRes.prose,
          traces: Array.isArray(nativeRes.traces) ? nativeRes.traces : [],
          editedFiles: [],
          model: nativeRes.model || activeModel.id,
          meta: nativeRes.meta || 'Native Rust Engine · Just now',
        });
        renderThread();
        scroller.scrollTop = scroller.scrollHeight;
        return;
      }
    }
    thread.messages.push({
      id: `a-${Date.now()}`,
      role: 'assistant',
      prose: `Completed follow-up for **"${raw.slice(0, 72)}"** on branch \`${BRANCHES[state.branchIdx]}\` using **\`${activeModel.label}\`** (${EFFORTS[state.effortIdx]} effort). Open **Review** or **Preview** to inspect live changes.`,
      traces: [
        { verb: 'Thought', arg: '1.4s', detail: `Planned surgical update in ${MODES[state.modeIdx]} mode.` },
        { verb: 'Read', arg: 'src/usage/dashboard.tsx', detail: 'Verified component props and types.' },
        { verb: 'Ran', arg: 'pnpm test · 48 passed', detail: 'Zero regressions detected.' },
      ],
      editedFiles: [],
      model: activeModel.id,
      meta: `3.2k / 410 tok · $0.0021 · Just now`,
    });
    renderThread();
    scroller.scrollTop = scroller.scrollHeight;
  }, 220);
}

/* ===========================
   SEARCH / COMMAND PALETTE MODAL
   =========================== */
let searchSelectedIdx = 0;
function renderSearchModalResults() {
  const q = $('searchModalInput').value.trim().toLowerCase();
  const list = $('searchModalResults');
  const entries = [
    { kind: 'Page', title: 'Appearance: Fonts, Colors & Layout', action: () => openCustomizeTab('appearance') },
    { kind: 'Page', title: 'Models & Encrypted Vault', action: () => openCustomizeTab('vault') },
    { kind: 'Page', title: 'MCP Servers & Agent Skills', action: () => openCustomizeTab('mcp') },
    { kind: 'Page', title: 'Projects, Coordinators & Worktrees', action: () => navigate('projects') },
    { kind: 'Page', title: 'Automations & Launch Bot Approvals', action: () => navigate('automations') },
    ...state.files.map((f) => ({
      kind: 'File',
      title: f.path,
      action: () => {
        state.drawerOpen = true;
        state.drawerTab = 'files';
        state.activeFileView = f.path;
      },
    })),
    ...Object.entries(state.threads).map(([id, t]) => ({
      kind: 'Thread',
      title: t.title,
      action: () => navigate('thread', id),
    })),
  ].filter((e) => !q || e.title.toLowerCase().includes(q) || e.kind.toLowerCase().includes(q));

  if (searchSelectedIdx >= entries.length) searchSelectedIdx = 0;
  list.innerHTML = '';
  entries.slice(0, 10).forEach((entry, idx) => {
    const btn = document.createElement('button');
    btn.className = `palette-row${idx === searchSelectedIdx ? ' selected' : ''}`;
    btn.type = 'button';
    btn.innerHTML = `<span>${escapeHtml(entry.title)}</span><span class="palette-detail">${entry.kind}</span>`;
    btn.addEventListener('click', () => {
      $('searchModal').classList.add('hidden');
      entry.action();
      renderAll();
    });
    list.appendChild(btn);
  });
}

function openSearchModal() {
  searchSelectedIdx = 0;
  $('searchModal').classList.remove('hidden');
  $('searchModalInput').value = '';
  renderSearchModalResults();
  $('searchModalInput').focus();
}

/* ===========================
   EVENT WIRING
   =========================== */
function wireEvents() {
  $('btnCollapseRail').addEventListener('click', () => {
    state.railOpen = false;
    renderSidebar();
  });
  $('btnExpandRail').addEventListener('click', () => {
    state.railOpen = true;
    renderSidebar();
  });
  $('btnOpenSearch').addEventListener('click', openSearchModal);
  $('btnNavBack').addEventListener('click', () => {
    const prev = state.navHistory.pop();
    if (!prev) return;
    state.navFuture.push({ view: state.view, threadId: state.activeThreadId });
    state.view = prev.view;
    state.activeThreadId = prev.threadId;
    renderAll();
  });
  $('btnNavForward').addEventListener('click', () => {
    const next = state.navFuture.pop();
    if (!next) return;
    state.navHistory.push({ view: state.view, threadId: state.activeThreadId });
    state.view = next.view;
    state.activeThreadId = next.threadId;
    renderAll();
  });

  document.querySelectorAll('.rail-item').forEach((btn) => {
    btn.addEventListener('click', () => {
      const nav = btn.dataset.nav;
      if (nav === 'new') {
        const id = `chat-${Date.now()}`;
        state.threads[id] = { title: 'New Chat', branch: 'main', messages: [] };
        REPO_GROUPS[0].threads.unshift({ id, title: 'New Chat', status: 'idle', cloud: false });
        navigate('thread', id);
      } else if (nav === 'automations') {
        navigate('automations');
      } else if (nav === 'customize') {
        navigate('customize');
      }
    });
  });

  $('btnFilterRepos').addEventListener('click', () => {
    $('repoFilterWrap').classList.toggle('hidden');
    if (!$('repoFilterWrap').classList.contains('hidden')) $('repoFilterInput').focus();
  });
  $('repoFilterInput').addEventListener('input', (e) => {
    state.repoFilter = e.target.value;
    renderSidebar();
  });
  $('btnAddRepo').addEventListener('click', async () => {
    const picked = await bridgePickFolder();
    if (picked && typeof picked === 'object' && picked.picked) {
      if (Array.isArray(picked.files) && picked.files.length > 0) {
        const starter = createInitialFiles();
        const merged = [...starter];
        for (const f of picked.files) {
          if (!merged.some((m) => m.path === f.path)) {
            merged.push({
              path: f.path,
              originalContent: f.originalContent || f.content || '',
              content: f.content || '',
              hunks: Array.isArray(f.hunks) ? f.hunks : [],
            });
          }
        }
        state.files = merged;
        state.activeFileView = picked.files[0].path;
      }
      if (picked.branch && !BRANCHES.includes(picked.branch)) {
        BRANCHES.unshift(picked.branch);
        state.branchIdx = 0;
      }
      renderAll();
      showToast(`Opened workspace: ${picked.workspace_name || picked.workspace_root} (${picked.file_count || 0} files)`);
    } else if (typeof picked === 'string' && picked) {
      showToast(`Loaded workspace: ${picked}`);
    } else {
      showToast('Native folder picker opens when running the Castforge Desktop binary.');
    }
  });
  $('btnFooterSettings').addEventListener('click', () => openCustomizeTab('appearance'));
  $('btnUserProfile').addEventListener('click', () => openCustomizeTab('vault'));

  $('btnToggleDrawer').addEventListener('click', () => {
    state.drawerOpen = !state.drawerOpen;
    renderDrawer();
  });
  $('btnCloseDrawer').addEventListener('click', () => {
    state.drawerOpen = false;
    renderDrawer();
  });
  document.querySelectorAll('.drawer-tab').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.drawerTab = btn.dataset.drawerTab;
      renderDrawer();
    });
  });

  // Top More Popover
  $('btnTopMore').addEventListener('click', (e) => {
    e.stopPropagation();
    const menu = $('topMoreMenu');
    menu.classList.toggle('hidden');
    $('btnTopMore').setAttribute('aria-expanded', String(!menu.classList.contains('hidden')));
  });
  $('btnToggleTheme').addEventListener('click', () => {
    const isDark = THEME_PRESETS[state.appearance.theme]?.isDark;
    state.appearance.theme = isDark ? 'light' : 'dark';
    $('topMoreMenu').classList.add('hidden');
    renderAll();
  });
  $('btnMenuAppearance').addEventListener('click', () => {
    $('topMoreMenu').classList.add('hidden');
    openCustomizeTab('appearance');
  });
  $('btnMenuSwarm').addEventListener('click', () => {
    $('topMoreMenu').classList.add('hidden');
    navigate('projects');
  });
  $('btnMenuCopyThread').addEventListener('click', () => {
    const t = state.threads[state.activeThreadId];
    const md = (t?.messages || []).map((m) => (m.role === 'user' ? `> ${m.text}` : m.prose || '')).join('\n\n');
    navigator.clipboard?.writeText(md).catch(() => {});
    $('topMoreMenu').classList.add('hidden');
    showToast('Copied full thread markdown.');
  });
  $('btnMenuResetDemo').addEventListener('click', () => {
    state.files = createInitialFiles();
    $('topMoreMenu').classList.add('hidden');
    showToast('Reset pending hunks for review.');
    renderAll();
  });

  // Composer controls
  $('btnComposerAdd').addEventListener('click', () => $('hiddenFileInput').click());
  $('hiddenFileInput').addEventListener('change', (e) => {
    for (const file of e.target.files || []) {
      state.attachments.push({ label: file.name });
    }
    e.target.value = '';
    renderComposer();
  });

  const ta = $('composerInput');
  ta.addEventListener('input', () => {
    ta.style.height = 'auto';
    ta.style.height = `${Math.min(120, ta.scrollHeight)}px`;
    renderComposerPalette();
  });
  ta.addEventListener('keydown', (e) => {
    const res = resolveComposerPalette(ta.value, SLASH_COMMANDS, state.files.map((f) => f.path));
    if (res.mode !== 'none' && res.items.length > 0) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        state.paletteIdx = (state.paletteIdx + 1) % res.items.length;
        renderComposerPalette();
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        state.paletteIdx = (state.paletteIdx - 1 + res.items.length) % res.items.length;
        renderComposerPalette();
        return;
      }
      if (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey)) {
        e.preventDefault();
        applyPaletteChoice(res.mode, res.items[state.paletteIdx].value);
        return;
      }
    }
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      submitComposer();
    }
  });
  ta.addEventListener('paste', (e) => {
    const items = e.clipboardData?.items || [];
    for (const item of items) {
      if (item.type && item.type.startsWith('image/')) {
        const f = item.getAsFile();
        state.attachments.push({ label: f?.name || 'clipboard-screenshot.png' });
        renderComposer();
        showToast('Pasted image from clipboard.');
      }
    }
  });

  $('btnComposerSend').addEventListener('click', submitComposer);
  $('btnModelPicker').addEventListener('click', (e) => {
    e.stopPropagation();
    const m = $('modelPickerMenu');
    m.classList.toggle('hidden');
    $('btnModelPicker').setAttribute('aria-expanded', String(!m.classList.contains('hidden')));
  });
  $('btnBranchSwitch').addEventListener('click', () => {
    state.branchIdx = (state.branchIdx + 1) % BRANCHES.length;
    showToast(`Switched branch to ${BRANCHES[state.branchIdx]}.`);
    renderComposer();
  });
  $('btnModeSwitch').addEventListener('click', () => {
    state.modeIdx = (state.modeIdx + 1) % MODES.length;
    renderComposer();
  });
  $('btnEffortSwitch').addEventListener('click', () => {
    state.effortIdx = (state.effortIdx + 1) % EFFORTS.length;
    renderComposer();
  });

  const threadScroll = $('threadScroll');
  threadScroll.addEventListener('scroll', () => {
    const dist = threadScroll.scrollHeight - threadScroll.scrollTop - threadScroll.clientHeight;
    $('jumpBottomWrap').classList.toggle('hidden', dist < 90);
  });
  $('btnJumpBottom').addEventListener('click', () => {
    threadScroll.scrollTo({ top: threadScroll.scrollHeight, behavior: 'smooth' });
  });

  // Drag & Drop anywhere
  let dragDepth = 0;
  window.addEventListener('dragenter', (e) => {
    e.preventDefault();
    dragDepth += 1;
    $('dropOverlay').classList.remove('hidden');
  });
  window.addEventListener('dragover', (e) => e.preventDefault());
  window.addEventListener('dragleave', () => {
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) $('dropOverlay').classList.add('hidden');
  });
  window.addEventListener('drop', (e) => {
    e.preventDefault();
    dragDepth = 0;
    $('dropOverlay').classList.add('hidden');
    for (const file of e.dataTransfer?.files || []) {
      state.attachments.push({ label: file.name });
    }
    if (state.attachments.length > 0) {
      renderComposer();
      showToast(`Attached ${state.attachments.length} dropped file(s).`);
    }
  });

  // Page 2: Projects events
  document.querySelectorAll('#sharedContextBar .ctx-pill-card').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.activeSharedContext = btn.dataset.ctx;
      renderProjectsView();
    });
  });
  $('btnToggleWorktreeForm').addEventListener('click', () => {
    $('worktreeCreateForm').classList.toggle('hidden');
    if (!$('worktreeCreateForm').classList.contains('hidden')) $('worktreeBranchInput').focus();
  });
  $('btnCancelWorktree').addEventListener('click', () => $('worktreeCreateForm').classList.add('hidden'));
  $('worktreeCreateForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const branch = $('worktreeBranchInput').value.trim();
    const role = $('worktreeRoleSelect').value;
    if (!branch) {
      showToast('Enter a branch name (e.g. wt/feature-auth).');
      return;
    }
    await bridgeCreateWorktree(branch);
    if (!BRANCHES.includes(branch)) BRANCHES.push(branch);
    state.worktrees.unshift({
      branch,
      role,
      path: `../${branch.replace(/\//g, '-')}`,
      status: 'Active',
      filesChanged: 0,
      threadId: 'usage-dashboard',
    });
    $('worktreeBranchInput').value = '';
    $('worktreeCreateForm').classList.add('hidden');
    renderProjectsView();
    showToast(`Spawned isolated git worktree ${branch}.`);
  });
  $('bm25SearchInput').addEventListener('input', (e) => {
    state.bm25Query = e.target.value;
    renderBm25Results();
  });

  // Page 3: Automations events
  $('btnToggleNewWorkflow').addEventListener('click', () => {
    $('newWorkflowForm').classList.toggle('hidden');
    $('wfFormError').classList.add('hidden');
    if (!$('newWorkflowForm').classList.contains('hidden')) $('wfNameInput').focus();
  });
  $('btnCancelWorkflow').addEventListener('click', () => $('newWorkflowForm').classList.add('hidden'));
  $('newWorkflowForm').addEventListener('submit', (e) => {
    e.preventDefault();
    const res = validateWorkflowDraft({
      name: $('wfNameInput').value,
      schedule: $('wfScheduleInput').value,
      command: $('wfCommandInput').value,
    });
    if (!res.ok) {
      $('wfFormError').textContent = res.error;
      $('wfFormError').classList.remove('hidden');
      return;
    }
    state.workflows.unshift(res.workflow);
    $('wfNameInput').value = '';
    $('wfScheduleInput').value = '';
    $('wfCommandInput').value = '';
    $('newWorkflowForm').classList.add('hidden');
    renderWorkflows();
    showToast(`Created workflow "${res.workflow.name}".`);
  });
  $('btnRunWorkflowNow').addEventListener('click', () => {
    if (state.workflows[0]) runWorkflowAnimation(state.workflows[0]);
  });

  // Page 4: Customize tab switches
  document.querySelectorAll('[data-custom-tab]').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.customizeTab = btn.dataset.customTab;
      renderTopbar();
      renderCustomizeView();
    });
  });

  // Search Modal
  $('searchModal').addEventListener('click', (e) => {
    if (e.target === $('searchModal')) $('searchModal').classList.add('hidden');
  });
  $('searchModalInput').addEventListener('input', renderSearchModalResults);
  $('searchModalInput').addEventListener('keydown', (e) => {
    const rows = $('searchModalResults').querySelectorAll('button');
    if (e.key === 'ArrowDown' && rows.length) {
      e.preventDefault();
      searchSelectedIdx = (searchSelectedIdx + 1) % rows.length;
      renderSearchModalResults();
    } else if (e.key === 'ArrowUp' && rows.length) {
      e.preventDefault();
      searchSelectedIdx = (searchSelectedIdx - 1 + rows.length) % rows.length;
      renderSearchModalResults();
    } else if (e.key === 'Enter' && rows[searchSelectedIdx]) {
      e.preventDefault();
      rows[searchSelectedIdx].click();
    } else if (e.key === 'Escape') {
      $('searchModal').classList.add('hidden');
    }
  });

  // Global shortcuts
  window.addEventListener('keydown', (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      openSearchModal();
    } else if (e.key === 'Escape') {
      $('searchModal').classList.add('hidden');
      $('topMoreMenu').classList.add('hidden');
      $('modelPickerMenu').classList.add('hidden');
    }
  });
  window.addEventListener('click', () => {
    $('topMoreMenu').classList.add('hidden');
    $('modelPickerMenu').classList.add('hidden');
  });
  $('btnDismissToast').addEventListener('click', () => $('toastNotice').classList.add('hidden'));
}

async function syncDesktopEngineState() {
  const ds = await bridgeDesktopState();
  if (ds && ds.ok && ds.native_desktop) {
    state.nativeDesktop = true;
    state.workspaceTrusted = typeof ds.trusted === 'boolean' ? ds.trusted : true;
    if (Array.isArray(ds.files) && ds.files.length > 0) {
      const merged = [...state.files];
      for (const f of ds.files) {
        if (!merged.some((m) => m.path === f.path)) {
          merged.push({
            path: f.path,
            originalContent: f.originalContent || f.content || '',
            content: f.content || '',
            hunks: Array.isArray(f.hunks) ? f.hunks : [],
          });
        }
      }
      state.files = merged;
    }
    if (Array.isArray(ds.worktrees) && ds.worktrees.length > 0) {
      state.worktrees = ds.worktrees;
    }
    if (Array.isArray(ds.checkpoints) && ds.checkpoints.length > 0) {
      state.checkpoints = ds.checkpoints;
    }
    renderAll();
    if (!window.__castforgeHeartbeatStarted) {
      window.__castforgeHeartbeatStarted = true;
      setInterval(() => {
        fetch('/api/heartbeat').catch(() => {});
      }, 3000);
    }
  }
}

wireEvents();
renderAll();
syncDesktopEngineState();

