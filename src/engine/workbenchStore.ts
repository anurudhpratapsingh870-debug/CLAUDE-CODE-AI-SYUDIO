import type { ProjectWorkspace } from '../types/platform';
import type {
  InlineDiffComment,
  LifecycleHookRule,
  McpConnector,
  PermissionMode,
  ReasoningEffort,
  RustManifestFile,
  ScheduledAutomation,
  SessionThread,
  WorkbenchCustomizeConfig,
} from '../types/workbench';
import { computeDiffHunks } from './diffHunks';
import { extractSymbols } from './codeIntelligence';

export const DEFAULT_AGENTS_MD = `# AGENTS.md — Repository Engineering Contract

## Build & Verification
- Always run \`npx tsc --noEmit\` after editing TypeScript files.
- Always run \`npm test\` before marking a worktree ready for review.

## Architecture & Safety Rules
- Never expose or read secrets from \`.env\`, \`*.pem\`, or credential files.
- Keep checkout pricing totals clamped to \`>= 0\` cents for all coupon tiers.
- Prefer small, surgical edits inside isolated Git worktrees before merging via \`--no-ff\`.
`;

export const DEFAULT_LIFECYCLE_HOOKS: LifecycleHookRule[] = [
  {
    id: 'hook-block-env',
    event: 'PreToolUse',
    matcher: 'read_file | shell (*.env*, *.pem)',
    command: 'castforge-policy deny-secret-access',
    description: 'Block reading or echoing environment secrets and private keys.',
    enabled: true,
    locked: true,
  },
  {
    id: 'hook-post-tsc',
    event: 'PostToolUse',
    matcher: 'edit_file | write_file (*.ts, *.tsx)',
    command: 'npx tsc --noEmit',
    description: 'Automatically typecheck the repository immediately after file edits.',
    enabled: true,
  },
  {
    id: 'hook-stop-tests',
    event: 'Stop',
    matcher: 'session_complete',
    command: 'npm test',
    description: 'Require unit test suite pass before transitioning thread to Ready for Review.',
    enabled: true,
  },
  {
    id: 'hook-block-force-push',
    event: 'PreToolUse',
    matcher: 'shell (git push --force*, rm -rf /)',
    command: 'castforge-policy require-approval',
    description: 'Intercept destructive shell or git operations for explicit human approval.',
    enabled: true,
  },
];

export const DEFAULT_MCP_CONNECTORS: McpConnector[] = [
  {
    name: 'github',
    command: 'npx',
    args: '-y @modelcontextprotocol/server-github',
    enabled: true,
    tools: [
      { name: 'create_pull_request', description: 'Open PR from verified agent worktree branch' },
      { name: 'get_issue', description: 'Fetch issue context and acceptance criteria' },
      { name: 'search_code', description: 'Search organization repositories via GitHub API' },
    ],
  },
  {
    name: 'postgres',
    command: 'npx',
    args: '-y @modelcontextprotocol/server-postgres',
    enabled: true,
    tools: [
      { name: 'query_readonly', description: 'Execute read-only schema & EXPLAIN queries' },
      { name: 'inspect_tables', description: 'Inspect tables, indexes, and foreign-key constraints' },
    ],
  },
  {
    name: 'playwright',
    command: 'npx',
    args: '-y @playwright/mcp@latest',
    enabled: true,
    tools: [
      { name: 'browser_navigate', description: 'Open local dev server for automated visual QA' },
      { name: 'browser_snapshot', description: 'Capture accessibility DOM tree & console logs' },
    ],
  },
];

export const DEFAULT_CUSTOMIZE_CONFIG: WorkbenchCustomizeConfig = {
  agentsMd: DEFAULT_AGENTS_MD,
  hooks: DEFAULT_LIFECYCLE_HOOKS,
  mcpConnectors: DEFAULT_MCP_CONNECTORS,
};

export const DEFAULT_SCHEDULED_AUTOMATIONS: ScheduledAutomation[] = [
  {
    id: 'auto-dep-audit',
    name: 'Weekly dependency & pricing guard audit',
    cadence: 'Every Monday · 09:00',
    description: 'Verifies coupon caps, negative-total guards, and outdated dependencies in a clean worktree.',
    prompt: 'Audit pricing discount caps and checkout edge cases, verify negative-total protection, and run tests.',
    worktreeIsolation: true,
    enabled: true,
    lastRunAt: 'Yesterday · 09:00',
    lastStatus: 'passed',
  },
  {
    id: 'auto-nightly-qa',
    name: 'Nightly regression & TypeScript check',
    cadence: 'Daily · 02:00',
    description: 'Runs full TypeScript diagnostics and unit suite across active branches and flags regressions.',
    prompt: 'Run TypeScript diagnostics and unit tests across the checkout modules and fix any strict type issues.',
    worktreeIsolation: true,
    enabled: true,
    lastRunAt: 'Today · 02:00',
    lastStatus: 'passed',
  },
  {
    id: 'auto-inventory-race',
    name: 'Inventory oversell concurrency sweep',
    cadence: 'On PR Ready',
    description: 'Inspects reservation locking paths for race conditions and missing boundary assertions.',
    prompt: 'Review inventory reservation logic for oversell edge cases and strengthen test coverage.',
    worktreeIsolation: true,
    enabled: false,
    lastRunAt: '3 days ago',
    lastStatus: 'attention',
  },
];

export function summarizeProjectFileDiffs(project: ProjectWorkspace): Array<{
  path: string;
  added: number;
  removed: number;
}> {
  return project.files
    .filter((f) => f.content !== f.originalContent)
    .map((f) => {
      const hunks = computeDiffHunks(f.originalContent, f.content);
      const added = hunks.reduce((sum, h) => sum + h.addedCount, 0);
      const removed = hunks.reduce((sum, h) => sum + h.removedCount, 0);
      return { path: f.path, added, removed };
    });
}

export function buildSeedSessionThreads(project: ProjectWorkspace): SessionThread[] {
  const edited = summarizeProjectFileDiffs(project);

  return [
    {
      id: 'thread-pricing-coupon',
      title: 'Add TEAM25 coupon tier & negative-total guard',
      projectId: project.id,
      projectSlug: project.slug,
      worktreeBranch: 'wt/pricing-engine',
      status: edited.length > 0 ? 'ready_for_review' : 'completed',
      permissionMode: 'auto',
      modelId: 'gemini-4-hydrogen',
      effort: 'high',
      updatedAt: '12m ago',
      inlineComments: [],
      messages: [
        {
          id: 'msg-seed-1',
          role: 'user',
          content:
            'Add a TEAM25 coupon tier capped at $150 off in checkout pricing and make sure stacked discounts can never push the order total below zero.',
          timestamp: '14:08',
          permissionMode: 'auto',
          effort: 'high',
        },
        {
          id: 'msg-seed-2',
          role: 'assistant',
          content:
            'I added the `TEAM25` coupon rule (`25%` off capped at `15000` cents) inside `src/pricing.ts` and verified that `calculateOrderTotals` clamps the final payable total to `>= 0` cents. Both `tsc --noEmit` and the 6 checkout unit tests pass cleanly in worktree `wt/pricing-engine`.',
          timestamp: '14:09',
          modelLabel: 'Gemini 4 Hydrogen',
          effort: 'high',
          traceSummary: 'Read 3 files · Applied surgical edit · Ran tsc & 6 unit tests',
          editedFiles: edited.length > 0 ? edited : [{ path: 'src/pricing.ts', added: 1, removed: 0 }],
        },
      ],
    },
    {
      id: 'thread-inventory-guard',
      title: 'Harden warehouse oversell reservation guard',
      projectId: project.id,
      projectSlug: project.slug,
      worktreeBranch: 'wt/inventory-guard',
      status: project.approvals.some((a) => a.status === 'pending')
        ? 'awaiting_approval'
        : 'ready_for_review',
      permissionMode: 'ask',
      modelId: 'claude-sonnet-4',
      effort: 'high',
      updatedAt: '28m ago',
      inlineComments: [],
      messages: [
        {
          id: 'msg-inv-1',
          role: 'user',
          content:
            'Harden the warehouse reservation guard so concurrent checkouts cannot oversell stock, and add runtime payload schema validation.',
          timestamp: '13:45',
          permissionMode: 'ask',
          effort: 'high',
        },
        {
          id: 'msg-inv-2',
          role: 'assistant',
          content:
            'I traced the stock reservation check in `src/inventory.ts` and `src/checkout.tsx`. Adding strict schema validation requires installing `zod` inside `wt/inventory-guard` — paused on your approval gate before modifying dependencies.',
          timestamp: '13:46',
          modelLabel: 'Claude Sonnet 4',
          effort: 'high',
          traceSummary: 'Searched inventory flow · Read 2 files · Paused for package approval',
        },
      ],
    },
    {
      id: 'thread-qa-checkout',
      title: 'Write edge-case tests for coupon & tax rounding',
      projectId: project.id,
      projectSlug: project.slug,
      worktreeBranch: 'wt/qa-verify',
      status: 'completed',
      permissionMode: 'auto',
      modelId: 'gpt-5-codex',
      effort: 'medium',
      updatedAt: '2h ago',
      inlineComments: [],
      messages: [
        {
          id: 'msg-qa-1',
          role: 'user',
          content:
            'Verify rounding boundaries for tax calculations and zero-dollar orders in src/checkout.test.ts.',
          timestamp: '12:10',
          permissionMode: 'auto',
          effort: 'medium',
        },
        {
          id: 'msg-qa-2',
          role: 'assistant',
          content:
            'Verified all integer-cent tax rounding cases and zero-subtotal guard clauses in `src/checkout.test.ts`. All 6 assertions passed with zero TypeScript diagnostics.',
          timestamp: '12:11',
          modelLabel: 'GPT-5 Codex',
          effort: 'medium',
          traceSummary: 'Read src/checkout.test.ts · Ran 6 unit tests (6/6 passing)',
        },
      ],
    },
  ];
}

export function createNewSessionThread(input: {
  prompt: string;
  project: ProjectWorkspace;
  modelId: string;
  permissionMode: PermissionMode;
  effort: ReasoningEffort;
  worktreeBranch?: string;
}): SessionThread {
  const cleanTitle =
    input.prompt.trim().length > 56
      ? `${input.prompt.trim().slice(0, 56)}…`
      : input.prompt.trim();
  const slugSuffix = input.prompt
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')
    .slice(0, 20) || 'task';

  return {
    id: `thread-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    title: cleanTitle,
    projectId: input.project.id,
    projectSlug: input.project.slug,
    worktreeBranch: input.worktreeBranch ?? `wt/${slugSuffix}`,
    status: 'running',
    permissionMode: input.permissionMode,
    modelId: input.modelId,
    effort: input.effort,
    updatedAt: 'Just now',
    inlineComments: [],
    messages: [
      {
        id: `msg-u-${Date.now()}`,
        role: 'user',
        content: input.prompt.trim(),
        timestamp: new Date().toLocaleTimeString('en-US', {
          hour12: false,
          hour: '2-digit',
          minute: '2-digit',
        }),
        permissionMode: input.permissionMode,
        effort: input.effort,
      },
    ],
  };
}

/**
 * Compiles unresolved inline diff review comments into a precise, line-anchored
 * follow-up prompt so the autonomous agent addresses every code-review note directly.
 */
export function compileInlineCommentsToPrompt(comments: InlineDiffComment[]): string {
  const unresolved = comments.filter((c) => !c.resolved);
  if (unresolved.length === 0) return '';

  const bullets = unresolved.map(
    (c, idx) =>
      `${idx + 1}. ${c.filePath} (line ${c.lineNumber}): ${c.body.trim()}${
        c.lineSnippet.trim() ? ` [context: \`${c.lineSnippet.trim().slice(0, 80)}\`]` : ''
      }`
  );

  return `Apply the following inline code review comments carefully, then run TypeScript checks and unit tests to verify:\n${bullets.join('\n')}`;
}

export interface GlobalSearchHit {
  id: string;
  kind: 'thread' | 'file' | 'rust_module';
  title: string;
  subtitle: string;
  score: number;
  targetId: string;
}

/**
 * Fast lexical BM25-style ranking across active threads, workspace source files + symbols,
 * and the 29-file Pure Rust v3 native crate.
 */
export function rankWorkbenchSearch(
  query: string,
  threads: SessionThread[],
  project: ProjectWorkspace,
  rustFiles: RustManifestFile[]
): GlobalSearchHit[] {
  const q = query.trim().toLowerCase();
  const terms = q.split(/[^a-z0-9_]+/).filter((t) => t.length >= 2);

  if (terms.length === 0) {
    return [
      ...threads.slice(0, 4).map((t) => ({
        id: `hit-thread-${t.id}`,
        kind: 'thread' as const,
        title: t.title,
        subtitle: `${t.projectSlug} · ${t.worktreeBranch} · ${t.updatedAt}`,
        score: 10,
        targetId: t.id,
      })),
      ...project.files.slice(0, 5).map((f) => ({
        id: `hit-file-${f.path}`,
        kind: 'file' as const,
        title: f.path,
        subtitle: `${f.content.split('\n').length} lines · Workspace`,
        score: 5,
        targetId: f.path,
      })),
    ];
  }

  const hits: GlobalSearchHit[] = [];

  for (const t of threads) {
    const hay = `${t.title} ${t.worktreeBranch} ${t.messages.map((m) => m.content).join(' ')}`.toLowerCase();
    let score = 0;
    for (const term of terms) {
      if (t.title.toLowerCase().includes(term)) score += 7;
      if (hay.includes(term)) score += 3;
    }
    if (score > 0) {
      hits.push({
        id: `hit-thread-${t.id}`,
        kind: 'thread',
        title: t.title,
        subtitle: `${t.projectSlug} · ${t.worktreeBranch} · ${t.status.replace(/_/g, ' ')}`,
        score,
        targetId: t.id,
      });
    }
  }

  for (const f of project.files) {
    const pathLow = f.path.toLowerCase();
    const bodyLow = f.content.toLowerCase();
    const symbols = extractSymbols(f.path, f.content);
    let score = 0;
    for (const term of terms) {
      if (pathLow.includes(term)) score += 6.5;
      const count = bodyLow.split(term).length - 1;
      if (count > 0) score += Math.min(8, Math.log1p(count) * 2.4);
      if (symbols.some((s) => s.name.toLowerCase().includes(term))) score += 4;
    }
    if (score > 0) {
      hits.push({
        id: `hit-file-${f.path}`,
        kind: 'file',
        title: f.path,
        subtitle:
          symbols.length > 0
            ? symbols
                .slice(0, 3)
                .map((s) => `${s.kind} ${s.name}`)
                .join(' · ')
            : `${f.content.split('\n').length} lines · Workspace`,
        score,
        targetId: f.path,
      });
    }
  }

  for (const rf of rustFiles) {
    const pathLow = rf.path.toLowerCase();
    const bodyLow = rf.content.toLowerCase();
    let score = 0;
    for (const term of terms) {
      if (pathLow.includes(term)) score += 6;
      const count = bodyLow.split(term).length - 1;
      if (count > 0) score += Math.min(7, Math.log1p(count) * 2.1);
    }
    if (score > 0) {
      hits.push({
        id: `hit-rust-${rf.path}`,
        kind: 'rust_module',
        title: rf.path,
        subtitle: `${rf.category} · ${rf.lines} lines · Pure Rust v3`,
        score,
        targetId: rf.path,
      });
    }
  }

  return hits.sort((a, b) => b.score - a.score).slice(0, 24);
}
