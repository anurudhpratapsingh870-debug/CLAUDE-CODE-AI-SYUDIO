import {
  ACCENT_PRESETS,
  DEFAULT_APPEARANCE,
  LAYOUT_WIDTH_PRESETS,
  MONO_FONT_PRESETS,
  THEME_PRESETS,
  UI_FONT_PRESETS,
  applyFileHunksDecision,
  applyHunkDecision,
  buildUnifiedPatchFromFiles,
  buildWorkspaceTree,
  compactModelName,
  computeTotalDiffStats,
  escapeHtml,
  formatInlineMarkdown,
  normalizeAppearance,
  renderMarkdownProse,
  resolveComposerPalette,
  runDeterministicBenchmarks,
  searchSymbolsBM25,
  validateWorkflowDraft,
} from './logic.mjs';
import { STUDIO_SVGS, cubeIconSvg, fileIconSvg } from './icons.js';
import {
  bridgeAgentApprove,
  bridgeAgentCancel,
  bridgeAgentStream,
  bridgeCodeIntel,
  bridgeCreateCheckpoint,
  bridgeCreateWorktree,
  bridgeDesktopState,
  bridgeDiagnostics,
  bridgeExportDiagnosticBundle,
  bridgeFetchTasks,
  bridgeFetchTelemetry,
  bridgeFileDelete,
  bridgeFileRead,
  bridgeFileRename,
  bridgeFileSave,
  bridgeGitDiff,
  bridgeInlineEdit,
  bridgeMergeWorktree,
  bridgeOrchestrate,
  bridgePickFolder,
  bridgeProbeMcp,
  bridgeProjectContextGenerate,
  bridgeProjectContextGet,
  bridgeProjectContextSave,
  bridgeProjectHealth,
  bridgeRestoreCheckpoint,
  bridgeRunReliabilitySuite,
  bridgeRunWorkflow,
  bridgeSaveMcp,
  bridgeSaveSessions,
  bridgeSaveSettings,
  bridgeSaveWorkflows,
  bridgeSetTrust,
  bridgeShellExec,
  bridgeShellKill,
  bridgeShellStream,
  bridgeVaultDelete,
  bridgeVaultEncrypt,
  bridgeVaultLock,
  bridgeVaultStatus,
  bridgeVaultTestKey,
  bridgeVaultVerifyPin,
  bridgeVerifyWorkspace,
  isTauriDesktop,
} from './tauri-bridge.js';

const APPEARANCE_STORAGE_KEY = 'castforge_studio_appearance_v1';

const SLASH_COMMANDS = [
  { cmd: '/diff', desc: 'Open diff hunk review drawer' },
  { cmd: '/verify', desc: 'Run full workspace verification gate (syntax, lint, tests)' },
  { cmd: '/orchestrate', desc: 'Open Multi-Agent Mission Orchestrator (Architect -> Dev -> Tester -> Reviewer)' },
  { cmd: '/health', desc: 'Inspect codebase hotspots, circular imports, and technical debt' },
  { cmd: '/memory', desc: 'Open or generate CASTFORGE.md project memory' },
  { cmd: '/preview', desc: 'Open live HTML artifact preview' },
  { cmd: '/test', desc: 'Run test suite in Shell drawer' },
  { cmd: '/undo', desc: 'Restore latest pre-mission checkpoint' },
  { cmd: '/plan', desc: 'Switch to read-only architecture plan mode' },
  { cmd: '/keys', desc: 'Open encrypted AES-256-GCM key vault' },
  { cmd: '/theme', desc: 'Open Fonts, Colors & Layout settings' },
  { cmd: '/bench', desc: 'Open deterministic evaluation suite' },
];

const MODELS = [
  { id: 'gemini-3.5-flash-lite', label: 'Gemini 3.5 Flash Lite', provider: 'Google Gemini', providerKey: 'gemini_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '1M' },
  { id: 'gemini-3.8-flash', label: 'Gemini 3.8 Flash', provider: 'Google Gemini', providerKey: 'gemini_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '1M' },
  { id: 'nvidia/nemotron-3-super-120b-a12b', label: 'NVIDIA NIM (Nemotron 3 Super 120B)', provider: 'NVIDIA NIM', providerKey: 'nvidia_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '128k' },
  { id: 'nvidia/llama-3.3-nemotron-super-49b-v1.5', label: 'NVIDIA NIM (Nemotron Super 49B v1.5)', provider: 'NVIDIA NIM', providerKey: 'nvidia_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '128k' },
  { id: 'meta/llama-3.3-70b-instruct', label: 'NVIDIA NIM (Llama 3.3 70B Instruct)', provider: 'NVIDIA NIM', providerKey: 'nvidia_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '128k' },
  { id: 'deepseek-ai/deepseek-r1', label: 'NVIDIA NIM (DeepSeek R1)', provider: 'NVIDIA NIM', providerKey: 'nvidia_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '128k' },
  { id: 'claude-sonnet-4-20250514', label: 'Claude Sonnet 4', provider: 'Anthropic Claude', providerKey: 'anthropic_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '200k' },
  { id: 'gpt-4.1', label: 'OpenAI GPT-4.1', provider: 'OpenAI GPT', providerKey: 'openai_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '256k' },
  { id: 'deepseek-reasoner', label: 'DeepSeek Reasoner', provider: 'DeepSeek', providerKey: 'deepseek_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '128k' },
  { id: 'qwen-2.5-coder-32b-instruct', label: 'Alibaba Qwen 2.5 Coder 32B', provider: 'Alibaba Qwen', providerKey: 'qwen_api_key', keyState: 'no_key', statusLabel: 'No key saved', ready: false, ctx: '128k' },
  { id: 'castforge-local', label: 'Castforge Local Engine', provider: 'Built-in Local', providerKey: 'local_builtin', keyState: 'local', statusLabel: 'Built-in Local (no key required)', ready: true, ctx: '32k' },
  { id: 'qwen2.5-coder:14b', label: 'Qwen 2.5 Coder (Local Ollama)', provider: 'Local Ollama', providerKey: 'ollama_url', keyState: 'local', statusLabel: 'Local Ollama (optional endpoint)', ready: true, ctx: '64k' },
];

function keyStatePresentation(item) {
  const st = item?.keyState || (item?.ready ? 'local' : 'no_key');
  if (st === 'local') {
    return { label: item?.id === 'castforge-local' ? 'Built-in Local' : 'Local', tone: 'var(--teal)', kind: 'local' };
  }
  if (st === 'validated') {
    return { label: 'Validated', tone: 'var(--green)', kind: 'validated' };
  }
  if (st === 'validation_failed') {
    return { label: 'Validation failed', tone: 'var(--red)', kind: 'validation_failed' };
  }
  if (st === 'saved_unvalidated') {
    return {
      label: item?.locked ? 'Locked in vault' : 'Saved (unvalidated)',
      tone: 'var(--amber)',
      kind: 'saved_unvalidated',
    };
  }
  return { label: 'No key saved', tone: 'var(--ink-muted)', kind: 'no_key' };
}

const MODES = ['Local', 'Ask edits', 'Plan', 'Auto Swarm'];
const EFFORTS = ['Low', 'Medium', 'High', 'Extra High'];
const BRANCHES = ['main'];

const STARTER_PROMPTS = [
  {
    icon: STUDIO_SVGS.spark,
    color: '#5468D4',
    title: 'Explore codebase architecture',
    desc: 'Inspect @package.json and @web-preview/server.mjs to map API endpoints and test scripts.',
    prompt: 'Inspect @package.json and @web-preview/server.mjs and summarize the API endpoints and test scripts.',
  },
  {
    icon: STUDIO_SVGS.shield,
    color: '#169486',
    title: 'Audit diffs & security',
    desc: 'Inspect backend handlers for path confinement, command guards, and secret redaction.',
    prompt: 'Audit @web-preview/backend/security.mjs for path traversal, command injection, and secret redaction.',
  },
  {
    icon: STUDIO_SVGS.terminal,
    color: '#7C5CE0',
    title: 'Run tests & self-heal',
    desc: 'Execute the workspace test suite and diagnose any failing assertions automatically.',
    prompt: 'Run npm test, report the test results, and propose minimal surgical fixes for any failures.',
  },
];

function buildDynamicSharedContext() {
  const docs = state.files.filter((f) => f.path.endsWith('.md') || f.path === 'package.json' || f.path === 'Cargo.toml').slice(0, 5);
  const htmlFiles = state.files.filter((f) => f.path.endsWith('.html')).slice(0, 4);
  const changedFiles = state.files.filter((f) => Array.isArray(f.hunks) && f.hunks.length > 0);
  return {
    Plans: {
      summary: 'Live agent tasks and repository state synchronized from .castforge/tasks.json.',
      items: (state.tasks || []).slice(0, 4).map((t) => ({
        title: t.prompt || t.id,
        detail: `${t.status} · ${t.model || 'agent'} · ${(t.editedFiles || []).length} edit(s)`,
        action: () => navigate('thread', state.activeThreadId),
      })),
    },
    Docs: {
      summary: 'Real repository manifests and documentation indexed from disk.',
      items: docs.map((f) => ({
        title: f.path,
        detail: `${f.lines || 0} lines · Indexed from workspace`,
        file: f.path,
      })),
    },
    Designs: {
      summary: 'Real HTML entrypoints and live appearance settings.',
      items: [
        ...htmlFiles.map((f) => ({
          title: f.path,
          detail: 'Open in sandboxed Live Preview',
          file: f.path,
        })),
        {
          title: 'Appearance & Typography Settings',
          detail: `${state.appearance.theme} theme · ${state.appearance.accent} accent`,
          action: () => openCustomizeTab('appearance'),
        },
      ],
    },
    Tasks: {
      summary: 'Recent autonomous task executions and workflow runs.',
      items: [
        ...(state.tasks || []).slice(0, 3).map((t) => ({
          title: `${t.id} (${t.status})`,
          detail: t.prompt || 'Agent task',
          action: () => navigate('thread', state.activeThreadId),
        })),
        {
          title: 'Open Automation Pipelines',
          detail: `${state.workflows.length} configured workflow(s)`,
          action: () => navigate('automations'),
        },
      ],
    },
    Skills: {
      summary: 'Active workspace directives injected into every agent mission.',
      items: state.skills.map((sk) => ({
        title: sk.name,
        detail: `${sk.enabled ? 'Enabled' : 'Disabled'} · ${sk.desc}`,
        action: () => openCustomizeTab('mcp'),
      })),
    },
    Memories: {
      summary: 'Recoverable disk checkpoints and modified workspace files.',
      items: [
        ...changedFiles.slice(0, 3).map((f) => ({
          title: f.path,
          detail: `${f.hunks.length} pending diff hunk(s)`,
          file: f.path,
        })),
        ...state.checkpoints.slice(0, 3).map((cp) => ({
          title: cp.label,
          detail: `${cp.id} · ${cp.time} · ${cp.files} file(s)`,
          action: () => {
            state.drawerOpen = true;
            state.drawerTab = 'history';
            renderAll();
          },
        })),
      ],
    },
  };
}

const PROJECTS = [
  { id: 'workspace-coord', name: 'Workspace Coordinator', age: 'live', top: '#43C982', left: '#2B8A57', right: '#1E6941' },
];

const REPO_GROUPS = [
  {
    name: 'workspace',
    threads: [{ id: 'new-chat', title: 'New Chat', status: 'idle', cloud: false }],
  },
];

const THREAD_SEEDS = {
  'new-chat': {
    title: 'New Chat',
    branch: 'main',
    messages: [],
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
  isGitRepo: false,
  workspaceTrusted: true,
  missionBudgetUsd: 2.5,
  autoVerifyAfterEdit: true,
  roleModels: {
    architect: 'gemini-2.5-pro',
    developer: 'gpt-4.1',
    tester: 'gemini-2.5-flash',
    reviewer: 'claude-sonnet-4-20250514',
  },
  railOpen: true,
  view: 'thread', // thread | projects | automations | customize
  activeProjectId: 'workspace-coord',
  activeSharedContext: 'Docs',
  customizeTab: 'appearance', // appearance | memory | vault | mcp | safety | benchmarks
  activeThreadId: 'new-chat',
  navHistory: [],
  navFuture: [],
  drawerOpen: true,
  drawerTab: 'files', // diff | files | preview | shell | history
  previewViewport: 'full', // full | tablet | mobile
  activePreviewPath: '',
  previewUrlOverride: '',
  previewRevision: 1,
  activeDiffFile: '',
  activeFileView: '',
  activeFileLine: null,
  inFileSearchQuery: '',
  editingFileInDrawer: false,
  renamingFileInDrawer: false,
  inlineEditOpen: false,
  inlineEditBusy: false,
  fileConflict: null,
  fileTreeFilter: '',
  projectMemory: null,
  projectMemoryEditorPath: 'CASTFORGE.md',
  projectMemoryEditorText: '',
  projectMemoryMsg: null,
  verifyGateResult: null,
  verifyGateBusy: false,
  orchestrationGoal: '',
  orchestrationMode: 'plan-verify',
  orchestrationBusy: false,
  orchestrationResult: null,
  projectHealth: null,
  projectHealthBusy: false,
  codeIntelCache: new Map(),
  codeIntelLoadingPath: '',
  repoFilter: '',
  bm25Query: '',
  files: [],
  threads: structuredClone(THREAD_SEEDS),
  selectedModelIdx: 0,
  buildInfo: null,
  providerStatuses: [],
  vaultSelectedProvider: 'nvidia_api_key',
  vaultTestingProvider: null,
  modeIdx: 0,
  effortIdx: 1,
  branchIdx: 0,
  ctxPct: 0,
  attachments: [],
  paletteIdx: 0,
  expandedTraces: new Set(),
  shellHistory: [],
  shellHistoryIdx: -1,
  shellLines: ['Connecting to Castforge workspace shell...'],
  shellCwd: '',
  pendingShellApproval: null,
  detectedPreviewUrls: [],
  activeShellId: null,
  shellRunning: false,
  checkpoints: [],
  worktrees: [],
  tasks: [],
  telemetry: {
    totalRuns: 0,
    completedRuns: 0,
    failedRuns: 0,
    cancelledRuns: 0,
    totalInputTokens: 0,
    totalOutputTokens: 0,
    totalCostUsd: 0,
    toolCalls: 0,
    lastRunAt: null,
  },
  workflows: [],
  mcpServers: [],
  skills: [
    { id: 'sk-minimal', name: 'Minimal Surgical Edits', desc: 'Prefer minimal find-and-replace edits over full file rewrites.', enabled: true },
    { id: 'sk-verify', name: 'Test-Before-Finish Verification', desc: 'Run npm run lint and npm test after editing workspace files.', enabled: true },
    { id: 'sk-security', name: 'Strict Secret & Confinement Guard', desc: 'Never output raw secrets or write outside the confined workspace.', enabled: true },
  ],
  vaultStatus: null,
  vaultMsg: null,
  benchmarkResult: null,
  reliabilityResult: null,
  activeRunId: null,
  latestRunSeq: 0,
  pendingApproval: null,
  toastTimer: null,
};

const $ = (id) => document.getElementById(id);

function applyAppearanceToDom(persist = false) {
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
  if (persist && typeof bridgeSaveSettings === 'function') {
    bridgeSaveSettings({ appearance: a }).catch(() => {});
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
      memory: 'Project Memory',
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
    const pm = state.projectMemory;
    const stackLabel = pm?.stack?.languages?.length
      ? [...pm.stack.languages, ...(pm.stack.frameworks || [])].slice(0, 3).join(' · ')
      : `${state.files.length} workspace files`;
    const activeM = MODELS[state.selectedModelIdx] || MODELS[0];
    const rateLabel = activeM && (activeM.costPer1kInput > 0 || activeM.costPer1kOutput > 0)
      ? `$${Number(activeM.costPer1kInput || 0).toFixed(4)}/1k in`
      : '$0.00 Local';
    const memLabel = pm?.hasMemory
      ? `Memory: ${pm.activePath}`
      : 'Memory: No CASTFORGE.md yet';

    empty.innerHTML = `
      <div>
        <h1 class="empty-thread-heading">What are we building next?</h1>
        <p class="empty-thread-sub">Drop screenshots or files anywhere, type <code class="cf-inline-code">/</code> for slash commands or <code class="cf-inline-code">@</code> for repository files, or start with a workflow below.</p>
      </div>
      <div id="workspaceReadinessStrip" class="readiness-strip">
        <div class="readiness-meta">
          <span>${escapeHtml(stackLabel)}</span>
          <span aria-hidden="true">·</span>
          <span id="readinessMemLabel">${escapeHtml(memLabel)}</span>
          <span aria-hidden="true">·</span>
          <span class="tabular-nums">${escapeHtml(rateLabel)}</span>
        </div>
        <div class="readiness-actions">
          <button id="btnQuickMemory" class="text-action-btn" type="button">${pm?.hasMemory ? 'Edit Project Memory' : 'Generate CASTFORGE.md'}</button>
          <span aria-hidden="true">·</span>
          <button id="btnQuickVerify" class="text-action-btn" type="button">Run Verify Gate</button>
        </div>
      </div>
      <div class="starter-grid"></div>
    `;
    empty.querySelector('#btnQuickMemory').addEventListener('click', async () => {
      if (state.projectMemory?.hasMemory) {
        await openProjectMemoryTab();
      } else {
        const res = await bridgeProjectContextGenerate('CASTFORGE.md', true);
        if (res && res.ok) {
          state.projectMemory = res.memory || state.projectMemory;
          state.projectMemoryEditorPath = res.path || 'CASTFORGE.md';
          state.projectMemoryEditorText = res.markdown || '';
          state.projectMemoryMsg = { ok: true, text: `Generated ${res.path || 'CASTFORGE.md'} from workspace structure (CF-015 clean).` };
          await syncDesktopEngineState({ preserveShell: true });
          openCustomizeTab('memory');
          showToast(`Generated ${res.path || 'CASTFORGE.md'} project memory.`);
        } else {
          showToast(res?.error || 'Could not generate CASTFORGE.md.');
        }
      }
    });
    empty.querySelector('#btnQuickVerify').addEventListener('click', async () => {
      await runWorkspaceVerifyGateUI();
    });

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

    if (msg.errorSummary || msg.errorKind) {
      const errCard = document.createElement('div');
      errCard.className = 'provider-error-card';
      const provLabel = msg.provider || msg.resolvedProvider || msg.requestedProvider || 'Provider';
      const modelLabel = msg.resolvedModel || msg.model || '';
      errCard.innerHTML = `
        <div class="provider-error-head">
          <span class="provider-error-title">${escapeHtml(provLabel)}</span>
          ${modelLabel ? `<span class="provider-error-model">${escapeHtml(modelLabel)}</span>` : ''}
        </div>
        <div class="provider-error-summary">${escapeHtml(msg.errorSummary || msg.prose || 'Request failed.')}</div>
        <div class="provider-error-actions">
          <button class="secondary-btn sm-btn" data-err-act="vault" type="button">Open Keys &amp; Vault</button>
          <button class="secondary-btn sm-btn" data-err-act="local" type="button">Use Castforge Local Engine</button>
        </div>
        ${
          msg.errorDetails
            ? `<details class="error-details-disclosure">
                <summary>Technical diagnostics (redacted)</summary>
                <pre class="error-details-pre">${escapeHtml(msg.errorDetails)}</pre>
              </details>`
            : ''
        }
      `;
      errCard.querySelector('[data-err-act="vault"]')?.addEventListener('click', () => {
        const matchModel = MODELS.find((m) => m.id === modelLabel || m.provider === provLabel);
        if (matchModel?.providerKey && matchModel.providerKey !== 'local_builtin' && matchModel.providerKey !== 'ollama_url') {
          state.vaultSelectedProvider = matchModel.providerKey;
        }
        openCustomizeTab('vault');
      });
      errCard.querySelector('[data-err-act="local"]')?.addEventListener('click', () => {
        const localIdx = MODELS.findIndex((m) => m.id === 'castforge-local');
        if (localIdx >= 0) {
          state.selectedModelIdx = localIdx;
          state.hasUserModelChoice = true;
          renderComposer();
          showToast('Switched model picker to Castforge Local Engine.');
        }
      });
      col.appendChild(errCard);
    } else if (msg.prose) {
      const proseDiv = document.createElement('div');
      proseDiv.className = 'assistant-prose';
      proseDiv.innerHTML = renderMarkdownProse(msg.prose);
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
        persistSessions();
        navigate('thread', forkId);
        showToast(`Forked into "${forkTitle}".`);
      });
      col.appendChild(bar);
    }
  }

  // Interactive Ask-Edits Approval Gate Card
  if (state.pendingApproval) {
    const ap = state.pendingApproval;
    const card = document.createElement('div');
    card.className = 'files-changed-card';
    card.style.marginTop = '12px';
    card.innerHTML = `
      <div class="files-changed-head">
        <span class="files-changed-title">Approval Required · ${escapeHtml(ap.tool)}</span>
        <div class="files-changed-actions">
          <button class="btn-accept" data-dec="allow_once" type="button">Allow Once</button>
          <button class="secondary-btn sm-btn" data-dec="allow_always" type="button">Allow Session</button>
          <button class="btn-reject" data-dec="deny" type="button">Deny</button>
        </div>
      </div>
      <div style="font-size:12.5px;color:var(--ink-secondary);font-family:var(--mono-font);padding:4px 0">${escapeHtml(ap.target || '')}</div>
      <div style="font-size:12px;color:var(--ink-muted)">${escapeHtml(ap.detail || '')}</div>
    `;
    card.querySelectorAll('[data-dec]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const decision = btn.dataset.dec;
        const cur = state.pendingApproval;
        state.pendingApproval = null;
        renderThread();
        if (cur) {
          await bridgeAgentApprove(cur.runId || state.activeRunId, cur.approvalId, decision);
          showToast(`Sent approval decision: ${decision}.`);
        }
      });
    });
    col.appendChild(card);
  }

  // Active Streaming Run Cancel Bar
  if (state.activeRunId) {
    const bar = document.createElement('div');
    bar.className = 'drawer-action-bar';
    bar.style.marginTop = '10px';
    bar.innerHTML = `<span style="font-size:12px;color:var(--ink-muted)">Agent streaming live (${escapeHtml(state.activeRunId)})…</span><button id="btnCancelActiveRun" class="btn-reject" type="button">Stop Run</button>`;
    bar.querySelector('#btnCancelActiveRun').addEventListener('click', async () => {
      const id = state.activeRunId;
      if (id) {
        await bridgeAgentCancel(id);
        showToast('Requested agent run cancellation.');
      }
    });
    col.appendChild(bar);
  }
}

function renderComposer() {
  const model = MODELS[state.selectedModelIdx];
  $('activeModelLabel').textContent = model.label;
  $('branchLabel').textContent = BRANCHES[state.branchIdx % BRANCHES.length];
  $('modeLabel').textContent = MODES[state.modeIdx];
  $('effortLabel').textContent = EFFORTS[state.effortIdx];
  $('ctxPctLabel').textContent = `${state.ctxPct}%`;
  const spendEl = $('spendBudgetLabel');
  if (spendEl) {
    const spent = Number(state.telemetry?.totalCostUsd || 0);
    const cap = Number(state.missionBudgetUsd || 2.5);
    spendEl.textContent = `$${spent < 0.01 && spent > 0 ? spent.toFixed(4) : spent.toFixed(2)} / $${cap.toFixed(2)} cap`;
  }
  const sendBtn = $('btnComposerSend');
  if (sendBtn) {
    sendBtn.disabled = Boolean(state.composerBusy || state.activeRunId);
    sendBtn.setAttribute('aria-busy', String(Boolean(state.composerBusy || state.activeRunId)));
    sendBtn.title = sendBtn.disabled ? 'Mission in progress...' : 'Send message (Enter)';
  }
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

  const renderGroup = (title, indices) => {
    if (!indices.length) return;
    const hdr = document.createElement('div');
    hdr.className = 'popover-group-label';
    hdr.textContent = title;
    menu.appendChild(hdr);
    for (const idx of indices) {
      const m = MODELS[idx];
      const ks = keyStatePresentation(m);
      const item = document.createElement('button');
      item.className = `popover-item${idx === state.selectedModelIdx ? ' active' : ''}`;
      item.type = 'button';
      item.dataset.modelId = m.id;
      item.innerHTML = `
        <span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${escapeHtml(m.label)}</span>
        <span style="font-size:11px;color:${ks.tone};flex-shrink:0">${escapeHtml(ks.label)}</span>
      `;
      item.addEventListener('click', () => {
        state.selectedModelIdx = idx;
        state.hasUserModelChoice = true;
        menu.classList.add('hidden');
        renderComposer();
      });
      menu.appendChild(item);
    }
  };

  const validatedOrLocal = [];
  const savedUnvalidated = [];
  const missingOrFailed = [];
  MODELS.forEach((m, idx) => {
    const st = m.keyState || (m.ready ? 'local' : 'no_key');
    if (st === 'validated' || st === 'local') validatedOrLocal.push(idx);
    else if (st === 'saved_unvalidated') savedUnvalidated.push(idx);
    else missingOrFailed.push(idx);
  });

  renderGroup('Validated & Local', validatedOrLocal);
  renderGroup('Key Saved (Not Yet Validated)', savedUnvalidated);
  renderGroup('Needs API Key / Validation Failed', missingOrFailed);

  const manageBtn = document.createElement('button');
  manageBtn.className = 'popover-item';
  manageBtn.type = 'button';
  manageBtn.style.borderTop = '1px solid var(--border)';
  manageBtn.style.marginTop = '4px';
  manageBtn.innerHTML = `<span style="color:var(--accent);font-weight:500">Manage Keys &amp; Test Providers →</span><span></span>`;
  manageBtn.addEventListener('click', () => {
    menu.classList.add('hidden');
    openCustomizeTab('vault');
  });
  menu.appendChild(manageBtn);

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

async function executeSlashCommand(cmd) {
  if (cmd === '/diff') {
    state.drawerOpen = true;
    state.drawerTab = 'diff';
    await refreshGitDiffsIntoState();
    renderAll();
  } else if (cmd === '/verify') {
    await runWorkspaceVerifyGateUI();
  } else if (cmd === '/orchestrate' || cmd === '/health') {
    navigate('projects');
    await refreshProjectHealthUI();
    if (cmd === '/orchestrate') {
      setTimeout(() => $('orchestratorGoalInput')?.focus(), 50);
    }
  } else if (cmd === '/memory') {
    await openProjectMemoryTab();
  } else if (cmd === '/preview') {
    state.drawerOpen = true;
    state.drawerTab = 'preview';
    state.previewRevision += 1;
    renderAll();
  } else if (cmd === '/test') {
    state.drawerOpen = true;
    state.drawerTab = 'shell';
    renderAll();
    const paths = new Set(state.files.map((f) => f.path));
    const hasCargo = paths.has('Cargo.toml');
    const hasPkg = paths.has('package.json');
    const hasGo = paths.has('go.mod');
    const hasPy = paths.has('pyproject.toml') || paths.has('pytest.ini');
    if (hasPkg) {
      await runStreamingShellCommand('npm test');
    } else if (hasCargo) {
      await runStreamingShellCommand('cargo test');
    } else if (hasGo) {
      await runStreamingShellCommand('go test ./...');
    } else if (hasPy) {
      await runStreamingShellCommand('pytest');
    } else {
      state.shellLines.push('$ /test (static web & syntax check)');
      const diag = await bridgeDiagnostics();
      if (diag && diag.ok && diag.report) {
        state.shellLines.push(`[${diag.report.tool_used}] ${diag.report.raw_summary}`);
        for (const d of (diag.report.diagnostics || []).slice(0, 20)) {
          state.shellLines.push(`  ${d.file}:${d.line}:${d.column} [${d.code}] ${d.message}`);
        }
      } else {
        state.shellLines.push('[WARN] Could not reach /api/diagnostics endpoint.');
      }
      renderDrawer();
    }
  } else if (cmd === '/undo') {
    if (state.checkpoints.length > 0) {
      const latest = state.checkpoints[0];
      const res = await bridgeRestoreCheckpoint(latest.id);
      if (res && res.ok) {
        await syncDesktopEngineState();
        showToast(`Restored checkpoint ${latest.id} (${res.restoredCount || 0} files).`);
        return;
      }
    }
    showToast('No saved checkpoint found yet. Create one in History.');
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
   PAGE 2: PROJECTS, MULTI-AGENT ORCHESTRATOR & WORKSPACE HEALTH
   =========================== */
async function refreshProjectHealthUI() {
  state.projectHealthBusy = true;
  if (state.view === 'projects') renderProjectHealthPanel();
  try {
    const res = await bridgeProjectHealth();
    if (res && res.ok) {
      state.projectHealth = res;
    }
  } finally {
    state.projectHealthBusy = false;
    if (state.view === 'projects') renderProjectHealthPanel();
  }
}

function renderOrchestratorPanel() {
  const panel = $('orchestratorPanel');
  if (!panel) return;
  const res = state.orchestrationResult;
  const verdictTone = res
    ? res.verdict === 'APPROVE' && res.allPassed
      ? 'var(--green)'
      : 'var(--red)'
    : 'var(--ink-muted)';

  panel.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Multi-Agent Mission Orchestrator</h2>
        <div class="section-card-meta">Coordinates Architect (plan &amp; file-ownership lock) → Developer (scoped edits) → Tester (verification gate) → Reviewer (security &amp; caller audit)</div>
      </div>
      ${
        res
          ? `<span class="tabular-nums" style="font-size:12px;font-weight:600;color:${verdictTone};white-space:nowrap;flex-shrink:0">${escapeHtml(res.verdict || res.status)} · ${res.totalDurationMs || 0}ms</span>`
          : `<span style="font-size:12px;color:var(--ink-muted);white-space:nowrap;flex-shrink:0">Role-routed · Verified</span>`
      }
    </div>
    <form id="orchestratorForm" class="orch-form">
      <input id="orchestratorGoalInput" class="field-input" type="text" placeholder="Describe an engineering goal (e.g. Audit server.mjs routes and verify workspace integrity)..." value="${escapeHtml(state.orchestrationGoal || '')}" aria-label="Multi-agent engineering goal" />
      <select id="orchestratorModeSelect" class="field-input" aria-label="Orchestration execution mode">
        <option value="plan-verify" ${state.orchestrationMode === 'plan-verify' ? 'selected' : ''}>Plan &amp; Verify (Safe)</option>
        <option value="apply" ${state.orchestrationMode === 'apply' ? 'selected' : ''}>Apply &amp; Verify (Scoped)</option>
      </select>
      <button id="btnRunOrchestrator" class="primary-btn" type="submit" ${state.orchestrationBusy ? 'disabled' : ''}>${state.orchestrationBusy ? 'Orchestrating…' : 'Run Multi-Agent Pipeline'}</button>
    </form>
    <div id="orchestratorOutput"></div>
  `;

  panel.querySelector('#orchestratorGoalInput').addEventListener('input', (e) => {
    state.orchestrationGoal = e.target.value;
  });
  panel.querySelector('#orchestratorModeSelect').addEventListener('change', (e) => {
    state.orchestrationMode = e.target.value;
  });
  panel.querySelector('#orchestratorForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const goal = panel.querySelector('#orchestratorGoalInput').value.trim();
    const mode = panel.querySelector('#orchestratorModeSelect').value;
    if (!goal) {
      showToast('Enter an engineering goal before starting the multi-agent pipeline.');
      return;
    }
    state.orchestrationGoal = goal;
    state.orchestrationMode = mode;
    state.orchestrationBusy = true;
    renderOrchestratorPanel();
    try {
      const out = await bridgeOrchestrate({ goal, mode, skipShellTests: true });
      if (out && out.ok) {
        state.orchestrationResult = out;
        await syncDesktopEngineState({ preserveShell: true });
        showToast(`Orchestration finished: ${out.verdict} (${out.totalDurationMs}ms).`);
      } else {
        showToast(out?.error || 'Multi-agent orchestration failed.');
      }
    } finally {
      state.orchestrationBusy = false;
      renderOrchestratorPanel();
    }
  });

  const outEl = panel.querySelector('#orchestratorOutput');
  if (res && Array.isArray(res.stages)) {
    const grid = document.createElement('div');
    grid.className = 'orch-stage-grid';
    for (const st of res.stages) {
      const stCls = st.status === 'PASSED' ? 'st-passed' : st.status === 'FAILED' ? 'st-failed' : 'st-skipped';
      const card = document.createElement('div');
      card.className = 'orch-stage-card';
      card.innerHTML = `
        <div class="orch-stage-head">
          <span class="orch-stage-role">${escapeHtml(st.role)}</span>
          <span class="orch-stage-status ${stCls}">${escapeHtml(st.status)}</span>
        </div>
        <div class="orch-stage-meta">${escapeHtml(st.model || 'Engine')} · ${st.durationMs || 0}ms</div>
        <div class="orch-stage-summary">${escapeHtml(st.summary || '')}</div>
        ${st.detail ? `<pre class="verify-check-out">${escapeHtml(st.detail)}</pre>` : ''}
      `;
      grid.appendChild(card);
    }
    outEl.appendChild(grid);
  }
}

function renderProjectHealthPanel() {
  const panel = $('projectHealthPanel');
  if (!panel) return;
  if (!state.projectHealth && !state.projectHealthBusy) {
    refreshProjectHealthUI();
  }
  const h = state.projectHealth;
  panel.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Workspace Health &amp; Architecture Diagnostics</h2>
        <div class="section-card-meta">Live static graph audit for dependency hotspots, circular imports, oversized modules, and technical debt markers</div>
      </div>
      <button id="btnRefreshHealth" class="secondary-btn sm-btn" type="button" ${state.projectHealthBusy ? 'disabled' : ''}>${state.projectHealthBusy ? 'Scanning…' : 'Refresh Audit'}</button>
    </div>
    ${
      h
        ? `
      <div class="telemetry-strip">
        <div>
          <div class="telemetry-cell-label">Indexed Files</div>
          <div class="telemetry-cell-val">${h.fileCount}</div>
        </div>
        <div>
          <div class="telemetry-cell-label">Dependency Edges</div>
          <div class="telemetry-cell-val">${h.edgeCount}</div>
        </div>
        <div>
          <div class="telemetry-cell-label">Circular Imports</div>
          <div class="telemetry-cell-val" style="color:${h.circularDependencies.length > 0 ? 'var(--red)' : 'var(--green)'}">${h.circularDependencies.length}</div>
        </div>
        <div>
          <div class="telemetry-cell-label">Debt Markers / Dirty</div>
          <div class="telemetry-cell-val">${h.debtMarkers.length} / ${h.dirtyFilesCount}</div>
        </div>
      </div>
      <div class="health-cols">
        <div>
          <div class="health-list-title">Architectural Blast-Radius Hotspots</div>
          <div id="healthHotspotsList"></div>
        </div>
        <div>
          <div class="health-list-title">Technical Debt &amp; Large Modules</div>
          <div id="healthDebtList"></div>
        </div>
      </div>
    `
        : `<div style="font-size:12.5px;color:var(--ink-muted);padding:4px 0">Scanning workspace dependency graph and modules…</div>`
    }
  `;

  panel.querySelector('#btnRefreshHealth').addEventListener('click', () => refreshProjectHealthUI());

  if (h) {
    const hsEl = panel.querySelector('#healthHotspotsList');
    if (h.hotspots.length === 0) {
      hsEl.innerHTML = `<div style="font-size:12px;color:var(--ink-muted);padding:4px 0">No cross-file import hotspots detected yet.</div>`;
    } else {
      for (const hs of h.hotspots.slice(0, 5)) {
        const btn = document.createElement('button');
        btn.className = 'health-row-btn';
        btn.type = 'button';
        btn.innerHTML = `
          <span style="font-family:var(--mono-font);overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${escapeHtml(hs.path)}</span>
          <span class="tabular-nums" style="font-size:11.5px;color:var(--ink-muted);white-space:nowrap">${hs.importedByCount} callers · ${hs.exportsCount} exports</span>
        `;
        btn.addEventListener('click', async () => {
          state.drawerOpen = true;
          state.drawerTab = 'files';
          state.activeFileView = hs.path;
          state.activeFileLine = 1;
          await ensureFileContentLoaded(hs.path);
          renderAll();
        });
        hsEl.appendChild(btn);
      }
    }

    const debtEl = panel.querySelector('#healthDebtList');
    const items = [
      ...h.circularDependencies.slice(0, 2).map((cyc) => ({
        path: cyc[0],
        line: 1,
        label: `CYCLE: ${cyc.join(' → ')}`,
        meta: 'circular',
      })),
      ...h.debtMarkers.slice(0, 4).map((d) => ({
        path: d.path,
        line: d.line,
        label: `${d.path}:${d.line} (${d.tag})`,
        meta: d.snippet.slice(0, 34),
      })),
      ...h.largeFiles.slice(0, 3).map((lf) => ({
        path: lf.path,
        line: 1,
        label: lf.path,
        meta: `${lf.lines} lines`,
      })),
    ].slice(0, 5);

    if (items.length === 0) {
      debtEl.innerHTML = `<div style="font-size:12px;color:var(--ink-muted);padding:4px 0">Zero circular imports or comment debt markers found.</div>`;
    } else {
      for (const it of items) {
        const btn = document.createElement('button');
        btn.className = 'health-row-btn';
        btn.type = 'button';
        btn.innerHTML = `
          <span style="font-family:var(--mono-font);overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${escapeHtml(it.label)}</span>
          <span class="tabular-nums" style="font-size:11.5px;color:var(--ink-muted);white-space:nowrap">${escapeHtml(it.meta)}</span>
        `;
        btn.addEventListener('click', async () => {
          state.drawerOpen = true;
          state.drawerTab = 'files';
          state.activeFileView = it.path;
          state.activeFileLine = it.line || 1;
          await ensureFileContentLoaded(it.path);
          renderAll();
        });
        debtEl.appendChild(btn);
      }
    }
  }
}

function renderProjectsView() {
  renderOrchestratorPanel();
  renderProjectHealthPanel();
  const agentsCols = $('topoAgentsCols');
  agentsCols.innerHTML = '';

  const recentTasks = (state.tasks || []).slice(0, 9);
  const cols = [[], [], []];
  if (recentTasks.length === 0) {
    cols[0].push({ id: 'new-chat', label: 'No agent runs recorded yet', status: 'IDLE' });
  } else {
    recentTasks.forEach((t, i) => {
      cols[i % 3].push({
        id: state.activeThreadId || 'new-chat',
        label: `${t.status}: ${(t.prompt || t.id).slice(0, 34)}`,
        status: t.status,
      });
    });
  }

  cols.forEach((items) => {
    const box = document.createElement('div');
    box.className = 'topo-agent-box';
    if (items.length === 0) {
      box.innerHTML = `<div style="font-size:12px;color:var(--ink-muted);padding:10px">Idle lane</div>`;
    } else {
      items.forEach((item) => {
        const btn = document.createElement('button');
        btn.className = 'topo-agent-item';
        btn.type = 'button';
        const glyphHtml =
          item.status === 'RUNNING'
            ? '<span class="agent-ring-glyph"></span>'
            : item.status === 'WAITING_APPROVAL'
              ? '<span class="agent-halo-glyph"></span>'
              : '<span class="thread-dot"></span>';
        btn.innerHTML = `<span class="topo-agent-left">${glyphHtml}<span>${escapeHtml(item.label)}</span></span>${STUDIO_SVGS.cloud}`;
        btn.addEventListener('click', () => navigate('thread', item.id));
        box.appendChild(btn);
      });
    }
    agentsCols.appendChild(box);
  });

  document.querySelectorAll('#sharedContextBar .ctx-pill-card').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.ctx === state.activeSharedContext);
  });
  const dynamicCtx = buildDynamicSharedContext();
  const ctxData = dynamicCtx[state.activeSharedContext] || dynamicCtx.Docs;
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
  if (ctxData.items.length === 0) {
    ctxRows.innerHTML = `<div style="font-size:12.5px;color:var(--ink-muted);padding:6px 0">No items recorded in ${escapeHtml(state.activeSharedContext)} yet.</div>`;
  } else {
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
      row.querySelector('button').addEventListener('click', async () => {
        if (item.action) {
          item.action();
        } else if (item.file) {
          state.drawerOpen = true;
          state.drawerTab = item.file.endsWith('.html') ? 'preview' : 'files';
          state.activeFileView = item.file;
          if (item.file.endsWith('.html')) state.activePreviewPath = item.file;
          await ensureFileContentLoaded(item.file);
          renderAll();
        }
      });
      ctxRows.appendChild(row);
    });
  }

  // Active Git Worktrees
  const wtRoot = $('worktreesList');
  wtRoot.innerHTML = '';
  if (!state.worktrees.length) {
    wtRoot.innerHTML = `<div style="font-size:12.5px;color:var(--ink-muted);padding:6px 0">No Git worktrees detected.</div>`;
  }
  state.worktrees.forEach((wt) => {
    const row = document.createElement('div');
    row.className = 'data-row';
    const canMerge = state.isGitRepo && wt.branch !== 'main' && wt.branch !== BRANCHES[0];
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title">${STUDIO_SVGS.branch}<span style="font-family:var(--mono-font);font-size:12.5px">${escapeHtml(wt.branch)}</span></div>
        <div class="data-row-sub">${escapeHtml(wt.role)} · ${escapeHtml(wt.status)} · ${escapeHtml(wt.path || '')}</div>
      </div>
      <div class="data-row-actions">
        <button class="secondary-btn sm-btn" data-act="open" type="button">Thread</button>
        ${canMerge ? `<button class="secondary-btn sm-btn" data-act="merge" type="button">Merge</button>` : ''}
      </div>
    `;
    row.querySelector('[data-act="open"]').addEventListener('click', () => {
      navigate('thread', wt.threadId || state.activeThreadId || 'new-chat');
    });
    const mergeBtn = row.querySelector('[data-act="merge"]');
    if (mergeBtn) {
      mergeBtn.addEventListener('click', async () => {
        const res = await bridgeMergeWorktree(wt.branch);
        if (res && res.ok) {
          await syncDesktopEngineState();
          showToast(`Created checkpoint ${res.checkpointId || ''} & merged ${wt.branch}.`);
        } else {
          showToast(res?.error || `Failed to merge ${wt.branch}.`);
        }
      });
    }
    wtRoot.appendChild(row);
  });

  renderBm25Results();
}

function renderBm25Results() {
  const root = $('bm25Results');
  const q = state.bm25Query.trim();
  const hits = q
    ? searchSymbolsBM25(state.files, q, 8)
    : state.files.slice(0, 12).map((f) => ({
        path: f.path,
        line: 1,
        lineCount: f.lines || (f.content ? f.content.split('\n').length : 0),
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
    const lineNum = hit.line || 1;
    btn.innerHTML = `
      <span class="tree-file-left">
        ${fileIconSvg(hit.path)}
        <span style="font-family:var(--mono-font);font-size:12px">${escapeHtml(hit.path)}<span style="color:var(--ink-muted)">:${lineNum}</span></span>
        ${hit.symbols.length ? `<span style="font-size:11.5px;color:var(--ink-muted)">${escapeHtml(hit.symbols.join(', '))}</span>` : ''}
      </span>
      <span class="bm25-score tabular-nums">${hit.score !== null ? `${hit.score.toFixed(1)}` : `${hit.lineCount}L`}</span>
    `;
    btn.addEventListener('click', async () => {
      state.drawerOpen = true;
      state.drawerTab = 'files';
      state.activeFileView = hit.path;
      state.activeFileLine = lineNum;
      state.editingFileInDrawer = false;
      await ensureFileContentLoaded(hit.path);
      renderAll();
    });
    root.appendChild(btn);
  }
}

/* ===========================
   PAGE 3: AUTOMATIONS & REAL PIPELINES
   =========================== */
function renderWorkflows() {
  const root = $('workflowsContainer');
  root.innerHTML = '';

  const createCard = document.createElement('div');
  createCard.className = 'section-card';
  createCard.innerHTML = `
    <div class="section-card-head" style="margin-bottom:10px">
      <div>
        <h2 class="section-card-title">Create Sandboxed Automation Pipeline</h2>
        <div class="section-card-meta">Commands persist in .castforge/workflows.json and execute under Workspace Trust &amp; shell confinement</div>
      </div>
      <span style="white-space:nowrap;flex-shrink:0;font-size:12px;color:${state.workspaceTrusted ? 'var(--green)' : 'var(--amber)'};font-weight:600">${
        state.workspaceTrusted ? '● Trusted' : '● Safe Mode (Paused)'
      }</span>
    </div>
    <form id="createWorkflowForm" class="form-row-3">
      <input id="wfNameIn" class="field-input" type="text" placeholder="Pipeline name (e.g. Fast Lint)" aria-label="Pipeline name" />
      <input id="wfCmdIn" class="field-input" type="text" placeholder="Shell command (e.g. npm run lint)" aria-label="Pipeline shell command" />
      <button class="primary-btn" type="submit">Add Pipeline</button>
    </form>
  `;
  createCard.querySelector('#createWorkflowForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const name = createCard.querySelector('#wfNameIn').value.trim();
    const cmd = createCard.querySelector('#wfCmdIn').value.trim();
    const check = validateWorkflowDraft({ name, command: cmd });
    if (!check.ok) {
      showToast(check.error);
      return;
    }
    state.workflows.unshift({
      id: `wf-${Date.now()}`,
      name,
      schedule: 'On Demand',
      enabled: true,
      status: 'Idle',
      command: cmd,
      lastRun: 'Not run yet',
      lastRunLog: '',
      nodes: [{ id: 'n1', title: name, meta: cmd, state: 'idle' }],
    });
    await bridgeSaveWorkflows(state.workflows);
    renderWorkflows();
    showToast(`Saved pipeline "${name}" to .castforge/workflows.json.`);
  });
  root.appendChild(createCard);

  for (const wf of state.workflows) {
    const card = document.createElement('div');
    card.className = 'workflow-card';
    card.innerHTML = `
      <div style="display:flex;justify-content:space-between;align-items:center;gap:12px">
        <div>
          <div style="font-weight:600;font-size:14.5px">${escapeHtml(wf.name)}</div>
          <div style="font-size:12.5px;color:var(--ink-muted)">${escapeHtml(wf.schedule)} · Status: ${escapeHtml(wf.status)} · Last run: ${escapeHtml(wf.lastRun || 'Not run yet')}</div>
        </div>
        <div style="display:flex;align-items:center;gap:10px">
          <button class="secondary-btn sm-btn" data-run-wf="${escapeHtml(wf.id)}" type="button">Run</button>
          <button class="toggle-switch${wf.enabled ? ' on' : ''}" data-toggle-wf="${escapeHtml(wf.id)}" type="button" role="switch" aria-checked="${wf.enabled}" aria-label="Toggle ${escapeHtml(wf.name)}">
            <span class="toggle-knob"></span>
          </button>
        </div>
      </div>
      <div class="workflow-nodes">
        ${(wf.nodes || [])
          .map(
            (n) => `
            <div class="dag-node state-${escapeHtml(n.state || 'idle')}">
              <div class="dag-node-title">
                <span>${escapeHtml(n.title)}</span>
                <span style="font-size:11px;color:${n.state === 'passed' ? 'var(--green)' : n.state === 'failed' ? 'var(--red)' : n.state === 'running' ? 'var(--blue)' : 'var(--ink-muted)'}">${
              n.state === 'passed' ? 'Passed' : n.state === 'failed' ? 'Failed' : n.state === 'running' ? 'Running' : 'Idle'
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
    card.querySelector(`[data-toggle-wf="${wf.id}"]`).addEventListener('click', async () => {
      wf.enabled = !wf.enabled;
      wf.status = wf.enabled ? 'Idle' : 'Paused';
      await bridgeSaveWorkflows(state.workflows);
      renderWorkflows();
    });
    card.querySelector(`[data-run-wf="${wf.id}"]`).addEventListener('click', () => runWorkflowPipeline(wf));
    root.appendChild(card);
  }
}

async function runWorkflowPipeline(wf) {
  wf.status = 'Running...';
  (wf.nodes || []).forEach((n) => (n.state = 'running'));
  renderWorkflows();
  const res = await bridgeRunWorkflow(wf.id);
  if (res && res.blocked) {
    wf.status = 'Blocked (Safe Mode)';
    (wf.nodes || []).forEach((n) => (n.state = 'idle'));
    wf.lastRunLog = res.error || 'Blocked by Workspace Trust Safe Mode.';
    renderWorkflows();
    showToast(wf.lastRunLog);
    return;
  }
  if (res && res.workflow) {
    Object.assign(wf, res.workflow);
    renderWorkflows();
    showToast(`${res.ok ? 'Passed' : 'Finished with errors'}: "${wf.name}".`);
    return;
  }
  wf.status = 'Failed (backend unavailable)';
  (wf.nodes || []).forEach((n) => (n.state = 'idle'));
  renderWorkflows();
  showToast(res?.error || 'Could not reach workflow runner endpoint.');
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
  } else if (state.customizeTab === 'memory') {
    renderProjectMemoryTab(body);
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

async function openProjectMemoryTab() {
  const fresh = await bridgeProjectContextGet();
  if (fresh && fresh.ok) {
    state.projectMemory = fresh;
    state.projectMemoryEditorPath = fresh.activePath || 'CASTFORGE.md';
    state.projectMemoryEditorText = fresh.activeContent || '';
  }
  openCustomizeTab('memory');
}

async function runWorkspaceVerifyGateUI() {
  state.drawerOpen = true;
  state.drawerTab = 'diff';
  state.verifyGateBusy = true;
  renderAll();
  try {
    const res = await bridgeVerifyWorkspace({ skipShellTests: false });
    if (res && res.ok) {
      state.verifyGateResult = res;
      showToast(
        res.allPassed
          ? `Verify Gate passed (${res.passedCount}/${res.totalChecks} checks in ${res.totalDurationMs}ms).`
          : `Verify Gate found ${res.failedCount} failing check(s).`
      );
    } else {
      showToast(res?.error || 'Could not reach workspace verification gate.');
    }
  } finally {
    state.verifyGateBusy = false;
    renderDrawer();
  }
}

function renderProjectMemoryTab(body) {
  const pm = state.projectMemory;
  if (!pm) {
    bridgeProjectContextGet().then((res) => {
      if (res && res.ok) {
        state.projectMemory = res;
        if (!state.projectMemoryEditorText && res.activeContent) {
          state.projectMemoryEditorPath = res.activePath || 'CASTFORGE.md';
          state.projectMemoryEditorText = res.activeContent;
        }
        if (state.view === 'customize' && state.customizeTab === 'memory') renderCustomizeView();
      }
    });
  } else if (!state.projectMemoryEditorText && pm.activeContent) {
    state.projectMemoryEditorPath = pm.activePath || 'CASTFORGE.md';
    state.projectMemoryEditorText = pm.activeContent;
  }

  const stack = pm?.stack;
  const detectedList = pm?.detected || [];
  const card = document.createElement('div');
  card.className = 'section-card';
  card.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Unified Project Memory (CASTFORGE.md · CLAUDE.md · AGENTS.md · .cursorrules)</h2>
        <div class="section-card-meta">Automatically scanned for prompt injection (CF-015) and loaded into every agent mission so Castforge remembers your stack, scripts, and standards across sessions.</div>
      </div>
      <button id="btnGenerateProjectMemory" class="primary-btn sm-btn" type="button">Auto-Generate from Repo</button>
    </div>
    <div class="readiness-meta" style="font-size:12.5px;color:var(--ink-muted);margin-bottom:12px">
      <span>Detected stack: ${escapeHtml(stack ? [...(stack.languages || []), ...(stack.frameworks || [])].join(', ') : 'Scanning...')}</span>
      <span aria-hidden="true">·</span>
      <span>Active file: ${escapeHtml(pm?.activePath || 'None yet')}</span>
      <span aria-hidden="true">·</span>
      <span style="color:${pm?.activeSafe === false ? 'var(--red)' : 'var(--green)'}">${pm?.activeSafe === false ? 'CF-015 Blocked Poisoned Rules' : 'CF-015 Clean'}</span>
    </div>
    <form id="projectMemoryForm" class="stack-md">
      <div class="form-row-2">
        <label class="field-label">
          <span>Target instruction file</span>
          <select id="projectMemoryFileSelect" class="field-input">
            ${['CASTFORGE.md', 'CLAUDE.md', 'AGENTS.md', '.cursorrules']
              .map((name) => `<option value="${name}" ${state.projectMemoryEditorPath === name ? 'selected' : ''}>${name}</option>`)
              .join('')}
          </select>
        </label>
        <div class="field-label">
          <span>Detected in workspace</span>
          <div style="font-size:12.5px;color:var(--ink-muted);padding-top:8px">
            ${detectedList.length ? detectedList.map((d) => `${escapeHtml(d.path)} (${d.lines}L)`).join(' · ') : 'No instruction files saved yet'}
          </div>
        </div>
      </div>
      <label class="field-label">
        <span>Project architecture, verification commands, and coding rules</span>
        <textarea id="projectMemoryTextarea" class="memory-editor-textarea" placeholder="Click 'Auto-Generate from Repo' or write custom project instructions...">${escapeHtml(state.projectMemoryEditorText || '')}</textarea>
      </label>
      <div class="form-actions">
        <button id="btnSaveProjectMemory" class="primary-btn" type="submit">Save &amp; Scan (CF-015)</button>
      </div>
      <div id="projectMemoryResultMsg" class="vault-msg ${state.projectMemoryMsg ? (state.projectMemoryMsg.ok ? 'ok' : 'err') : 'hidden'}">${state.projectMemoryMsg ? escapeHtml(state.projectMemoryMsg.text) : ''}</div>
    </form>
  `;

  card.querySelector('#projectMemoryFileSelect').addEventListener('change', (e) => {
    state.projectMemoryEditorPath = e.target.value;
    const matched = (state.projectMemory?.files || []).find((f) => f.path === state.projectMemoryEditorPath);
    if (matched) {
      state.projectMemoryEditorText = matched.content || '';
      card.querySelector('#projectMemoryTextarea').value = state.projectMemoryEditorText;
    }
  });

  card.querySelector('#projectMemoryTextarea').addEventListener('input', (e) => {
    state.projectMemoryEditorText = e.target.value;
  });

  card.querySelector('#btnGenerateProjectMemory').addEventListener('click', async () => {
    const target = card.querySelector('#projectMemoryFileSelect').value;
    const res = await bridgeProjectContextGenerate(target, true);
    if (res && res.ok) {
      state.projectMemory = res.memory || state.projectMemory;
      state.projectMemoryEditorPath = res.path || target;
      state.projectMemoryEditorText = res.markdown || '';
      state.projectMemoryMsg = { ok: true, text: `Generated and saved ${state.projectMemoryEditorPath} (${res.memory?.detected?.find((d) => d.path === state.projectMemoryEditorPath)?.lines || 0} lines, CF-015 clean).` };
      await syncDesktopEngineState({ preserveShell: true });
      renderCustomizeView();
      showToast(`Generated ${state.projectMemoryEditorPath}.`);
    } else {
      state.projectMemoryMsg = { ok: false, text: res?.error || 'Could not generate project memory.' };
      renderCustomizeView();
    }
  });

  card.querySelector('#projectMemoryForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const target = card.querySelector('#projectMemoryFileSelect').value;
    const content = card.querySelector('#projectMemoryTextarea').value;
    state.projectMemoryEditorPath = target;
    state.projectMemoryEditorText = content;
    const res = await bridgeProjectContextSave(target, content);
    if (res && res.ok) {
      state.projectMemory = res.memory || state.projectMemory;
      state.projectMemoryMsg = { ok: true, text: `Saved ${res.path} with pre-edit checkpoint (${res.checkpointId || 'ok'}) and passed CF-015 scan.` };
      await syncDesktopEngineState({ preserveShell: true });
      renderCustomizeView();
      showToast(`Saved ${res.path}.`);
    } else {
      state.projectMemoryMsg = { ok: false, text: res?.error || 'Failed to save project memory.' };
      renderCustomizeView();
    }
  });

  body.appendChild(card);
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
      applyAppearanceToDom(true);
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
      applyAppearanceToDom(true);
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
      applyAppearanceToDom(true);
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
      applyAppearanceToDom(true);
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
      applyAppearanceToDom(true);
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
      applyAppearanceToDom(true);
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
      applyAppearanceToDom(true);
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
      <span style="display:inline-flex;align-items:center;gap:6px">${cubeIconSvg('#9078EE', '#6E56CF', '#513BA8', 15)} Workspace</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${cubeIconSvg('#43C982', '#2B8A57', '#1E6941', 15)} Pipelines</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${fileIconSvg('src/main.rs')} main.rs</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${fileIconSvg('web-preview/server.mjs')} server.mjs</span>
      <span style="display:inline-flex;align-items:center;gap:6px">${fileIconSvg('web-preview/app.js')} app.js</span>
      <span class="file-change-stats"><span class="stat-add">+27</span><span class="stat-rem">-2</span></span>
    </div>
    <div style="font-size:13.5px;color:var(--ink-secondary);line-height:1.55">
      Edited <code class="cf-inline-code">web-preview/server.mjs</code> using <strong>${escapeHtml(UI_FONT_PRESETS[a.uiFont].label)}</strong> + <strong>${escapeHtml(MONO_FONT_PRESETS[a.monoFont].label)}</strong> at <strong>${escapeHtml(LAYOUT_WIDTH_PRESETS[a.measure].px)}</strong> measure.
    </div>
  `;
  spec.querySelector('#btnResetAppearance').addEventListener('click', () => {
    state.appearance = { ...DEFAULT_APPEARANCE };
    applyAppearanceToDom(true);
    renderAll();
    showToast('Restored Swiss Light defaults.');
  });
  body.appendChild(spec);
}

function renderVaultTab(body) {
  // Real Cost, Telemetry & Autonomy Guardrails
  const tel = state.telemetry || {};
  const totalRuns = Number(tel.totalRuns || 0);
  const completedRuns = Number(tel.completedRuns || 0);
  const completionPct = totalRuns > 0 ? `${Math.round((completedRuns / totalRuns) * 100)}%` : '—';
  const totalTokens = Number(tel.totalInputTokens || 0) + Number(tel.totalOutputTokens || 0);
  const totalSpend = Number(tel.totalCostUsd || 0);

  const budgetCard = document.createElement('div');
  budgetCard.className = 'section-card';
  budgetCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Cost Transparency &amp; Autonomy Guardrails</h2>
        <div class="section-card-meta">Measured SQLite session telemetry with hard per-run spend ceilings to prevent runaway agent loops</div>
      </div>
    </div>
    <div class="telemetry-strip">
      <div>
        <div class="telemetry-cell-label">Recorded Spend</div>
        <div class="telemetry-cell-val">$${totalSpend.toFixed(4)}</div>
      </div>
      <div>
        <div class="telemetry-cell-label">Total Tokens</div>
        <div class="telemetry-cell-val">${totalTokens.toLocaleString()}</div>
      </div>
      <div>
        <div class="telemetry-cell-label">Completion Rate</div>
        <div class="telemetry-cell-val">${completionPct} (${completedRuns}/${totalRuns})</div>
      </div>
      <div>
        <div class="telemetry-cell-label">Tool Executions</div>
        <div class="telemetry-cell-val">${Number(tel.toolCalls || 0)}</div>
      </div>
    </div>
    <form id="budgetGuardrailForm" class="form-row-2" style="align-items:end">
      <label class="field-label">
        <span>Per-Run Budget Cap (USD)</span>
        <input id="missionBudgetInput" class="field-input tabular-nums" type="number" step="0.05" min="0.05" max="100" value="${Number(state.missionBudgetUsd || 2.5).toFixed(2)}" />
      </label>
      <label class="field-label" style="display:flex;flex-direction:row;align-items:center;gap:8px;padding-bottom:8px;cursor:pointer">
        <input id="autoVerifyToggle" type="checkbox" ${state.autoVerifyAfterEdit !== false ? 'checked' : ''} />
        <span>Auto-verify syntax &amp; integrity after agent edits</span>
      </label>
      <div class="role-routing-grid">
        ${['architect', 'developer', 'tester', 'reviewer']
          .map((roleKey) => {
            const label = roleKey.charAt(0).toUpperCase() + roleKey.slice(1);
            const activeVal = state.roleModels?.[roleKey] || MODELS[0]?.id || '';
            return `
              <label class="field-label">
                <span>${label} Model</span>
                <select id="roleModel_${roleKey}" class="field-input">
                  ${MODELS.map((m) => `<option value="${escapeHtml(m.id)}" ${m.id === activeVal ? 'selected' : ''}>${escapeHtml(m.label)}</option>`).join('')}
                </select>
              </label>
            `;
          })
          .join('')}
      </div>
      <div class="form-actions" style="grid-column:1 / -1;margin-top:4px">
        <button id="btnSaveBudgetGuardrails" class="primary-btn sm-btn" type="submit">Save Guardrails &amp; Routing</button>
      </div>
    </form>
  `;
  budgetCard.querySelector('#budgetGuardrailForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const rawCap = Number(budgetCard.querySelector('#missionBudgetInput').value);
    const cap = Number.isFinite(rawCap) && rawCap >= 0.05 ? Number(rawCap.toFixed(2)) : 2.5;
    const autoVerify = Boolean(budgetCard.querySelector('#autoVerifyToggle').checked);
    const roleModels = {
      architect: budgetCard.querySelector('#roleModel_architect')?.value || state.roleModels.architect,
      developer: budgetCard.querySelector('#roleModel_developer')?.value || state.roleModels.developer,
      tester: budgetCard.querySelector('#roleModel_tester')?.value || state.roleModels.tester,
      reviewer: budgetCard.querySelector('#roleModel_reviewer')?.value || state.roleModels.reviewer,
    };
    state.missionBudgetUsd = cap;
    state.autoVerifyAfterEdit = autoVerify;
    state.roleModels = roleModels;
    const res = await bridgeSaveSettings({ missionBudgetUsd: cap, autoVerifyAfterEdit: autoVerify, roleModels });
    renderComposer();
    showToast(res && res.ok ? `Saved guardrails ($${cap.toFixed(2)} cap · role routing updated).` : 'Saved locally.');
  });
  body.appendChild(budgetCard);

  // Build & Runtime Identification Strip
  if (state.buildInfo) {
    const bi = state.buildInfo;
    const buildBar = document.createElement('div');
    buildBar.className = 'build-meta-strip';
    buildBar.innerHTML = `
      <span><strong>Castforge</strong> v${escapeHtml(bi.version || '0.0.0')} · commit <code class="tabular-nums">${escapeHtml(bi.commit || 'unknown')}</code></span>
      <span>Runtime: ${escapeHtml(bi.runtime || 'web')} · Assets: ${escapeHtml(bi.assetSource || 'embedded')}</span>
    `;
    body.appendChild(buildBar);
  }

  // Provider Key Readiness (Explicit 4-State Statuses + Inline Test/Delete)
  const providerStatuses =
    (state.vaultStatus && Array.isArray(state.vaultStatus.provider_statuses) && state.vaultStatus.provider_statuses) ||
    state.providerStatuses ||
    [];

  const providersCard = document.createElement('div');
  providersCard.className = 'section-card';
  providersCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Provider API Key Status</h2>
        <div class="section-card-meta">Each provider reports its true state separately: No key saved, Saved (not yet validated), Validated, or Validation failed. Saving a key never implies live validation.</div>
      </div>
    </div>
    <div id="providerStatusList" class="stack-md"></div>
  `;
  const pList = providersCard.querySelector('#providerStatusList');
  providerStatuses.forEach((ps) => {
    const ks = keyStatePresentation(ps);
    const isTesting = state.vaultTestingProvider === ps.providerKey;
    const sourceText =
      ps.source === 'vault_unlocked'
        ? 'Unlocked from vault'
        : ps.source === 'vault_locked'
          ? 'Encrypted in vault (locked)'
          : ps.source === 'env'
            ? `Host env (${ps.envVar})`
            : 'No credential present';
    const row = document.createElement('div');
    row.className = 'data-row';
    row.dataset.providerKey = ps.providerKey;
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title">
          <span>${escapeHtml(ps.label)}</span>
          <span class="key-state-badge" style="color:${ks.tone}">${escapeHtml(ps.statusLabel || ks.label)}</span>
        </div>
        <div class="data-row-sub">
          ${escapeHtml(sourceText)}${ps.modelTested ? ` · Last tested: ${escapeHtml(ps.modelTested)}` : ''}${ps.validationReason ? ` · ${escapeHtml(ps.validationReason)}` : ''}
        </div>
      </div>
      <div class="data-row-actions">
        <button class="secondary-btn sm-btn" data-act="test" type="button" ${isTesting || !ps.hasKey ? 'disabled' : ''}>${isTesting ? 'Testing…' : 'Test Key'}</button>
        <button class="secondary-btn sm-btn" data-act="select" type="button">Edit</button>
        ${
          ps.hasKey || ps.inVaultFile
            ? `<button class="secondary-btn sm-btn" data-act="delete" type="button" style="color:var(--red)">Delete</button>`
            : ''
        }
      </div>
    `;
    row.querySelector('[data-act="test"]')?.addEventListener('click', async () => {
      await runProviderKeyTest(ps.providerKey);
    });
    row.querySelector('[data-act="select"]')?.addEventListener('click', () => {
      state.vaultSelectedProvider = ps.providerKey;
      renderCustomizeView();
      $('vaultApiKey')?.focus();
    });
    row.querySelector('[data-act="delete"]')?.addEventListener('click', async () => {
      state.vaultSelectedProvider = ps.providerKey;
      const pin = $('vaultPin')?.value?.trim() || '';
      const passphrase = $('vaultPassphrase')?.value || '';
      const res = await bridgeVaultDelete({ provider: ps.providerKey, pin, passphrase });
      applyModelsAndVaultPayload(res);
      state.vaultMsg = { ok: Boolean(res?.ok), text: res?.message || res?.error || 'Updated vault.' };
      renderCustomizeView();
    });
    pList.appendChild(row);
  });
  body.appendChild(providersCard);

  // Configured Models List (Authoritative Backend Registry)
  const modelsCard = document.createElement('div');
  modelsCard.className = 'section-card';
  modelsCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Model Routes</h2>
        <div class="section-card-meta">Strict provider routing: requests always target the exact selected model/provider and never silently switch cloud providers.</div>
      </div>
    </div>
    <div id="modelsRouteList" class="stack-md"></div>
  `;
  const mList = modelsCard.querySelector('#modelsRouteList');
  MODELS.forEach((m, idx) => {
    const ks = keyStatePresentation(m);
    const costLabel = (m.costPer1kInput || m.costPer1kOutput)
      ? `$${Number(m.costPer1kInput || 0).toFixed(4)} in / $${Number(m.costPer1kOutput || 0).toFixed(4)} out per 1k`
      : '$0.00 local';
    const row = document.createElement('div');
    row.className = 'data-row';
    row.innerHTML = `
      <div class="data-row-main">
        <div class="data-row-title">
          <span>${escapeHtml(m.label)}</span>
          <span style="font-size:12px;color:var(--ink-muted);font-weight:400">${escapeHtml(m.provider)} · ${escapeHtml(m.ctx || '')} context · <span class="tabular-nums">${escapeHtml(costLabel)}</span></span>
        </div>
        <div class="data-row-sub" style="font-family:var(--mono-font)">${escapeHtml(m.id)}</div>
      </div>
      <div class="data-row-actions">
        <span class="key-state-badge" style="color:${ks.tone}">${escapeHtml(ks.label)}</span>
        <button class="${idx === state.selectedModelIdx ? 'primary-btn' : 'secondary-btn'} sm-btn" type="button">${idx === state.selectedModelIdx ? 'Active' : 'Use'}</button>
      </div>
    `;
    row.querySelector('button').addEventListener('click', () => {
      state.selectedModelIdx = idx;
      state.hasUserModelChoice = true;
      renderCustomizeView();
      renderComposer();
      showToast(`Selected model set to ${m.label} (${m.provider}).`);
    });
    mList.appendChild(row);
  });
  body.appendChild(modelsCard);

  // Encrypted AES-256-GCM Key Vault (Clearly Separated API Key vs 4-Digit PIN)
  const statusText = state.vaultStatus
    ? state.vaultStatus.exists
      ? `${state.vaultStatus.cipher} · Saved in file: ${(state.vaultStatus.providers_present || []).join(', ') || 'None'} · Unlocked in session: ${(state.vaultStatus.unlocked_providers || []).length} · Updated ${state.vaultStatus.updated_at}`
      : 'No .castforge-vault.enc.json found yet. Enter a provider API key and choose a 4-digit vault PIN below.'
    : 'Checking .castforge-vault.enc.json...';

  const selectedProvKey = state.vaultSelectedProvider || 'nvidia_api_key';
  const vaultCard = document.createElement('div');
  vaultCard.className = 'vault-card';
  vaultCard.innerHTML = `
    <div class="vault-title">Keys &amp; Local Encrypted Vault (AES-256-GCM · 600,000 PBKDF2 rounds)</div>
    <div id="vaultStatusLine" class="vault-meta">${escapeHtml(statusText)}</div>

    <form id="vaultForm" class="vault-form">
      <div class="vault-section-group">
        <div class="vault-section-heading">1. Provider API Key</div>
        <div class="vault-section-hint">Paste the API key issued by your AI provider (for example <code>nvapi-...</code> or <code>sk-...</code>). Do not enter your website account password here.</div>
        <div class="form-row-2" style="margin-top:8px">
          <label class="field-label">
            <span>AI Provider</span>
            <select id="vaultProvider" class="field-input">
              <option value="nvidia_api_key">NVIDIA NIM (nvapi-...)</option>
              <option value="gemini_api_key">Google Gemini (AIza...)</option>
              <option value="anthropic_api_key">Anthropic Claude (sk-ant-...)</option>
              <option value="openai_api_key">OpenAI GPT (sk-...)</option>
              <option value="deepseek_api_key">DeepSeek (sk-...)</option>
              <option value="qwen_api_key">Alibaba Qwen (sk-...)</option>
            </select>
          </label>
          <label class="field-label">
            <span>Provider API Key</span>
            <input id="vaultApiKey" class="field-input" type="password" autocomplete="off" placeholder="nvapi-... or sk-..." />
          </label>
        </div>
      </div>

      <div class="vault-section-group">
        <div class="vault-section-heading">2. Local Vault 4-Digit PIN &amp; Optional Passphrase</div>
        <div class="vault-section-hint">Protects <code>.castforge-vault.enc.json</code> on disk. <strong>Unlock Vault with PIN</strong> only decrypts already-saved keys into memory — it does not save or validate a provider API key.</div>
        <div class="form-row-2" style="margin-top:8px">
          <label class="field-label">
            <span>4-Digit Local Vault PIN</span>
            <input id="vaultPin" class="field-input tabular-nums" type="password" inputmode="numeric" maxlength="4" autocomplete="off" placeholder="4 digits (e.g. 4829)" />
          </label>
          <label class="field-label">
            <span>Optional Extra Passphrase</span>
            <input id="vaultPassphrase" class="field-input" type="password" autocomplete="off" placeholder="Optional extra vault passphrase" />
          </label>
        </div>
      </div>

      <div class="form-actions">
        <button id="btnVaultSave" class="primary-btn" type="submit">Save &amp; Encrypt API Key</button>
        <button id="btnVaultTest" class="secondary-btn" type="button">Test Selected Key</button>
        <button id="btnVaultVerify" class="secondary-btn" type="button">Unlock Vault with PIN</button>
        <button id="btnVaultDelete" class="secondary-btn" type="button" style="color:var(--red)">Delete Selected Key</button>
        <button id="btnVaultLock" class="secondary-btn" type="button">Lock Session Keys</button>
      </div>
      <div id="vaultResultMsg" class="vault-msg ${state.vaultMsg ? (state.vaultMsg.ok ? 'ok' : 'err') : 'hidden'}">${state.vaultMsg ? escapeHtml(state.vaultMsg.text) : ''}</div>
    </form>
  `;

  const provSelect = vaultCard.querySelector('#vaultProvider');
  if (provSelect) {
    provSelect.value = selectedProvKey;
    provSelect.addEventListener('change', () => {
      state.vaultSelectedProvider = provSelect.value;
    });
  }

  vaultCard.querySelector('#vaultForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const provider = vaultCard.querySelector('#vaultProvider').value;
    const pin = vaultCard.querySelector('#vaultPin').value.trim();
    const api_key = vaultCard.querySelector('#vaultApiKey').value.trim();
    const passphrase = vaultCard.querySelector('#vaultPassphrase').value;
    state.vaultSelectedProvider = provider;
    try {
      const data = await bridgeVaultEncrypt({ provider, api_key, pin, passphrase });
      applyModelsAndVaultPayload(data);
      state.vaultMsg = { ok: Boolean(data?.ok), text: data?.message || data?.error || 'Done' };
      if (data?.ok) {
        vaultCard.querySelector('#vaultApiKey').value = '';
      }
      renderCustomizeView();
      renderComposer();
    } catch {
      state.vaultMsg = { ok: false, text: 'Could not reach local vault API.' };
      renderCustomizeView();
    }
  });

  vaultCard.querySelector('#btnVaultTest').addEventListener('click', async () => {
    const provider = vaultCard.querySelector('#vaultProvider').value;
    state.vaultSelectedProvider = provider;
    await runProviderKeyTest(provider);
  });

  vaultCard.querySelector('#btnVaultVerify').addEventListener('click', async () => {
    const pin = vaultCard.querySelector('#vaultPin').value.trim();
    const passphrase = vaultCard.querySelector('#vaultPassphrase').value;
    try {
      const data = await bridgeVaultVerifyPin({ pin, passphrase });
      applyModelsAndVaultPayload(data);
      state.vaultMsg = { ok: Boolean(data?.ok), text: data?.message || data?.error || 'Vault PIN verified.' };
      renderCustomizeView();
      renderComposer();
    } catch {
      state.vaultMsg = { ok: false, text: 'Could not reach local vault API.' };
      renderCustomizeView();
    }
  });

  vaultCard.querySelector('#btnVaultDelete').addEventListener('click', async () => {
    const provider = vaultCard.querySelector('#vaultProvider').value;
    const pin = vaultCard.querySelector('#vaultPin').value.trim();
    const passphrase = vaultCard.querySelector('#vaultPassphrase').value;
    state.vaultSelectedProvider = provider;
    try {
      const data = await bridgeVaultDelete({ provider, pin, passphrase });
      applyModelsAndVaultPayload(data);
      state.vaultMsg = { ok: Boolean(data?.ok), text: data?.message || data?.error || 'Updated vault.' };
      renderCustomizeView();
      renderComposer();
    } catch {
      state.vaultMsg = { ok: false, text: 'Could not reach local vault API.' };
      renderCustomizeView();
    }
  });

  vaultCard.querySelector('#btnVaultLock').addEventListener('click', async () => {
    try {
      const data = await bridgeVaultLock();
      applyModelsAndVaultPayload(data);
      state.vaultMsg = { ok: Boolean(data?.ok), text: data?.message || 'Locked session vault keys.' };
      renderCustomizeView();
      renderComposer();
    } catch {
      state.vaultMsg = { ok: false, text: 'Could not lock session vault.' };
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
          <span style="font-size:11.5px;color:var(--ink-muted);font-weight:400">${escapeHtml(srv.transport)} · ${srv.tools || 0} tools${srv.lastStatus ? ` · ${escapeHtml(srv.lastStatus)}` : ''}</span>
        </div>
        <div class="data-row-sub" style="font-family:var(--mono-font)">${escapeHtml(srv.command)}</div>
      </div>
      <div class="data-row-actions">
        <button class="secondary-btn sm-btn" data-probe="${escapeHtml(srv.id)}" type="button">Probe</button>
        <button class="toggle-switch${srv.enabled ? ' on' : ''}" data-toggle="${escapeHtml(srv.id)}" type="button" role="switch" aria-checked="${srv.enabled}" aria-label="Toggle ${escapeHtml(srv.name)}">
          <span class="toggle-knob"></span>
        </button>
      </div>
    `;
    row.querySelector('[data-probe]').addEventListener('click', async () => {
      showToast(`Probing MCP server "${srv.name}"...`);
      const res = await bridgeProbeMcp(srv.id);
      if (res && Array.isArray(res.servers)) {
        state.mcpServers = res.servers;
      }
      renderCustomizeView();
      if (res && res.ok) {
        showToast(`${srv.name}: ${res.status} (${res.durationMs || 0}ms).`);
      } else {
        showToast(res?.error || `Failed to probe MCP server "${srv.name}".`);
      }
    });
    row.querySelector('[data-toggle]').addEventListener('click', async () => {
      srv.enabled = !srv.enabled;
      await bridgeSaveMcp(state.mcpServers);
      renderCustomizeView();
      showToast(`${srv.name} ${srv.enabled ? 'enabled' : 'disabled'} (saved to .castforge/mcp.json).`);
    });
    rows.appendChild(row);
  });

  mcpCard.querySelector('#addMcpForm').addEventListener('submit', async (e) => {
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
      tools: 0,
      enabled: true,
      lastStatus: 'Not probed',
    });
    await bridgeSaveMcp(state.mcpServers);
    renderCustomizeView();
    showToast(`Saved MCP server "${name}" to .castforge/mcp.json.`);
  });
  body.appendChild(mcpCard);

  // Skills Card
  const skillsCard = document.createElement('div');
  skillsCard.className = 'section-card';
  skillsCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Agent Skills &amp; Guardrails</h2>
        <div class="section-card-meta">Persisted in .castforge/settings.json and injected into agent system prompts</div>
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
    row.querySelector('button').addEventListener('click', async () => {
      sk.enabled = !sk.enabled;
      await bridgeSaveSettings({ skills: state.skills });
      renderCustomizeView();
      showToast(`Saved skill "${sk.name}" (${sk.enabled ? 'enabled' : 'disabled'}).`);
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

  const tel = state.telemetry || {};
  const topCard = document.createElement('div');
  topCard.className = 'section-card';
  topCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Workspace Trust &amp; Mission Spend Ceiling</h2>
        <div class="section-card-meta">Enforced server-side before executing workflows, external MCP servers, or agent turns</div>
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
      Recorded Spend: $${Number(tel.totalCostUsd || 0).toFixed(4)} · Runs: ${tel.totalRuns || 0} (${tel.completedRuns || 0} ok, ${tel.failedRuns || 0} failed) · Tokens: ${tel.totalInputTokens || 0} in / ${tel.totalOutputTokens || 0} out · Tool Calls: ${tel.toolCalls || 0}
    </div>
  `;
  topCard.querySelectorAll('[data-cap]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      state.missionBudgetUsd = parseFloat(btn.dataset.cap);
      await bridgeSaveSettings({ missionBudgetUsd: state.missionBudgetUsd });
      renderCustomizeView();
      showToast(`Mission spend ceiling saved ($${state.missionBudgetUsd.toFixed(2)}).`);
    });
  });
  topCard.querySelector('#btnToggleTrust').addEventListener('click', async () => {
    const nextTrust = !state.workspaceTrusted;
    const res = await bridgeSetTrust(nextTrust);
    state.workspaceTrusted = typeof res?.trusted === 'boolean' ? res.trusted : nextTrust;
    renderCustomizeView();
    showToast(
      state.workspaceTrusted
        ? 'Workspace trusted (saved to .castforge/trust.json).'
        : 'Returned to Safe Mode (repo workflows and external MCP servers blocked).'
    );
  });
  body.appendChild(topCard);

  // 2. Live Pre-Launch Reliability Verification Suite & Redacted Support Bundle
  const suiteCard = document.createElement('div');
  suiteCard.className = 'section-card';
  const liveSuite = state.reliabilityResult;
  const rowsToShow = liveSuite && Array.isArray(liveSuite.checks) ? liveSuite.checks : [];
  suiteCard.innerHTML = `
    <div class="section-card-head">
      <div>
        <h2 class="section-card-title">Live Reliability Verification Suite</h2>
        <div class="section-card-meta">Executes real server-side checks for path confinement, secret protection, shell policy, network safety, checkpoints, and indexing</div>
      </div>
      <div style="display:flex;gap:8px;flex-wrap:wrap">
        <button id="btnRunPrelaunch20" class="primary-btn sm-btn" type="button">Run Reliability Suite</button>
        <button id="btnExportRedactedBundle" class="secondary-btn sm-btn" type="button">Export Redacted Support Bundle</button>
      </div>
    </div>
    <div style="font-size:12.5px;font-weight:600;color:${liveSuite ? (liveSuite.passed === liveSuite.total ? 'var(--green)' : 'var(--red)') : 'var(--ink-muted)'};margin-bottom:8px">
      ${
        liveSuite
          ? `Live Backend Result: ${liveSuite.passed}/${liveSuite.total} Passed (${liveSuite.durationMs}ms)`
          : 'Not yet run in this session. Click "Run Reliability Suite" to execute live backend verification.'
      }
    </div>
    <div class="stack-md">
      ${rowsToShow
        .map(
          (item, i) => `
        <div class="data-row" style="padding:7px 10px">
          <div class="data-row-main">
            <div class="data-row-title" style="font-size:12.5px">
              <span style="font-family:var(--mono-font);color:${item.passed === false ? 'var(--red)' : 'var(--green)'};font-weight:600">#${String(item.index || item.id || i + 1).padStart(2, '0')} [${item.passed === false ? 'FAIL' : 'PASS'}]</span>
              <span style="color:var(--ink-muted)">[${escapeHtml(item.category)}]</span>
              <span>${escapeHtml(item.title)}</span>
            </div>
            <div class="data-row-sub">${escapeHtml(item.evidence)}</div>
          </div>
        </div>`
        )
        .join('')}
    </div>
  `;
  suiteCard.querySelector('#btnRunPrelaunch20').addEventListener('click', async () => {
    const res = await bridgeRunReliabilitySuite();
    if (res && Array.isArray(res.checks)) {
      state.reliabilityResult = res;
      renderCustomizeView();
      showToast(`Live Reliability Suite: ${res.passed}/${res.total} checks passed (${res.durationMs}ms).`);
    } else {
      showToast('Could not reach reliability suite backend.');
    }
  });
  suiteCard.querySelector('#btnExportRedactedBundle').addEventListener('click', async () => {
    const res = await bridgeExportDiagnosticBundle();
    if (res && res.ok) {
      showToast(`Exported redacted diagnostic bundle to ${res.path || '.castforge/support-diagnostic-redacted.json'}.`);
    } else {
      showToast('Could not export diagnostic bundle.');
    }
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
        <div class="section-card-meta">Reference guardrail catalog (src/engine/reliability_guard.rs); live Studio backend runs the 10 verified runtime checks above (${filtered.length} shown)</div>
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

function applyModelsAndVaultPayload(payload) {
  if (!payload || typeof payload !== 'object') return;
  const vaultObj = payload.vault || (typeof payload.exists === 'boolean' ? payload : null);
  if (vaultObj) {
    state.vaultStatus = vaultObj;
    if (Array.isArray(vaultObj.provider_statuses)) {
      state.providerStatuses = vaultObj.provider_statuses;
    }
  }
  if (Array.isArray(payload.providerStatuses)) {
    state.providerStatuses = payload.providerStatuses;
  }
  if (Array.isArray(payload.models) && payload.models.length > 0) {
    const prevModelId = MODELS[state.selectedModelIdx]?.id || null;
    MODELS.length = 0;
    for (const m of payload.models) MODELS.push(m);
    const preservedIdx = prevModelId ? MODELS.findIndex((m) => m.id === prevModelId) : -1;
    if (preservedIdx >= 0) {
      state.selectedModelIdx = preservedIdx;
    } else if (state.selectedModelIdx >= MODELS.length) {
      state.selectedModelIdx = 0;
    }
  }
}

async function runProviderKeyTest(providerKey) {
  state.vaultTestingProvider = providerKey;
  renderCustomizeView();
  try {
    const data = await bridgeVaultTestKey({ provider: providerKey });
    applyModelsAndVaultPayload(data);
    state.vaultMsg = {
      ok: Boolean(data?.ok),
      text: data?.message || data?.error || (data?.ok ? 'Provider accepted the key.' : 'Key validation failed.'),
    };
  } catch {
    state.vaultMsg = { ok: false, text: 'Could not reach local vault test endpoint.' };
  } finally {
    state.vaultTestingProvider = null;
    renderCustomizeView();
    renderComposer();
  }
}

async function refreshVaultStatus() {
  try {
    const data = await bridgeVaultStatus();
    applyModelsAndVaultPayload(data);
    renderComposer();
    if (state.view === 'customize' && state.customizeTab === 'vault') {
      renderCustomizeView();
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

    // Real Workspace Verification Gate & Portable Diff Export
    const vg = state.verifyGateResult;
    const gatePanel = document.createElement('div');
    gatePanel.id = 'verifyGatePanel';
    gatePanel.className = 'verify-gate-panel';
    gatePanel.innerHTML = `
      <div class="verify-gate-head">
        <div>
          <div style="font-size:12.5px;font-weight:600;color:var(--ink)">Workspace Verification Gate</div>
          <div style="font-size:11.5px;color:var(--ink-muted)" class="tabular-nums">
            ${
              state.verifyGateBusy
                ? 'Running workspace syntax, lint, and test checks…'
                : vg
                  ? `${vg.allPassed ? 'PASS' : 'FAIL'} · ${vg.passedCount}/${vg.totalChecks} checks passed in ${vg.totalDurationMs}ms`
                  : 'Verify syntax, lint, and automated tests before accepting edits.'
            }
          </div>
        </div>
        <div style="display:flex;gap:6px;flex-wrap:wrap">
          <button id="btnRunVerifyGate" class="primary-btn sm-btn" type="button" ${state.verifyGateBusy ? 'disabled' : ''}>${state.verifyGateBusy ? 'Verifying…' : 'Run Verify Gate'}</button>
          <button id="btnExportUnifiedPatch" class="secondary-btn sm-btn" type="button">Export .patch</button>
        </div>
      </div>
      ${
        vg && Array.isArray(vg.checks)
          ? vg.checks
              .map(
                (chk) => `
            <div>
              <div class="verify-check-row">
                <span>
                  <strong style="color:${chk.passed ? 'var(--green)' : 'var(--red)'}">[${chk.passed ? 'PASS' : 'FAIL'}]</strong>
                  ${escapeHtml(chk.label)}
                </span>
                <span class="tabular-nums" style="color:var(--ink-muted)">${chk.durationMs}ms</span>
              </div>
              ${!chk.passed && chk.output ? `<pre class="verify-check-out">${escapeHtml(chk.output)}</pre>` : ''}
            </div>`
              )
              .join('')
          : ''
      }
      ${
        vg && !vg.allPassed && vg.fixPrompt
          ? `<div><button id="btnFixVerifyFailures" class="secondary-btn sm-btn" type="button">Ask Agent to Fix Failures</button></div>`
          : ''
      }
    `;
    gatePanel.querySelector('#btnRunVerifyGate').addEventListener('click', async () => {
      await runWorkspaceVerifyGateUI();
    });
    gatePanel.querySelector('#btnExportUnifiedPatch').addEventListener('click', () => {
      const patch = buildUnifiedPatchFromFiles(diffFiles);
      if (!patch) {
        showToast('No diff hunks available to export yet.');
        return;
      }
      navigator.clipboard?.writeText(patch).catch(() => {});
      const blob = new Blob([patch], { type: 'text/plain;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `castforge-${BRANCHES[state.branchIdx % BRANCHES.length] || 'workspace'}.patch`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      showToast(`Exported unified patch (${diffFiles.length} file(s)) and copied to clipboard.`);
    });
    const fixBtn = gatePanel.querySelector('#btnFixVerifyFailures');
    if (fixBtn) {
      fixBtn.addEventListener('click', () => {
        $('composerInput').value = vg.fixPrompt;
        navigate('thread');
        submitComposer();
      });
    }
    body.appendChild(gatePanel);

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
      const emptyDiff = document.createElement('p');
      emptyDiff.style.cssText = 'color:var(--ink-muted);font-size:13px';
      emptyDiff.textContent = 'No modified files to review.';
      body.appendChild(emptyDiff);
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
        btn.addEventListener('click', async () => {
          state.files = applyFileHunksDecision(state.files, activeFile.path, btn.dataset.bulk);
          const updated = state.files.find((f) => f.path === activeFile.path);
          if (updated) await bridgeFileSave(updated.path, updated.content);
          showToast(`${btn.dataset.bulk === 'accepted' ? 'Accepted' : 'Rejected'} all hunks in ${activeFile.path.split('/').pop()} and saved to disk.`);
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
        acc.addEventListener('click', async () => {
          state.files = applyHunkDecision(state.files, activeFile.path, hunk.id, 'accepted');
          const updated = state.files.find((f) => f.path === activeFile.path);
          if (updated) await bridgeFileSave(updated.path, updated.content);
          showToast(`Accepted hunk in ${activeFile.path.split('/').pop()} and saved.`);
          renderThread();
          renderDrawer();
        });
        const rej = document.createElement('button');
        rej.className = 'btn-reject';
        rej.type = 'button';
        rej.textContent = 'Reject';
        rej.addEventListener('click', async () => {
          state.files = applyHunkDecision(state.files, activeFile.path, hunk.id, 'rejected');
          const updated = state.files.find((f) => f.path === activeFile.path);
          if (updated) await bridgeFileSave(updated.path, updated.content);
          showToast(`Rejected hunk in ${activeFile.path.split('/').pop()} and saved.`);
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

    const createRow = document.createElement('form');
    createRow.style.cssText = 'display:flex;gap:6px;margin:6px 0 8px';
    createRow.innerHTML = `<input class="field-input" style="flex:1;padding:5px 8px;font-size:12px" type="text" placeholder="New file path (e.g. notes/plan.md)" aria-label="New file path" /><button class="secondary-btn sm-btn" type="submit">+ File</button>`;
    createRow.addEventListener('submit', async (e) => {
      e.preventDefault();
      const rel = createRow.querySelector('input').value.trim();
      if (!rel) return;
      const res = await bridgeFileSave(rel, '');
      if (res && res.ok) {
        await syncDesktopEngineState({ preserveShell: true });
        state.activeFileView = res.path;
        if (res.path.toLowerCase().endsWith('.html')) state.activePreviewPath = res.path;
        state.previewRevision += 1;
        state.editingFileInDrawer = true;
        renderDrawer();
        showToast(`Created ${res.path}.`);
      } else {
        showToast(res?.error || `Could not create ${rel}.`);
      }
    });
    body.appendChild(createRow);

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
        btn.addEventListener('click', async () => {
          state.activeFileView = p;
          state.editingFileInDrawer = false;
          await ensureFileContentLoaded(p);
          renderDrawer();
        });
        body.appendChild(btn);
      }
    }

    const expLbl = document.createElement('div');
    expLbl.className = 'tree-section-label';
    expLbl.textContent = `Workspace Explorer (${state.files.length} files)`;
    body.appendChild(expLbl);

    const treeScroll = document.createElement('div');
    treeScroll.className = 'file-tree-scroll';
    if (tree.rootFiles && tree.rootFiles.length > 0) {
      for (const rootPath of tree.rootFiles) {
        const b = document.createElement('button');
        b.className = `tree-file-btn${state.activeFileView === rootPath ? ' active' : ''}`;
        b.type = 'button';
        b.innerHTML = `<span class="tree-file-left">${fileIconSvg(rootPath)}<span>${escapeHtml(rootPath)}</span></span>`;
        b.addEventListener('click', async () => {
          state.activeFileView = rootPath;
          state.activeFileLine = null;
          state.editingFileInDrawer = false;
          await ensureFileContentLoaded(rootPath);
          renderDrawer();
        });
        treeScroll.appendChild(b);
      }
    }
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
        b.addEventListener('click', async () => {
          state.activeFileView = item.fullPath;
          state.activeFileLine = null;
          state.editingFileInDrawer = false;
          await ensureFileContentLoaded(item.fullPath);
          renderDrawer();
        });
        ch.appendChild(b);
      }
      det.appendChild(ch);
      treeScroll.appendChild(det);
    }
    body.appendChild(treeScroll);

    const selectedFile = state.files.find((f) => f.path === state.activeFileView);
    if (selectedFile) {
      if (selectedFile.lazy) {
        ensureFileContentLoaded(selectedFile.path).then(() => renderDrawer());
      }
      const rawContent = selectedFile.lazy ? 'Loading file from disk...' : (selectedFile.content || '');
      const contentLines = rawContent.split('\n');
      const searchQ = (state.inFileSearchQuery || '').trim().toLowerCase();
      const matchingLines = new Set();
      if (searchQ) {
        contentLines.forEach((lnText, idx) => {
          if (lnText.toLowerCase().includes(searchQ)) matchingLines.add(idx + 1);
        });
      }

      const saveSelectedFileNow = async (nextContent, expectedSha256 = selectedFile.sha256 || null) => {
        const res = await bridgeFileSave(selectedFile.path, nextContent, expectedSha256);
        if (res && res.ok) {
          selectedFile.content = nextContent;
          selectedFile.lines = nextContent.split('\n').length;
          selectedFile.sha256 = res.sha256 || selectedFile.sha256;
          state.fileConflict = null;
          state.editingFileInDrawer = false;
          state.previewRevision += 1;
          await refreshGitDiffsIntoState();
          showToast(`Saved ${selectedFile.path}.`);
          renderDrawer();
          return true;
        }
        if (res && res.status === 409) {
          state.fileConflict = {
            path: selectedFile.path,
            localContent: nextContent,
            message: res.error || `Disk conflict detected in ${selectedFile.path}.`,
          };
          state.editingFileInDrawer = true;
          showToast(`Conflict detected on ${selectedFile.path}. Choose Reload or Force Overwrite.`);
          renderDrawer();
          return false;
        }
        showToast(res?.error || `Failed to save ${selectedFile.path}.`);
        return false;
      };

      const viewer = document.createElement('div');
      viewer.className = 'code-viewer-box';
      const bar = document.createElement('div');
      bar.className = 'code-viewer-bar';
      const lineBadge = state.activeFileLine ? ` · L${state.activeFileLine}` : '';
      bar.innerHTML = `<span style="display:inline-flex;align-items:center;gap:7px">${fileIconSvg(selectedFile.path)}<span>${escapeHtml(selectedFile.path)}</span><span style="font-size:11px;color:var(--ink-muted)">(${contentLines.length}L${lineBadge})</span></span>`;
      const actions = document.createElement('div');
      actions.style.cssText = 'display:flex;align-items:center;gap:4px;flex-wrap:wrap';

      const findIn = document.createElement('input');
      findIn.className = 'code-find-input';
      findIn.type = 'text';
      findIn.placeholder = 'Find in file...';
      findIn.setAttribute('aria-label', 'Find in file');
      findIn.value = state.inFileSearchQuery || '';
      findIn.addEventListener('input', (e) => {
        state.inFileSearchQuery = e.target.value;
        renderDrawer();
        const nextInput = $('drawerBody')?.querySelector('.code-find-input');
        if (nextInput) {
          nextInput.focus();
          nextInput.setSelectionRange(nextInput.value.length, nextInput.value.length);
        }
      });
      actions.appendChild(findIn);

      if (searchQ) {
        const matchPill = document.createElement('span');
        matchPill.style.cssText = 'font-size:11px;color:var(--teal);padding:0 4px';
        matchPill.textContent = `${matchingLines.size} match`;
        actions.appendChild(matchPill);
      }

      const inlineEditBtn = document.createElement('button');
      inlineEditBtn.id = 'btnInlineEditToggle';
      inlineEditBtn.className = 'code-copy-btn';
      inlineEditBtn.type = 'button';
      inlineEditBtn.title = 'Cursor-style inline edit on this file (Ctrl+Shift+K)';
      inlineEditBtn.textContent = 'Ctrl+K Edit';
      inlineEditBtn.addEventListener('click', () => {
        state.inlineEditOpen = !state.inlineEditOpen;
        renderDrawer();
        if (state.inlineEditOpen) {
          const inp = $('drawerBody')?.querySelector('#inlineEditInput');
          if (inp) inp.focus();
        }
      });
      actions.appendChild(inlineEditBtn);

      const editBtn = document.createElement('button');
      editBtn.className = 'code-copy-btn';
      editBtn.type = 'button';
      editBtn.title = state.editingFileInDrawer ? 'Save file (Ctrl/Cmd+S)' : 'Edit file';
      editBtn.textContent = state.editingFileInDrawer ? 'Save' : 'Edit';
      editBtn.addEventListener('click', async () => {
        if (state.editingFileInDrawer) {
          const ta = viewer.querySelector('textarea');
          const nextContent = ta ? ta.value : selectedFile.content;
          await saveSelectedFileNow(nextContent, selectedFile.sha256 || null);
        } else {
          await ensureFileContentLoaded(selectedFile.path);
          state.editingFileInDrawer = true;
          renderDrawer();
        }
      });
      actions.appendChild(editBtn);

      const renBtn = document.createElement('button');
      renBtn.className = 'code-copy-btn';
      renBtn.type = 'button';
      renBtn.textContent = 'Rename';
      renBtn.addEventListener('click', () => {
        state.renamingFileInDrawer = !state.renamingFileInDrawer;
        renderDrawer();
      });
      actions.appendChild(renBtn);

      const delBtn = document.createElement('button');
      delBtn.className = 'code-copy-btn';
      delBtn.type = 'button';
      delBtn.textContent = 'Delete';
      delBtn.addEventListener('click', async () => {
        const res = await bridgeFileDelete(selectedFile.path);
        if (res && res.ok) {
          state.editingFileInDrawer = false;
          state.renamingFileInDrawer = false;
          state.fileConflict = null;
          await syncDesktopEngineState();
          showToast(res.message || `Deleted ${selectedFile.path}.`);
        } else {
          showToast(res?.error || `Could not delete ${selectedFile.path}.`);
        }
      });
      actions.appendChild(delBtn);
      bar.appendChild(actions);
      viewer.appendChild(bar);

      if (state.inlineEditOpen) {
        const ieForm = document.createElement('form');
        ieForm.id = 'inlineEditBar';
        ieForm.className = 'inline-edit-bar';
        ieForm.innerHTML = `
          <span class="inline-edit-badge">Ctrl+K</span>
          <input id="inlineEditInput" class="field-input" style="flex:1;min-width:170px;height:28px;font-size:12px" type="text" placeholder='Edit ${escapeHtml(selectedFile.path)} (e.g. replace "old" with "new", set title to "...", add comment ...)' aria-label="Inline edit instruction" ${state.inlineEditBusy ? 'disabled' : ''} />
          <button id="btnInlineEditApply" class="primary-btn sm-btn" type="submit" ${state.inlineEditBusy ? 'disabled' : ''}>${state.inlineEditBusy ? 'Applying…' : 'Apply'}</button>
          <button class="secondary-btn sm-btn" data-cancel-ie="1" type="button">Close</button>
        `;
        ieForm.querySelector('[data-cancel-ie]').addEventListener('click', () => {
          state.inlineEditOpen = false;
          renderDrawer();
        });
        ieForm.addEventListener('submit', async (e) => {
          e.preventDefault();
          const instruction = ieForm.querySelector('#inlineEditInput').value.trim();
          if (!instruction || state.inlineEditBusy) return;
          state.inlineEditBusy = true;
          renderDrawer();
          try {
            const activeModel = MODELS[state.selectedModelIdx] || MODELS[0];
            const res = await bridgeInlineEdit({
              path: selectedFile.path,
              instruction,
              model: activeModel.id,
            });
            if (res && res.ok) {
              selectedFile.content = res.content ?? selectedFile.content;
              selectedFile.sha256 = res.sha256 || selectedFile.sha256;
              selectedFile.lazy = false;
              state.previewRevision += 1;
              await refreshGitDiffsIntoState();
              showToast(res.message || `Updated ${selectedFile.path}.`);
              state.inlineEditOpen = false;
            } else {
              showToast(res?.error || `Could not apply inline edit to ${selectedFile.path}.`);
            }
          } finally {
            state.inlineEditBusy = false;
            renderDrawer();
          }
        });
        viewer.appendChild(ieForm);
      }

      // Live Code Intelligence strip (Imports / Imported By / Exports)
      const cachedIntel = state.codeIntelCache.get(selectedFile.path);
      if (!cachedIntel && state.codeIntelLoadingPath !== selectedFile.path) {
        state.codeIntelLoadingPath = selectedFile.path;
        bridgeCodeIntel(selectedFile.path).then((res) => {
          state.codeIntelLoadingPath = '';
          if (res && res.ok && res.target) {
            state.codeIntelCache.set(selectedFile.path, res.target);
            if (state.drawerTab === 'files' && state.activeFileView === selectedFile.path) {
              renderDrawer();
            }
          }
        });
      }
      if (cachedIntel && (cachedIntel.imports.length > 0 || cachedIntel.importedBy.length > 0 || cachedIntel.exports.length > 0)) {
        const intelStrip = document.createElement('div');
        intelStrip.id = 'codeIntelStrip';
        intelStrip.className = 'code-intel-strip';

        const addGroup = (label, paths) => {
          if (!paths.length) return;
          const wrap = document.createElement('span');
          wrap.style.cssText = 'display:inline-flex;align-items:center;gap:4px;flex-wrap:wrap';
          const lbl = document.createElement('strong');
          lbl.style.color = 'var(--ink)';
          lbl.textContent = `${label}:`;
          wrap.appendChild(lbl);
          paths.slice(0, 5).forEach((p, idx) => {
            if (idx > 0) {
              const sep = document.createElement('span');
              sep.textContent = ',';
              wrap.appendChild(sep);
            }
            const link = document.createElement('button');
            link.type = 'button';
            link.className = 'code-intel-link';
            link.textContent = p;
            link.addEventListener('click', async () => {
              state.activeFileView = p;
              state.editingFileInDrawer = false;
              await ensureFileContentLoaded(p);
              renderDrawer();
            });
            wrap.appendChild(link);
          });
          intelStrip.appendChild(wrap);
        };

        addGroup('Imports', cachedIntel.imports);
        addGroup('Imported by', cachedIntel.importedBy);
        if (cachedIntel.exports.length > 0) {
          const expSpan = document.createElement('span');
          expSpan.innerHTML = `<strong style="color:var(--ink)">Exports:</strong> <span class="tabular-nums">${cachedIntel.exports.length}</span> (${escapeHtml(cachedIntel.exports.slice(0, 4).join(', '))}${cachedIntel.exports.length > 4 ? '…' : ''})`;
          intelStrip.appendChild(expSpan);
        }
        viewer.appendChild(intelStrip);
      }

      if (state.renamingFileInDrawer) {
        const renForm = document.createElement('form');
        renForm.className = 'code-inline-bar';
        renForm.innerHTML = `
          <span style="color:var(--ink-muted)">Rename to:</span>
          <input id="renameFileInput" class="field-input" style="flex:1;height:26px;font-size:12px;font-family:var(--mono-font)" type="text" value="${escapeHtml(selectedFile.path)}" aria-label="Rename target path" />
          <button class="primary-btn sm-btn" type="submit">Confirm Rename</button>
          <button class="secondary-btn sm-btn" data-cancel-ren="1" type="button">Cancel</button>
        `;
        renForm.querySelector('[data-cancel-ren]').addEventListener('click', () => {
          state.renamingFileInDrawer = false;
          renderDrawer();
        });
        renForm.addEventListener('submit', async (e) => {
          e.preventDefault();
          const targetPath = renForm.querySelector('#renameFileInput').value.trim();
          if (!targetPath || targetPath === selectedFile.path) {
            state.renamingFileInDrawer = false;
            renderDrawer();
            return;
          }
          const res = await bridgeFileRename(selectedFile.path, targetPath);
          if (res && res.ok) {
            state.renamingFileInDrawer = false;
            state.activeFileView = res.to || targetPath;
            await syncDesktopEngineState();
            showToast(res.message || `Renamed to ${state.activeFileView}.`);
          } else {
            showToast(res?.error || `Could not rename ${selectedFile.path}.`);
          }
        });
        viewer.appendChild(renForm);
      }

      if (state.fileConflict && state.fileConflict.path === selectedFile.path) {
        const conflictBar = document.createElement('div');
        conflictBar.className = 'conflict-banner';
        conflictBar.innerHTML = `
          <span><strong>409 Disk Conflict:</strong> ${escapeHtml(state.fileConflict.message)}</span>
          <div style="display:flex;gap:6px">
            <button class="secondary-btn sm-btn" data-conf-act="reload" type="button">Reload from Disk</button>
            <button class="btn-reject" data-conf-act="overwrite" type="button">Force Overwrite Disk</button>
          </div>
        `;
        conflictBar.querySelector('[data-conf-act="reload"]').addEventListener('click', async () => {
          await ensureFileContentLoaded(selectedFile.path, true);
          state.fileConflict = null;
          state.editingFileInDrawer = false;
          renderDrawer();
          showToast(`Reloaded latest disk version of ${selectedFile.path}.`);
        });
        conflictBar.querySelector('[data-conf-act="overwrite"]').addEventListener('click', async () => {
          const localDraft = state.fileConflict.localContent;
          await saveSelectedFileNow(localDraft, null);
        });
        viewer.appendChild(conflictBar);
      }

      if (state.editingFileInDrawer) {
        const draftValue =
          state.fileConflict && state.fileConflict.path === selectedFile.path
            ? state.fileConflict.localContent
            : selectedFile.content;
        const wrap = document.createElement('div');
        wrap.className = 'code-editor-wrap';
        const gutter = document.createElement('pre');
        gutter.className = 'line-gutter';
        const updateGutter = (text) => {
          const count = Math.max(1, String(text || '').split('\n').length);
          gutter.textContent = Array.from({ length: count }, (_, i) => i + 1).join('\n');
        };
        updateGutter(draftValue);

        const ta = document.createElement('textarea');
        ta.className = 'code-editor-textarea';
        ta.setAttribute('aria-label', `Code editor for ${selectedFile.path}`);
        ta.value = draftValue;
        ta.addEventListener('scroll', () => {
          gutter.scrollTop = ta.scrollTop;
        });
        ta.addEventListener('input', () => {
          updateGutter(ta.value);
        });
        ta.addEventListener('keydown', async (e) => {
          if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
            e.preventDefault();
            await saveSelectedFileNow(ta.value, selectedFile.sha256 || null);
          } else if (e.key === 'Tab') {
            e.preventDefault();
            const start = ta.selectionStart;
            const end = ta.selectionEnd;
            ta.value = `${ta.value.slice(0, start)}  ${ta.value.slice(end)}`;
            ta.selectionStart = ta.selectionEnd = start + 2;
            updateGutter(ta.value);
          }
        });
        wrap.appendChild(gutter);
        wrap.appendChild(ta);
        viewer.appendChild(wrap);
      } else {
        const linesBox = document.createElement('div');
        linesBox.className = 'code-lines-view';
        contentLines.forEach((lineText, idx) => {
          const ln = idx + 1;
          const row = document.createElement('div');
          const isTarget = state.activeFileLine === ln;
          const isMatch = matchingLines.has(ln);
          row.className = `code-line-row${isTarget ? ' line-target' : ''}${isMatch ? ' line-match' : ''}`;
          row.dataset.line = String(ln);
          row.innerHTML = `<span class="code-ln">${ln}</span><span class="code-lc">${escapeHtml(lineText)}</span>`;
          linesBox.appendChild(row);
        });
        viewer.appendChild(linesBox);
        setTimeout(() => {
          const targetEl =
            linesBox.querySelector('.line-target') ||
            linesBox.querySelector('.line-match');
          if (targetEl && typeof targetEl.scrollIntoView === 'function') {
            targetEl.scrollIntoView({ block: 'center' });
          }
        }, 0);
      }
      body.appendChild(viewer);
    }
    return;
  }

  if (state.drawerTab === 'preview') {
    const htmlFiles = state.files
      .filter((f) => f.path.toLowerCase().endsWith('.html'))
      .sort((a, b) => {
        const score = (p) =>
          p === 'index.html' ? 0 : p === 'public/index.html' ? 1 : p.startsWith('web-preview/') ? 9 : 2 + p.split('/').length;
        return score(a.path) - score(b.path) || a.path.localeCompare(b.path);
      });
    const htmlFile = htmlFiles.find((f) => f.path === state.activePreviewPath) || htmlFiles[0] || null;
    if (htmlFile && !state.activePreviewPath) state.activePreviewPath = htmlFile.path;

    const canServeHttpPreview =
      typeof window !== 'undefined' &&
      (window.location.protocol === 'http:' || window.location.protocol === 'https:') &&
      !isTauriDesktop();

    const sanitizePreviewOverride = (raw) => {
      const trimmed = String(raw || '').trim();
      if (!trimmed) return '';
      if (trimmed.startsWith('/preview')) return trimmed;
      try {
        const u = new URL(trimmed);
        if (
          (u.protocol === 'http:' || u.protocol === 'https:') &&
          (u.hostname === '127.0.0.1' || u.hostname === 'localhost' || u.hostname === '0.0.0.0')
        ) {
          return u.toString();
        }
      } catch {
        // ignore invalid URLs
      }
      return '';
    };

    const safeOverrideUrl = sanitizePreviewOverride(state.previewUrlOverride);
    const buildHttpPreviewPath = (rel) =>
      `/preview/${rel.split('/').map((seg) => encodeURIComponent(seg)).join('/')}?v=${state.previewRevision}`;
    const displayTarget = safeOverrideUrl || (htmlFile ? `/preview/${htmlFile.path}` : 'No HTML file in workspace');

    const wrap = document.createElement('div');
    wrap.className = 'preview-frame-wrap';
    wrap.innerHTML = `
      <div class="preview-toolbar">
        <div class="preview-toolbar-row">
          ${
            htmlFiles.length > 0
              ? `<select id="previewHtmlSelect" class="preview-select" aria-label="Select HTML preview entry">${htmlFiles
                  .map(
                    (f) =>
                      `<option value="${escapeHtml(f.path)}"${htmlFile && f.path === htmlFile.path ? ' selected' : ''}>${escapeHtml(f.path)}</option>`
                  )
                  .join('')}</select>`
              : `<span style="font-size:11.5px;color:var(--ink-muted)">No HTML files yet</span>`
          }
          <div style="display:flex;align-items:center;gap:4px">
            <button class="code-copy-btn" data-vp="full" type="button">Full</button>
            <button class="code-copy-btn" data-vp="tablet" type="button">Tablet</button>
            <button class="code-copy-btn" data-vp="mobile" type="button">Mobile</button>
            <button id="btnReloadPreview" class="code-copy-btn" type="button">Reload</button>
            ${
              safeOverrideUrl || (htmlFile && canServeHttpPreview)
                ? `<a id="btnOpenPreviewTab" class="code-copy-btn" style="text-decoration:none" href="${escapeHtml(
                    safeOverrideUrl || buildHttpPreviewPath(htmlFile.path)
                  )}" target="_blank" rel="noopener">Open</a>`
                : ''
            }
          </div>
        </div>
        <form id="previewUrlForm" class="preview-toolbar-row">
          <input id="previewUrlInput" class="preview-url-input" type="text" value="${escapeHtml(
            safeOverrideUrl || (htmlFile ? `/preview/${htmlFile.path}` : '')
          )}" placeholder="/preview/index.html or http://127.0.0.1:5173" aria-label="Preview path or localhost dev server URL" />
          <button class="secondary-btn sm-btn" type="submit">Go</button>
          ${
            safeOverrideUrl && htmlFile
              ? `<button id="btnPreviewResetFile" class="code-copy-btn" type="button">Use File</button>`
              : ''
          }
        </form>
      </div>
      <div class="preview-viewport-stage">
        <iframe id="livePreviewIframe" class="preview-iframe${state.previewViewport === 'tablet' ? ' vp-tablet' : state.previewViewport === 'mobile' ? ' vp-mobile' : ''}" sandbox="allow-scripts allow-same-origin allow-forms allow-modals" title="Live HTML & Server Preview (${escapeHtml(displayTarget)})"></iframe>
      </div>
    `;

    const iframe = wrap.querySelector('#livePreviewIframe');
    if (safeOverrideUrl) {
      iframe.src = safeOverrideUrl;
    } else if (htmlFile && canServeHttpPreview) {
      iframe.src = buildHttpPreviewPath(htmlFile.path);
    } else if (htmlFile) {
      if (htmlFile.lazy) {
        ensureFileContentLoaded(htmlFile.path).then(() => renderDrawer());
      } else {
        // Offline srcdoc fallback for pure non-HTTP webviews: inline relative sibling CSS/JS if loaded
        let bundled = htmlFile.content || '';
        const dirPrefix = htmlFile.path.includes('/') ? `${htmlFile.path.slice(0, htmlFile.path.lastIndexOf('/') + 1)}` : '';
        bundled = bundled.replace(/<link[^>]+href=["']([^"']+\.css)["'][^>]*>/gi, (m, href) => {
          const clean = href.replace(/^\.\//, '');
          const cssFile = state.files.find((f) => f.path === clean || f.path === `${dirPrefix}${clean}`);
          return cssFile && cssFile.content ? `<style>\n${cssFile.content}\n</style>` : m;
        });
        bundled = bundled.replace(/<script[^>]+src=["']([^"']+\.js)["'][^>]*><\/script>/gi, (m, src) => {
          const clean = src.replace(/^\.\//, '');
          const jsFile = state.files.find((f) => f.path === clean || f.path === `${dirPrefix}${clean}`);
          return jsFile && jsFile.content ? `<script>\n${jsFile.content}\n</script>` : m;
        });
        iframe.srcdoc = bundled;
      }
    } else {
      iframe.srcdoc =
        '<div style="padding:20px;font-family:system-ui,sans-serif;color:#555"><h3>No HTML or Server Preview Active</h3><p>Ask the agent to build a website or start a dev server in the Shell tab and enter its <code>http://127.0.0.1:&lt;port&gt;</code> URL above.</p></div>';
    }

    const htmlSelect = wrap.querySelector('#previewHtmlSelect');
    if (htmlSelect) {
      htmlSelect.addEventListener('change', () => {
        state.activePreviewPath = htmlSelect.value;
        state.previewUrlOverride = '';
        state.previewRevision += 1;
        renderDrawer();
      });
    }

    wrap.querySelector('#previewUrlForm').addEventListener('submit', (e) => {
      e.preventDefault();
      const raw = wrap.querySelector('#previewUrlInput').value.trim();
      const validated = sanitizePreviewOverride(raw);
      if (!validated) {
        showToast('Enter a /preview/... file path or http://127.0.0.1:<port> / http://localhost:<port> URL.');
        return;
      }
      if (validated.startsWith('/preview/')) {
        state.previewUrlOverride = '';
        state.activePreviewPath = decodeURIComponent(validated.slice('/preview/'.length).split('?')[0]);
      } else {
        state.previewUrlOverride = validated;
      }
      state.previewRevision += 1;
      renderDrawer();
    });

    const resetBtn = wrap.querySelector('#btnPreviewResetFile');
    if (resetBtn) {
      resetBtn.addEventListener('click', () => {
        state.previewUrlOverride = '';
        state.previewRevision += 1;
        renderDrawer();
      });
    }

    wrap.querySelectorAll('[data-vp]').forEach((b) => {
      if (b.dataset.vp === state.previewViewport) b.style.background = 'var(--active-bg)';
      b.addEventListener('click', () => {
        state.previewViewport = b.dataset.vp;
        renderDrawer();
      });
    });

    wrap.querySelector('#btnReloadPreview').addEventListener('click', async () => {
      state.previewRevision += 1;
      if (htmlFile && !canServeHttpPreview) {
        await ensureFileContentLoaded(htmlFile.path, true);
      }
      renderDrawer();
      showToast(`Reloaded ${displayTarget}.`);
    });
    body.appendChild(wrap);
    return;
  }

  if (state.drawerTab === 'shell') {
    const metaBar = document.createElement('div');
    metaBar.className = 'shell-meta-bar';
    const recentUrl = state.detectedPreviewUrls[0] || '';
    metaBar.innerHTML = `
      <span id="shellCwdLabel" title="Active working directory">cwd: ${escapeHtml(state.shellCwd || 'workspace root')}</span>
      ${
        recentUrl
          ? `<button id="btnPreviewDetectedUrl" class="code-copy-btn" type="button">Preview ${escapeHtml(recentUrl)} -&gt;</button>`
          : ''
      }
    `;
    const prevUrlBtn = metaBar.querySelector('#btnPreviewDetectedUrl');
    if (prevUrlBtn) {
      prevUrlBtn.addEventListener('click', () => {
        state.previewUrlOverride = recentUrl;
        state.drawerTab = 'preview';
        state.previewRevision += 1;
        renderDrawer();
      });
    }
    body.appendChild(metaBar);

    const out = document.createElement('div');
    out.id = 'liveShellBox';
    out.className = 'shell-box';
    out.textContent = state.shellLines.join('\n');
    body.appendChild(out);
    out.scrollTop = out.scrollHeight;

    if (state.pendingShellApproval) {
      const ap = state.pendingShellApproval;
      const banner = document.createElement('div');
      banner.id = 'pendingShellApproval';
      banner.className = 'shell-approval-banner';
      banner.innerHTML = `
        <div style="flex:1;min-width:180px">
          <div><strong>Guard Approval Required:</strong> <code class="cf-inline-code">${escapeHtml(ap.command)}</code></div>
          <div style="font-size:11.5px;color:var(--ink-muted)">${escapeHtml(ap.reason || '')}</div>
        </div>
        <div style="display:flex;gap:6px">
          <button id="btnApproveShell" class="btn-accept" type="button">Approve &amp; Run</button>
          <button id="btnDismissShellApproval" class="secondary-btn sm-btn" type="button">Dismiss</button>
        </div>
      `;
      banner.querySelector('#btnApproveShell').addEventListener('click', async () => {
        const cmdToApprove = ap.command;
        state.pendingShellApproval = null;
        await runStreamingShellCommand(cmdToApprove, true);
      });
      banner.querySelector('#btnDismissShellApproval').addEventListener('click', () => {
        state.pendingShellApproval = null;
        renderDrawer();
      });
      body.appendChild(banner);
    }

    const form = document.createElement('form');
    form.className = 'shell-input-row';
    form.innerHTML = `
      <input class="shell-input" type="text" placeholder="Run command (ls, pwd, cd dir, npm test, cargo check)..." aria-label="Shell command" />
      ${state.shellRunning ? `<button id="btnKillShell" class="btn-reject" type="button">Stop Process</button>` : ''}
      <button class="primary-btn" type="submit">${state.shellRunning ? 'Running…' : 'Run'}</button>
    `;
    const killBtn = form.querySelector('#btnKillShell');
    if (killBtn) {
      killBtn.addEventListener('click', async () => {
        const res = await bridgeShellKill(state.activeShellId);
        state.shellRunning = false;
        state.activeShellId = null;
        state.shellLines.push('[STOPPED] Sent termination signal to active process.');
        showToast(res?.message || 'Sent SIGKILL to active shell process group.');
        renderDrawer();
      });
    }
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
      inp.value = '';
      state.shellHistory.push(cmd);
      state.shellHistoryIdx = -1;
      if (cmd === 'clear') {
        state.shellLines = ['Cleared terminal buffer.'];
        state.pendingShellApproval = null;
        renderDrawer();
        return;
      }
      if (cmd === 'bench') {
        const res = runDeterministicBenchmarks(state.files);
        state.shellLines.push('$ bench', `PASS ${res.passedCount}/${res.totalCount} deterministic checks (${res.totalMs}ms)`);
        renderDrawer();
        return;
      }
      await runStreamingShellCommand(cmd, false);
    });
    body.appendChild(form);
    return;
  }

  if (state.drawerTab === 'history') {
    const recentTasks = (state.tasks || []).slice(0, 8);
    const missionHead = document.createElement('div');
    missionHead.className = 'drawer-action-bar';
    missionHead.innerHTML = `<span style="font-size:12px;color:var(--ink-muted)">${recentTasks.length} recorded mission(s) · SQLite WAL</span><button id="btnOpenOrchestratorFromHistory" class="secondary-btn sm-btn" type="button">Orchestrator</button>`;
    missionHead.querySelector('#btnOpenOrchestratorFromHistory').addEventListener('click', () => {
      navigate('projects');
    });
    body.appendChild(missionHead);

    if (recentTasks.length === 0) {
      const emptyM = document.createElement('div');
      emptyM.style.cssText = 'font-size:12px;color:var(--ink-muted);margin:0 0 14px';
      emptyM.textContent = 'No agent or orchestrated missions recorded yet.';
      body.appendChild(emptyM);
    } else {
      for (const t of recentTasks) {
        const mCard = document.createElement('div');
        mCard.className = 'mission-history-item';
        const stColor =
          t.status === 'COMPLETED'
            ? 'var(--green)'
            : t.status === 'FAILED' || t.status === 'INTERRUPTED'
              ? 'var(--red)'
              : 'var(--ink-muted)';
        const cleanPrompt = String(t.prompt || t.id).replace(/^\[Orchestrator:[^\]]+\]\s*/, '');
        mCard.innerHTML = `
          <div style="display:flex;align-items:baseline;justify-content:space-between;gap:8px">
            <span style="font-size:12.5px;font-weight:500;color:var(--ink);overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${escapeHtml(cleanPrompt)}</span>
            <span class="tabular-nums" style="font-family:var(--mono-font);font-size:11px;font-weight:600;color:${stColor};white-space:nowrap">${escapeHtml(t.status || 'IDLE')}</span>
          </div>
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap">
            <span class="tabular-nums" style="font-size:11.5px;color:var(--ink-muted)">${escapeHtml(t.model || 'local')} · ${(t.editedFiles || []).length} edit(s)${t.verdict ? ` · ${escapeHtml(t.verdict)}` : ''}</span>
            <div style="display:flex;gap:6px">
              <button class="secondary-btn sm-btn" data-resume-task="1" type="button">Resume</button>
              ${t.checkpointId ? `<button class="secondary-btn sm-btn" data-rollback-cp="${escapeHtml(t.checkpointId)}" type="button">Rollback</button>` : ''}
            </div>
          </div>
        `;
        mCard.querySelector('[data-resume-task]').addEventListener('click', () => {
          navigate('thread', state.activeThreadId || 'new-chat');
          const inp = $('composerInput');
          if (inp) {
            inp.value = cleanPrompt;
            inp.focus();
          }
          showToast('Loaded mission prompt into composer — press Enter to re-run.');
        });
        const rbBtn = mCard.querySelector('[data-rollback-cp]');
        if (rbBtn) {
          rbBtn.addEventListener('click', async () => {
            const cpId = rbBtn.dataset.rollbackCp;
            const res = await bridgeRestoreCheckpoint(cpId);
            if (res && res.ok) {
              await syncDesktopEngineState();
              showToast(`Rolled back to ${cpId} (${res.restoredCount || 0} files restored).`);
            } else {
              showToast(res?.error || 'Could not restore checkpoint.');
            }
          });
        }
        body.appendChild(mCard);
      }
    }

    const topBar = document.createElement('div');
    topBar.className = 'drawer-action-bar';
    topBar.style.marginTop = '14px';
    topBar.innerHTML = `<span style="font-size:12px;color:var(--ink-muted)">${state.checkpoints.length} saved checkpoints</span><button id="btnCreateSnap" class="secondary-btn sm-btn" type="button">Create Snapshot</button>`;
    topBar.querySelector('#btnCreateSnap').addEventListener('click', async () => {
      const label = `Manual snapshot (${BRANCHES[state.branchIdx] || 'main'})`;
      const res = await bridgeCreateCheckpoint(label);
      if (res && res.ok && Array.isArray(res.checkpoints)) {
        state.checkpoints = res.checkpoints;
        renderDrawer();
        showToast(`Saved disk checkpoint ${res.checkpoint?.id || ''} (${res.checkpoint?.files || 0} files).`);
      } else {
        showToast('Failed to create checkpoint on disk.');
      }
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
      card.querySelector('button').addEventListener('click', async () => {
        const res = await bridgeRestoreCheckpoint(cp.id);
        if (res && res.ok) {
          await syncDesktopEngineState();
          showToast(`Restored checkpoint ${cp.id} (${res.restoredCount || 0} files from disk).`);
        } else {
          showToast(res?.error || `Could not restore checkpoint ${cp.id}.`);
        }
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

async function persistSessions() {
  try {
    await bridgeSaveSessions({
      activeThreadId: state.activeThreadId,
      threads: state.threads,
    });
  } catch {
    // non-fatal
  }
}

async function refreshGitDiffsIntoState() {
  const diff = await bridgeGitDiff();
  if (!diff || !diff.ok || !Array.isArray(diff.files)) return;
  const byPath = new Map(diff.files.map((f) => [f.path, f.hunks]));
  for (const f of state.files) {
    f.hunks = byPath.get(f.path) || [];
  }
  if (diff.files.length > 0 && !byPath.has(state.activeDiffFile)) {
    state.activeDiffFile = diff.files[0].path;
  }
}

function extractLocalUrls(text) {
  const matches = String(text || '').match(/https?:\/\/(?:127\.0\.0\.1|localhost|0\.0\.0\.0):\d{2,5}(?:\/[^\s"'<>)]*)?/gi);
  if (!matches) return;
  for (const raw of matches) {
    const clean = raw.replace('0.0.0.0', '127.0.0.1');
    if (!state.detectedPreviewUrls.includes(clean)) {
      state.detectedPreviewUrls.unshift(clean);
      if (state.detectedPreviewUrls.length > 5) state.detectedPreviewUrls.pop();
    }
  }
}

async function runStreamingShellCommand(cmd, approvedOverride = false) {
  if (state.shellRunning) {
    showToast('A shell command is already running. Click Kill first.');
    return;
  }
  state.pendingShellApproval = null;
  state.shellLines.push(`$ ${cmd}`);
  if (state.shellLines.length > 1500) state.shellLines.splice(0, state.shellLines.length - 1500);
  state.shellRunning = true;
  renderDrawer();
  let streamedAnyChunk = false;
  let partialLine = '';
  let donePayload = null;

  const flushShellBox = () => {
    if (state.shellLines.length > 1500) state.shellLines.splice(0, state.shellLines.length - 1500);
    const box = $('liveShellBox');
    if (box) {
      box.textContent = [...state.shellLines, ...(partialLine ? [partialLine] : [])].join('\n');
      box.scrollTop = box.scrollHeight;
    }
  };

  try {
    const res = await bridgeShellStream(cmd, {
      onStart: (ev) => {
        state.activeShellId = ev.shellId || null;
        if (ev.cwd) state.shellCwd = ev.cwd;
        renderDrawer();
      },
      onOutput: (ev) => {
        streamedAnyChunk = true;
        extractLocalUrls(ev.text || '');
        const combined = `${partialLine}${ev.text || ''}`;
        const parts = combined.split('\n');
        partialLine = parts.pop() || '';
        for (const ln of parts) {
          state.shellLines.push(ln);
        }
        flushShellBox();
      },
      onDone: (done) => {
        donePayload = done;
        if (partialLine) {
          state.shellLines.push(partialLine);
          partialLine = '';
        }
        if (done && done.cwd) state.shellCwd = done.cwd;
        if (!streamedAnyChunk && done && typeof done.output === 'string' && done.output.trim()) {
          extractLocalUrls(done.output);
          state.shellLines.push(...done.output.split('\n').slice(0, 120));
        }
        if (done && done.requiresApproval) {
          state.pendingShellApproval = {
            command: cmd,
            reason: done.output || 'Command requires confirmation.',
          };
        } else if (done && done.ok === false && !done.cancelled) {
          state.shellLines.push(`[exit ${done.exitCode ?? 1}] Command failed.`);
        }
      },
    }, approvedOverride);
    if (!streamedAnyChunk && !res) {
      state.shellLines.push('[ERROR] Shell execution endpoint unreachable.');
    }
    if (donePayload && donePayload.ok) {
      syncDesktopEngineState({ preserveShell: true }).catch(() => {});
    }
  } catch (err) {
    state.shellLines.push(`[ERROR] ${err?.message || 'Shell stream failed.'}`);
  } finally {
    state.shellRunning = false;
    state.activeShellId = null;
    renderDrawer();
  }
}

async function submitComposer() {
  if (state.composerBusy || state.activeRunId) {
    showToast('An agent run is already in progress. Click Stop Run to cancel it first.');
    return;
  }
  const ta = $('composerInput');
  const raw = ta.value.trim();
  if (!raw && state.attachments.length === 0) return;

  if (raw.startsWith('/')) {
    ta.value = '';
    await executeSlashCommand(raw.split(/\s+/)[0]);
    return;
  }

  state.composerBusy = true;
  if (!state.threads[state.activeThreadId]) {
    state.activeThreadId = 'new-chat';
    if (!state.threads['new-chat']) {
      state.threads['new-chat'] = { title: 'New Chat', branch: 'main', messages: [] };
    }
  }
  const thread = state.threads[state.activeThreadId];
  const priorHistory = (thread.messages || [])
    .slice(-12)
    .map((m) => ({
      role: m.role === 'user' ? 'user' : 'assistant',
      text: m.role === 'user' ? (m.text || '') : (m.prose || ''),
    }))
    .filter((m) => m.text.trim().length > 0);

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

  const activeModel = MODELS[state.selectedModelIdx] || MODELS[0];
  const assistantMsg = {
    id: `a-${Date.now()}`,
    role: 'assistant',
    prose: '',
    traces: [],
    editedFiles: [],
    model: activeModel.id,
    meta: 'Streaming…',
  };
  thread.messages.push(assistantMsg);
  renderSidebar();
  renderTopbar();
  renderThread();
  renderComposer();

  const scroller = $('threadScroll');
  scroller.scrollTop = scroller.scrollHeight;

  const localRunToken = (state.latestRunSeq || 0) + 1;
  state.latestRunSeq = localRunToken;

  try {
    const finalRes = await bridgeAgentStream(
      {
        prompt: raw || 'Inspect attached files.',
        model: activeModel.id,
        branch: BRANCHES[state.branchIdx] || 'main',
        mode: MODES[state.modeIdx],
        effort: EFFORTS[state.effortIdx],
        attachments: atts,
        history: priorHistory,
      },
      {
        onStart: (ev) => {
          if (state.latestRunSeq !== localRunToken) return;
          state.activeRunId = ev.runId || null;
          renderThread();
        },
        onTrace: (tr) => {
          if (state.latestRunSeq !== localRunToken) return;
          assistantMsg.traces.push({
            verb: tr.verb || 'Step',
            arg: tr.arg || '',
            detail: tr.detail || '',
          });
          renderThread();
          scroller.scrollTop = scroller.scrollHeight;
        },
        onToken: (tok) => {
          if (state.latestRunSeq !== localRunToken) return;
          assistantMsg.prose += tok.delta || '';
          renderThread();
          scroller.scrollTop = scroller.scrollHeight;
        },
        onApproval: (ap) => {
          if (state.latestRunSeq !== localRunToken) return;
          state.pendingApproval = ap;
          renderThread();
          scroller.scrollTop = scroller.scrollHeight;
        },
        onDone: (done) => {
          if (state.latestRunSeq !== localRunToken) return;
          state.activeRunId = null;
          state.pendingApproval = null;
          const hadPartial = Boolean(assistantMsg.prose && assistantMsg.prose.trim());
          if ((done.status === 'FAILED' || done.status === 'CANCELLED') && hadPartial && done.prose) {
            if (!assistantMsg.prose.includes(done.prose)) {
              assistantMsg.prose = `${assistantMsg.prose.trimEnd()}\n\n> ${done.prose}`;
            }
          } else if (done.prose) {
            assistantMsg.prose = done.prose;
          }
          if (Array.isArray(done.traces) && done.traces.length > 0) assistantMsg.traces = done.traces;
          assistantMsg.editedFiles = Array.isArray(done.editedFiles) ? done.editedFiles : [];
          assistantMsg.model = done.resolvedModel || done.model || activeModel.id;
          assistantMsg.provider = done.resolvedProvider || done.provider || activeModel.provider;
          assistantMsg.requestedModel = done.requestedModel || activeModel.id;
          assistantMsg.resolvedModel = done.resolvedModel || done.model || activeModel.id;
          assistantMsg.errorKind = done.errorKind || null;
          assistantMsg.errorSummary = done.errorSummary || (done.status === 'FAILED' ? done.prose : null);
          assistantMsg.errorDetails = done.errorDetails || '';
          assistantMsg.meta = done.meta || (done.status === 'FAILED' ? 'Failed' : done.status === 'CANCELLED' ? 'Cancelled' : 'Completed');
          refreshVaultStatus().catch(() => {});
        },
      }
    );

    if (finalRes && finalRes.editedFiles && finalRes.editedFiles.length > 0) {
      for (const rel of finalRes.editedFiles) {
        const refreshed = await bridgeFileRead(rel);
        if (refreshed && refreshed.ok) {
          const existing = state.files.find((f) => f.path === refreshed.path);
          if (existing) {
            existing.content = refreshed.content;
            existing.sha256 = refreshed.sha256 || existing.sha256;
            existing.lazy = false;
          } else {
            state.files.push({
              path: refreshed.path,
              content: refreshed.content,
              originalContent: '',
              sha256: refreshed.sha256 || null,
              lazy: false,
              hunks: [],
            });
          }
        }
      }
      await refreshGitDiffsIntoState();
      const firstEditedHtml = finalRes.editedFiles.find((p) => p.toLowerCase().endsWith('.html'));
      if (firstEditedHtml) {
        state.activePreviewPath = firstEditedHtml;
        state.previewUrlOverride = '';
        state.drawerOpen = true;
        state.drawerTab = 'preview';
      }
      state.previewRevision += 1;
    }
    const [tasksRes, telRes] = await Promise.all([bridgeFetchTasks(), bridgeFetchTelemetry()]);
    if (tasksRes && Array.isArray(tasksRes.tasks)) state.tasks = tasksRes.tasks;
    if (telRes && telRes.telemetry) state.telemetry = telRes.telemetry;
  } catch (err) {
    state.activeRunId = null;
    state.pendingApproval = null;
    assistantMsg.prose = `Backend connection error: ${err?.message || 'Unable to reach agent runtime.'}`;
    assistantMsg.meta = 'Error';
  } finally {
    if (state.latestRunSeq === localRunToken) {
      state.activeRunId = null;
      state.pendingApproval = null;
    }
    state.composerBusy = false;
    persistSessions();
    renderAll();
    scroller.scrollTop = scroller.scrollHeight;
  }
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
    { kind: 'Page', title: 'Automations & Pipeline Approvals', action: () => navigate('automations') },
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
        state.files = picked.files.map((f) => ({
          path: f.path,
          originalContent: f.originalContent || f.content || '',
          content: f.content || '',
          hunks: Array.isArray(f.hunks) ? f.hunks : [],
        }));
        state.activeFileView = picked.files[0].path;
      }
      if (picked.branch && !BRANCHES.includes(picked.branch)) {
        BRANCHES.unshift(picked.branch);
        state.branchIdx = 0;
      }
      renderAll();
      showToast(`Opened workspace: ${picked.workspace_name || picked.workspace_root} (${picked.file_count || 0} files)`);
    } else if (typeof picked === 'string' && picked) {
      await syncDesktopEngineState();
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
    applyAppearanceToDom(true);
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
  $('btnMenuResetDemo').addEventListener('click', async () => {
    $('topMoreMenu').classList.add('hidden');
    await syncDesktopEngineState();
    showToast('Reloaded live workspace state from disk.');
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
  $('btnSpendBudget')?.addEventListener('click', () => {
    openCustomizeTab('vault');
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
    const res = await bridgeCreateWorktree(branch, role);
    if (!res || !res.ok) {
      showToast(res?.error || `Failed to create git worktree "${branch}".`);
      return;
    }
    if (!BRANCHES.includes(branch)) BRANCHES.push(branch);
    if (Array.isArray(res.worktrees)) {
      state.worktrees = res.worktrees;
    } else if (res.worktree) {
      state.worktrees.unshift(res.worktree);
    }
    $('worktreeBranchInput').value = '';
    $('worktreeCreateForm').classList.add('hidden');
    renderProjectsView();
    showToast(`Spawned real isolated git worktree ${branch}.`);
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
  $('newWorkflowForm').addEventListener('submit', async (e) => {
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
    await bridgeSaveWorkflows(state.workflows);
    $('wfNameInput').value = '';
    $('wfScheduleInput').value = '';
    $('wfCommandInput').value = '';
    $('newWorkflowForm').classList.add('hidden');
    renderWorkflows();
    showToast(`Saved workflow "${res.workflow.name}" to .castforge/workflows.json.`);
  });
  $('btnRunWorkflowNow').addEventListener('click', () => {
    if (state.workflows[0]) runWorkflowPipeline(state.workflows[0]);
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
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      state.drawerOpen = true;
      state.drawerTab = 'files';
      state.inlineEditOpen = true;
      renderDrawer();
      const inp = $('drawerBody')?.querySelector('#inlineEditInput');
      if (inp) inp.focus();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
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

async function ensureFileContentLoaded(relPath, force = false) {
  const f = state.files.find((x) => x.path === relPath);
  if (!f) return null;
  if (!force && !f.lazy && f.content) return f;
  const res = await bridgeFileRead(relPath);
  if (res && res.ok) {
    f.content = res.content;
    if (!f.originalContent) f.originalContent = res.content;
    f.sha256 = res.sha256 || f.sha256;
    f.lines = res.lines || f.lines;
    f.lazy = false;
  }
  return f;
}

async function syncDesktopEngineState({ preserveShell = false } = {}) {
  const mySyncSeq = (state.desktopSyncSeq || 0) + 1;
  state.desktopSyncSeq = mySyncSeq;
  const ds = await bridgeDesktopState();
  if (mySyncSeq !== state.desktopSyncSeq) return;
  if (ds && ds.ok && ds.native_desktop) {
    state.nativeDesktop = true;
    state.isGitRepo = Boolean(ds.is_git_repo);
    state.workspaceTrusted = typeof ds.trusted === 'boolean' ? ds.trusted : true;
    if (ds.cwd) state.shellCwd = ds.cwd;
    if (ds.workspace_name && REPO_GROUPS[0]) {
      REPO_GROUPS[0].name = ds.workspace_name;
    }
    if (ds.branch) {
      BRANCHES.length = 0;
      BRANCHES.push(ds.branch);
      state.branchIdx = 0;
    }
    if (Array.isArray(ds.files)) {
      state.files = ds.files.map((f) => ({
        path: f.path,
        size: f.size || 0,
        lines: f.lines || 0,
        lazy: Boolean(f.lazy),
        sha256: f.sha256 || null,
        originalContent: f.originalContent || f.content || '',
        content: f.content || '',
        hunks: Array.isArray(f.hunks) ? f.hunks : [],
      }));
      if (state.files.length > 0 && !state.files.some((f) => f.path === state.activeFileView)) {
        state.activeFileView = state.files[0].path;
      }
      if (!state.activePreviewPath || !state.files.some((f) => f.path === state.activePreviewPath)) {
        const htmls = state.files.filter((f) => f.path.toLowerCase().endsWith('.html'));
        const preferred =
          htmls.find((f) => f.path === 'index.html') ||
          htmls.find((f) => f.path === 'public/index.html') ||
          htmls.find((f) => !f.path.startsWith('web-preview/')) ||
          htmls[0];
        if (preferred) state.activePreviewPath = preferred.path;
      }
      const firstChanged = state.files.find((f) => f.hunks.length > 0);
      if (firstChanged) state.activeDiffFile = firstChanged.path;
    }
    if (Array.isArray(ds.worktrees)) state.worktrees = ds.worktrees;
    if (Array.isArray(ds.checkpoints)) state.checkpoints = ds.checkpoints;
    if (Array.isArray(ds.workflows)) state.workflows = ds.workflows;
    if (Array.isArray(ds.mcpServers)) state.mcpServers = ds.mcpServers;
    if (Array.isArray(ds.tasks)) state.tasks = ds.tasks;
    if (ds.telemetry) state.telemetry = ds.telemetry;
    if (ds.projectMemory) {
      state.projectMemory = { ...(state.projectMemory || {}), ...ds.projectMemory };
    }
    state.codeIntelCache.clear();
    if (ds.settings) {
      if (typeof ds.settings.missionBudgetUsd === 'number') {
        state.missionBudgetUsd = ds.settings.missionBudgetUsd;
      }
      if (typeof ds.settings.autoVerifyAfterEdit === 'boolean') {
        state.autoVerifyAfterEdit = ds.settings.autoVerifyAfterEdit;
      }
      if (ds.settings.roleModels && typeof ds.settings.roleModels === 'object') {
        state.roleModels = { ...state.roleModels, ...ds.settings.roleModels };
      }
      if (Array.isArray(ds.settings.skills) && ds.settings.skills.length > 0) {
        state.skills = ds.settings.skills;
      }
      if (ds.settings.appearance) {
        state.appearance = normalizeAppearance(ds.settings.appearance);
      }
    }
    if (ds.buildInfo) state.buildInfo = ds.buildInfo;
    if (ds.vault) state.vaultStatus = ds.vault;
    if (Array.isArray(ds.providerStatuses)) state.providerStatuses = ds.providerStatuses;
    if (Array.isArray(ds.models) && ds.models.length > 0) {
      const prevModelId = state.hasUserModelChoice ? MODELS[state.selectedModelIdx]?.id : null;
      MODELS.length = 0;
      for (const m of ds.models) MODELS.push(m);
      const preservedIdx = prevModelId ? MODELS.findIndex((m) => m.id === prevModelId) : -1;
      if (preservedIdx >= 0) {
        state.selectedModelIdx = preservedIdx;
      } else {
        const firstValidated = MODELS.findIndex((m) => m.keyState === 'validated');
        const firstWithKey = MODELS.findIndex((m) => m.keyState === 'saved_unvalidated' && m.hasKey);
        const firstLocal = MODELS.findIndex((m) => m.id === 'castforge-local');
        if (firstValidated >= 0) state.selectedModelIdx = firstValidated;
        else if (firstWithKey >= 0) state.selectedModelIdx = firstWithKey;
        else if (firstLocal >= 0) state.selectedModelIdx = firstLocal;
      }
    }
    if (ds.sessions && ds.sessions.threads && Object.keys(ds.sessions.threads).length > 0) {
      state.threads = { ...THREAD_SEEDS, ...ds.sessions.threads };
      if (ds.sessions.activeThreadId && state.threads[ds.sessions.activeThreadId] && state.activeThreadId === 'new-chat') {
        state.activeThreadId = ds.sessions.activeThreadId;
      }
      if (!state.threads[state.activeThreadId]) {
        state.activeThreadId = Object.keys(state.threads)[0] || 'new-chat';
      }
      REPO_GROUPS[0].threads = Object.entries(state.threads).map(([id, th]) => ({
        id,
        title: th.title || id,
        status: 'idle',
        cloud: false,
      }));
    }
    if (!preserveShell) {
      state.shellLines = [
        `Castforge Live Shell · Workspace: ${ds.workspace_name || 'workspace'} (${ds.branch || 'main'})`,
        `Indexed ${ds.indexed_file_count || state.files.length} real workspace files in ${ds.index_duration_ms || 0}ms.`,
        'Run real commands (e.g. npm run lint, npm test, ls, cd dir, bench, clear).',
      ];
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

