import { useEffect, useMemo, useState } from 'react';
import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Code2,
  Copy,
  Cpu,
  Database,
  Download,
  FileCode2,
  GitBranch,
  GitCompareArrows,
  History,
  Loader2,
  Play,
  Plug,
  RefreshCw,
  RotateCcw,
  Search,
  Shield,
  ShieldAlert,
  Square,
  Terminal,
  Wrench,
} from 'lucide-react';
import type {
  AgentTraceStep,
  AuditEvent,
  CheckpointRecord,
  DiagnosticItem,
  ModelProfile,
  ProjectWorkspace,
  ProviderReadiness,
  TerminalEntry,
  TestCaseResult,
} from '../types/platform';
import {
  acceptDiffHunk,
  computeDiffHunks,
  rejectDiffHunk,
} from '../engine/diffHunks';
import { extractSymbols } from '../engine/codeIntelligence';

type V3NavView =
  | 'swarm'
  | 'patch_review'
  | 'terminal'
  | 'repo_index'
  | 'mcp'
  | 'worktrees'
  | 'checkpoints'
  | 'models'
  | 'audit'
  | 'rust_source';

interface RustManifestFile {
  path: string;
  label: string;
  category: string;
  bytes: number;
  lines: number;
  content: string;
}

interface RustManifestPayload {
  crateName: string;
  targetTriple: string;
  moduleCount: number;
  totalLines: number;
  files: RustManifestFile[];
}

interface McpServerEntry {
  name: string;
  command: string;
  args: string;
  enabled: boolean;
  tools: Array<{ name: string; description: string }>;
}

const DEFAULT_MCP_SERVERS: McpServerEntry[] = [
  {
    name: 'github',
    command: 'npx',
    args: '-y @modelcontextprotocol/server-github',
    enabled: true,
    tools: [
      { name: 'create_pull_request', description: 'Open PR from verified agent worktree branch' },
      { name: 'get_issue', description: 'Read GitHub issue context and acceptance criteria' },
      { name: 'search_code', description: 'Search organization repositories via GitHub API' },
    ],
  },
  {
    name: 'postgres',
    command: 'npx',
    args: '-y @modelcontextprotocol/server-postgres',
    enabled: true,
    tools: [
      { name: 'query_readonly', description: 'Run read-only schema & EXPLAIN queries' },
      { name: 'inspect_tables', description: 'List database tables, indexes, and constraints' },
    ],
  },
  {
    name: 'playwright',
    command: 'npx',
    args: '-y @playwright/mcp@latest',
    enabled: true,
    tools: [
      { name: 'browser_navigate', description: 'Open running dev server URL for QA' },
      { name: 'browser_snapshot', description: 'Capture accessibility DOM tree & console errors' },
    ],
  },
];

interface MissionControlPreviewProps {
  project: ProjectWorkspace;
  models: ModelProfile[];
  providerReadiness: ProviderReadiness;
  diagnostics: DiagnosticItem[];
  testResults: TestCaseResult[];
  terminalEntries: TerminalEntry[];
  activeTerminalProcessId: string | null;
  agentTraceSteps: AgentTraceStep[];
  checkpoints: CheckpointRecord[];
  auditEvents: AuditEvent[];
  isRunningMission: boolean;
  missionError: string | null;
  onRunAutonomousMission: (
    prompt: string,
    enableWebSearch: boolean,
    planFirst?: boolean
  ) => void;
  onApproveRequest: (approvalId: string) => void;
  onRejectRequest: (approvalId: string) => void;
  onMergeWorktree: (branch: string) => void;
  onRunTerminalCommand: (command: string) => void;
  onStopTerminalProcess: () => void;
  onRunAllTests: () => void;
  onApplyHunkDecision: (
    filePath: string,
    nextOriginal: string,
    nextContent: string,
    label: string
  ) => void;
  onAcceptFileAll: (filePath: string) => void;
  onRevertFile: (path: string) => void;
  onCreateCheckpoint: (label?: string) => void;
  onRestoreCheckpoint: (checkpointId: string) => void;
  onImportGitRepo: (repoUrl: string) => Promise<{ ok: boolean; error?: string }>;
  onSwitchToFullIde: () => void;
}

export function MissionControlPreview({
  project,
  models,
  providerReadiness,
  diagnostics,
  testResults,
  terminalEntries,
  activeTerminalProcessId,
  agentTraceSteps,
  checkpoints,
  auditEvents,
  isRunningMission,
  missionError,
  onRunAutonomousMission,
  onApproveRequest,
  onRejectRequest,
  onMergeWorktree,
  onRunTerminalCommand,
  onStopTerminalProcess,
  onRunAllTests,
  onApplyHunkDecision,
  onAcceptFileAll,
  onRevertFile,
  onCreateCheckpoint,
  onRestoreCheckpoint,
  onImportGitRepo,
  onSwitchToFullIde,
}: MissionControlPreviewProps) {
  const [activeView, setActiveView] = useState<V3NavView>('swarm');
  const [missionPrompt, setMissionPrompt] = useState('');
  const [selectedModelId, setSelectedModelId] = useState(models[0]?.id ?? 'gemini-4-hydrogen');
  const [parallelSwarm, setParallelSwarm] = useState(true);
  const [planFirst, setPlanFirst] = useState(false);
  const [webGrounding, setWebGrounding] = useState(true);
  const [expandedTraces, setExpandedTraces] = useState<Record<string, boolean>>({});

  // Patch Review state
  const modifiedFiles = useMemo(
    () => project.files.filter((f) => f.content !== f.originalContent),
    [project.files]
  );
  const [selectedDiffPath, setSelectedDiffPath] = useState<string>(
    modifiedFiles[0]?.path ?? project.files[0]?.path ?? ''
  );
  const [selectedHunkIdx, setSelectedHunkIdx] = useState(0);

  // Terminal state
  const [cmdInput, setCmdInput] = useState('');
  const [cmdHistory, setCmdHistory] = useState<string[]>([]);
  const [historyCursor, setHistoryCursor] = useState<number | null>(null);

  // Repo Index BM25 query state
  const [bm25Query, setBm25Query] = useState('');

  // MCP servers state
  const [mcpServers, setMcpServers] = useState<McpServerEntry[]>(DEFAULT_MCP_SERVERS);
  const [newMcpName, setNewMcpName] = useState('');
  const [newMcpCmd, setNewMcpCmd] = useState('npx');
  const [newMcpArgs, setNewMcpArgs] = useState('-y @modelcontextprotocol/server-filesystem .');

  // Checkpoints input
  const [cpLabel, setCpLabel] = useState('');

  // Clone repo modal
  const [cloneOpen, setCloneOpen] = useState(false);
  const [cloneUrl, setCloneUrl] = useState('');
  const [cloneBusy, setCloneBusy] = useState(false);
  const [cloneErr, setCloneErr] = useState<string | null>(null);

  // Pure Rust Manifest
  const [rustManifest, setRustManifest] = useState<RustManifestPayload | null>(null);
  const [selectedRustPath, setSelectedRustPath] = useState(
    'castforge-native/src/engine/autonomous_agent.rs'
  );
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  useEffect(() => {
    fetch('/api/rust-native/manifest')
      .then((r) => (r.ok ? r.json() : null))
      .then((data: RustManifestPayload | null) => {
        if (data && Array.isArray(data.files)) {
          setRustManifest(data);
        }
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (modifiedFiles.length > 0 && !modifiedFiles.some((f) => f.path === selectedDiffPath)) {
      setSelectedDiffPath(modifiedFiles[0].path);
      setSelectedHunkIdx(0);
    }
  }, [modifiedFiles, selectedDiffPath]);

  const activeDiffFile =
    modifiedFiles.find((f) => f.path === selectedDiffPath) ?? modifiedFiles[0] ?? null;
  const activeHunks = useMemo(
    () =>
      activeDiffFile
        ? computeDiffHunks(activeDiffFile.originalContent, activeDiffFile.content)
        : [],
    [activeDiffFile]
  );

  // Live BM25 + symbol ranking across workspace files AND pure Rust crate files
  const bm25Results = useMemo(() => {
    const q = bm25Query.trim().toLowerCase();
    const terms = q.split(/[^a-z0-9_]+/).filter((t) => t.length >= 2);

    const corpus = [
      ...project.files.map((f) => ({
        path: f.path,
        source: 'Workspace',
        lines: f.content.split('\n').length,
        content: f.content,
        symbols: extractSymbols(f.path, f.content).map((s) => `${s.kind} ${s.name}:${s.line}`),
      })),
      ...(rustManifest?.files ?? []).map((rf) => ({
        path: rf.path,
        source: 'Pure Rust v3 Crate',
        lines: rf.lines,
        content: rf.content,
        symbols: [rf.category],
      })),
    ];

    if (terms.length === 0) {
      return corpus.map((c) => ({ ...c, score: 0 })).slice(0, 40);
    }

    return corpus
      .map((item) => {
        const pathLow = item.path.toLowerCase();
        const bodyLow = item.content.toLowerCase();
        let score = 0;
        for (const t of terms) {
          if (pathLow.includes(t)) score += 6.5;
          const matches = bodyLow.split(t).length - 1;
          if (matches > 0) score += Math.min(8, Math.log1p(matches) * 2.4);
          if (item.symbols.some((s) => s.toLowerCase().includes(t))) score += 3.5;
        }
        return { ...item, score };
      })
      .filter((r) => r.score > 0)
      .sort((a, b) => b.score - a.score)
      .slice(0, 30);
  }, [bm25Query, project.files, rustManifest]);

  const pendingApprovals = project.approvals.filter((a) => a.status === 'pending');
  const errorCount = diagnostics.filter((d) => d.severity === 'error').length;
  const passedTests = testResults.filter((t) => t.status === 'passed').length;
  const totalMcpTools = mcpServers
    .filter((s) => s.enabled)
    .reduce((acc, s) => acc + s.tools.length, 0);

  const copyText = (key: string, text: string) => {
    navigator.clipboard?.writeText(text).catch(() => {});
    setCopiedKey(key);
    window.setTimeout(() => setCopiedKey(null), 1600);
  };

  const submitMission = (e?: React.FormEvent) => {
    e?.preventDefault();
    const trimmed = missionPrompt.trim();
    if (trimmed.length < 4 || isRunningMission) return;
    setMissionPrompt('');
    onRunAutonomousMission(trimmed, webGrounding, planFirst);
  };

  const submitTerminal = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = cmdInput.trim();
    if (!trimmed) return;
    setCmdHistory((prev) => (prev[prev.length - 1] === trimmed ? prev : [...prev, trimmed]));
    setHistoryCursor(null);
    setCmdInput('');
    onRunTerminalCommand(trimmed);
  };

  const navItems: Array<{
    id: V3NavView;
    label: string;
    badge?: string;
    icon: typeof Cpu;
  }> = [
    { id: 'swarm', label: 'Mission Swarm', icon: Cpu },
    {
      id: 'patch_review',
      label: 'Patch Review',
      badge: modifiedFiles.length > 0 ? String(modifiedFiles.length) : undefined,
      icon: GitCompareArrows,
    },
    { id: 'terminal', label: 'ConPTY Terminal', icon: Terminal },
    {
      id: 'repo_index',
      label: 'Repo Index (BM25)',
      badge: String(project.files.length + (rustManifest?.moduleCount ?? 0)),
      icon: Database,
    },
    { id: 'mcp', label: 'MCP Tools', badge: String(totalMcpTools), icon: Plug },
    {
      id: 'worktrees',
      label: 'Worktrees',
      badge: String(project.worktrees.length),
      icon: GitBranch,
    },
    {
      id: 'checkpoints',
      label: 'Checkpoints',
      badge: String(checkpoints.length),
      icon: History,
    },
    { id: 'models', label: 'Models & Vault', icon: Wrench },
    {
      id: 'audit',
      label: 'Security Audit',
      badge: String(auditEvents.length),
      icon: Shield,
    },
    {
      id: 'rust_source',
      label: 'Pure Rust v3 Crate',
      badge: rustManifest ? String(rustManifest.moduleCount) : '29',
      icon: FileCode2,
    },
  ];

  const selectedRustFile =
    rustManifest?.files.find((f) => f.path === selectedRustPath) ?? rustManifest?.files[0];

  return (
    <div
      data-testid="castforge-v3-mission-control"
      className="h-screen w-screen overflow-hidden bg-[#0B0E14] text-[#E6E9EF] flex flex-col select-none"
    >
      {/* Top Frameless Windows 11 Titlebar */}
      <header className="h-11 px-3.5 border-b border-[#1E2533] bg-[#090C12] flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-3 min-w-0">
          <div className="flex items-center gap-2 shrink-0">
            <span className="w-2.5 h-2.5 rounded-sm bg-[#3B82F6]" aria-hidden="true" />
            <span className="font-display font-semibold text-[13.5px] tracking-tight text-white">
              CASTFORGE v3
            </span>
          </div>
          <span className="hidden lg:inline text-[11.5px] text-[#7E8A9E] truncate">
            Pure Rust Autonomous Agent Engine · Claude Code &amp; Codex Upgrade
          </span>
          <span className="text-[#273042]">|</span>
          <span className="font-mono text-[12px] text-[#C8CFD9] truncate">
            {project.slug} <span className="text-[#60A5FA]">· {project.defaultBranch}</span>
          </span>
          <button
            type="button"
            onClick={() => {
              setCloneOpen(true);
              setCloneErr(null);
            }}
            className="hidden md:inline-flex items-center gap-1 px-2 py-1 text-[11.5px] bg-[#141A26] hover:bg-[#1C2436] border border-[#252E40] rounded text-[#C8CFD9]"
          >
            <GitBranch className="w-3 h-3 text-[#60A5FA]" aria-hidden="true" />
            Clone HTTPS
          </button>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <button
            type="button"
            data-testid="switch-to-full-ide-btn"
            onClick={onSwitchToFullIde}
            className="inline-flex items-center gap-1.5 px-2.5 py-1 text-[11.5px] font-medium text-[#C8CFD9] bg-[#141A26] hover:bg-[#1C2436] border border-[#252E40] rounded"
          >
            <Code2 className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
            Code IDE
          </button>
          <a
            href="/api/rust-native/download.zip"
            download="Castforge-v3-PureRust-Desktop-CLI.zip"
            data-testid="header-download-rust-zip"
            className="inline-flex items-center gap-1.5 px-3 py-1 text-[11.5px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded"
          >
            <Download className="w-3.5 h-3.5" aria-hidden="true" />
            Download Pure Rust v3 (.zip)
          </a>
        </div>
      </header>

      {/* Main Split Shell: Left Navigation Rail + Active Mission Control Workspace */}
      <div className="flex-1 min-h-0 flex">
        {/* Left Navigation Rail (Exact 1-to-1 Match with castforge-native/src/ui/ide_app.rs) */}
        <aside className="w-[210px] border-r border-[#1E2533] bg-[#0D1118] flex flex-col justify-between p-2.5 shrink-0">
          <nav aria-label="Castforge v3 Mission Control" className="space-y-1 overflow-y-auto">
            {navItems.map((item) => {
              const Icon = item.icon;
              const active = activeView === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  data-testid={`v3-nav-${item.id}`}
                  onClick={() => setActiveView(item.id)}
                  className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded text-[12.5px] transition-colors ${
                    active
                      ? 'bg-[#1D2D4C] text-white font-medium'
                      : 'text-[#9AA6B8] hover:bg-[#141A26] hover:text-white'
                  }`}
                >
                  <span className="flex items-center gap-2 min-w-0">
                    <Icon
                      className={`w-3.5 h-3.5 shrink-0 ${
                        active ? 'text-[#60A5FA]' : 'text-[#6B778C]'
                      }`}
                      aria-hidden="true"
                    />
                    <span className="truncate">{item.label}</span>
                  </span>
                  {item.badge && (
                    <span className="font-mono text-[10.5px] text-[#8C95A6] tabular-nums">
                      {item.badge}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>

          {/* Compact Live Diagnostics & Build Status Footer */}
          <div className="pt-2.5 mt-2 border-t border-[#1E2533] space-y-2 text-[11.5px]">
            <div className="flex items-center justify-between">
              <span className="text-[#8C95A6]">Compiler</span>
              <span
                className={`font-mono tabular-nums ${
                  errorCount === 0 ? 'text-[#4ADE80]' : 'text-[#F87171]'
                }`}
              >
                {errorCount === 0 ? '0 errors' : `${errorCount} error(s)`}
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="text-[#8C95A6]">Tests</span>
              <span className="font-mono text-[#93C5FD] tabular-nums">
                {passedTests}/{testResults.length} passing
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="text-[#8C95A6]">Native Crate</span>
              <span className="font-mono text-[#C8CFD9] tabular-nums">
                {rustManifest ? `${rustManifest.totalLines.toLocaleString()}L Rust` : 'v3.0.0'}
              </span>
            </div>
            <button
              type="button"
              onClick={onRunAllTests}
              className="w-full py-1.5 text-[11.5px] font-medium text-[#D8DEE9] bg-[#161D2B] hover:bg-[#1E273A] border border-[#252E40] rounded"
            >
              Run Compiler &amp; Tests
            </button>
          </div>
        </aside>

        {/* Active Main Panel */}
        <main className="flex-1 min-w-0 min-h-0 flex flex-col bg-[#0E1117] overflow-hidden select-text">
          {/* 1. MISSION SWARM (DEFAULT HOME) */}
          {activeView === 'swarm' && (
            <div className="flex-1 min-h-0 grid grid-cols-1 xl:grid-cols-12 overflow-hidden">
              {/* Left 7 Cols: Mission Composer + Parallel Swarm Lanes */}
              <div className="xl:col-span-7 border-r border-[#1E2533] flex flex-col min-h-0 overflow-y-auto p-5 space-y-5">
                <div className="flex items-start justify-between gap-4">
                  <div className="min-w-0">
                    <h1 className="font-display text-[19px] font-semibold text-white tracking-tight">
                      Autonomous Agent Swarm &amp; Surgical Patching
                    </h1>
                    <p className="text-[12.5px] text-[#8C95A6] mt-0.5">
                      Native tool-calling, surgical <code className="font-mono text-[#93C5FD]">edit_file</code> diffs,
                      isolated Git worktrees, and self-healing compiler verification.
                    </p>
                  </div>
                  <div className="shrink-0 text-right font-mono text-[11px] text-[#8C95A6] tabular-nums hidden sm:block">
                    <div className="text-[#4ADE80]">Dual Binary: Desktop + CLI</div>
                    <div>Zero Electron · Zero WebView2</div>
                  </div>
                </div>

                {/* Human-in-the-Loop Pending Approvals Banner */}
                {pendingApprovals.map((req) => (
                  <div
                    key={req.id}
                    className="p-3.5 rounded bg-[#1A1610] border border-[#D97706]/50 flex flex-wrap items-center justify-between gap-3"
                  >
                    <div className="space-y-0.5 min-w-0">
                      <div className="flex items-center gap-1.5 text-[12px] font-medium text-[#FBBF24]">
                        <ShieldAlert className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                        Approval Required · {req.agentName}
                      </div>
                      <div className="font-mono text-[12px] text-white">{req.commandOrAction}</div>
                      <div className="text-[11.5px] text-[#C8CFD9]">{req.reason}</div>
                    </div>
                    <div className="flex items-center gap-2 shrink-0">
                      <button
                        type="button"
                        onClick={() => onApproveRequest(req.id)}
                        className="px-3 py-1.5 text-[12px] font-medium text-white bg-[#15803D] hover:bg-[#166534] rounded"
                      >
                        Approve &amp; Resume
                      </button>
                      <button
                        type="button"
                        onClick={() => onRejectRequest(req.id)}
                        className="px-3 py-1.5 text-[12px] font-medium text-[#FCA5A5] bg-[#2D1418] hover:bg-[#411B21] border border-[#EF4444]/40 rounded"
                      >
                        Reject
                      </button>
                    </div>
                  </div>
                ))}

                {/* Mission Prompt Form */}
                <form
                  onSubmit={submitMission}
                  className="p-4 rounded-md bg-[#11151E] border border-[#232B3B] space-y-3"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 text-[12px]">
                    <div className="flex items-center gap-2">
                      <label htmlFor="v3-model-select" className="text-[#8C95A6]">
                        Model Route
                      </label>
                      <select
                        id="v3-model-select"
                        value={selectedModelId}
                        onChange={(e) => setSelectedModelId(e.target.value)}
                        className="px-2.5 py-1 bg-[#0B0E14] border border-[#273042] rounded font-mono text-[11.5px] text-white focus:outline-none focus:border-[#3B82F6]"
                      >
                        {models.map((m) => (
                          <option key={m.id} value={m.id}>
                            {m.name} ({m.provider})
                          </option>
                        ))}
                      </select>
                    </div>
                    <div className="flex items-center gap-4 text-[12px] text-[#C8CFD9]">
                      <label className="inline-flex items-center gap-1.5 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={parallelSwarm}
                          onChange={(e) => setParallelSwarm(e.target.checked)}
                          className="accent-[#3B82F6]"
                        />
                        Parallel Worktrees
                      </label>
                      <label className="inline-flex items-center gap-1.5 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={planFirst}
                          onChange={(e) => setPlanFirst(e.target.checked)}
                          className="accent-[#3B82F6]"
                        />
                        Plan First
                      </label>
                      <label className="inline-flex items-center gap-1.5 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={webGrounding}
                          onChange={(e) => setWebGrounding(e.target.checked)}
                          className="accent-[#3B82F6]"
                        />
                        Web Grounding
                      </label>
                    </div>
                  </div>

                  <textarea
                    rows={3}
                    value={missionPrompt}
                    onChange={(e) => setMissionPrompt(e.target.value)}
                    onKeyDown={(e) => {
                      if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
                        e.preventDefault();
                        submitMission();
                      }
                    }}
                    placeholder="Describe an engineering mission (e.g., Add VIP30 discount tier with negative-total guard, update unit tests, and verify tsc passes)..."
                    className="w-full px-3 py-2.5 bg-[#0B0E14] border border-[#273042] rounded text-[13px] text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6] resize-none"
                  />

                  <div className="flex flex-wrap items-center gap-1.5">
                    {[
                      'Add VIP30 coupon tier & update checkout tests',
                      'Harden inventory oversell lock & edge-case guards',
                    ].map((preset) => (
                      <button
                        key={preset}
                        type="button"
                        onClick={() => setMissionPrompt(preset)}
                        className="px-2 py-1 text-[11px] text-[#9AA6B8] hover:text-white bg-[#0B0E14] border border-[#222A3A] rounded"
                      >
                        {preset}
                      </button>
                    ))}
                  </div>

                  <div className="flex items-center justify-between gap-3 pt-1 border-t border-[#1C2332]">
                    <span className="font-mono text-[11px] text-[#6B778C]">
                      Ctrl+Enter to dispatch · Auto-checkpoint before edits
                    </span>
                    <button
                      type="submit"
                      disabled={isRunningMission || missionPrompt.trim().length < 4}
                      data-testid="v3-launch-swarm-btn"
                      className="inline-flex items-center gap-1.5 px-4 py-1.5 text-[12.5px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-50 rounded shrink-0"
                    >
                      {isRunningMission ? (
                        <>
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          Running Agents...
                        </>
                      ) : (
                        <>
                          <Play className="w-3.5 h-3.5" aria-hidden="true" />
                          {planFirst
                            ? 'Generate Worktree Plan'
                            : parallelSwarm
                            ? 'Launch Parallel Swarm'
                            : 'Run Autonomous Agent'}
                        </>
                      )}
                    </button>
                  </div>

                  {missionError && (
                    <div className="text-[12px] text-[#F87171]">{missionError}</div>
                  )}
                </form>

                {/* Active Parallel Worktree Lanes */}
                <div className="space-y-2.5">
                  <div className="flex items-center justify-between">
                    <h2 className="text-[12.5px] font-semibold uppercase tracking-wider text-[#8C95A6]">
                      Parallel Agent Workforce ({project.tasks.length})
                    </h2>
                    <button
                      type="button"
                      onClick={() => setActiveView('patch_review')}
                      className="text-[12px] text-[#60A5FA] hover:underline"
                    >
                      Review {modifiedFiles.length} Modified File(s) →
                    </button>
                  </div>
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
                    {project.tasks.map((task) => {
                      const statusColor =
                        task.status === 'completed'
                          ? 'text-[#4ADE80]'
                          : task.status === 'awaiting_approval'
                          ? 'text-[#FBBF24]'
                          : task.status === 'running'
                          ? 'text-[#60A5FA]'
                          : 'text-[#8C95A6]';
                      return (
                        <div
                          key={task.id}
                          className="p-3 rounded bg-[#11151E] border border-[#202736] space-y-1.5"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-[12.5px] font-medium text-white truncate">
                              {task.agentName}
                            </span>
                            <span className={`font-mono text-[10.5px] uppercase ${statusColor}`}>
                              {task.status.replace('_', ' ')}
                            </span>
                          </div>
                          <div className="text-[12px] text-[#B4BCCB] leading-snug">
                            {task.title}
                          </div>
                          <div className="flex flex-wrap items-center justify-between gap-2 pt-1 text-[11px] font-mono text-[#7E8A9E]">
                            <span>{task.worktreeBranch}</span>
                            {task.ownedFiles.length > 0 && (
                              <span className="text-[#93C5FD] truncate max-w-[160px]">
                                {task.ownedFiles.join(', ')}
                              </span>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>

                {/* Headless Native CLI Reference Box */}
                <div className="p-3.5 rounded bg-[#090C12] border border-[#1E2533] space-y-1.5">
                  <div className="flex items-center justify-between">
                    <span className="text-[11.5px] font-semibold text-[#93C5FD]">
                      Headless Native CLI Binary (castforge.exe)
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        copyText(
                          'cli-cmd',
                          'castforge swarm "Add VIP30 coupon tier and verify tests"'
                        )
                      }
                      className="inline-flex items-center gap-1 text-[11px] text-[#8C95A6] hover:text-white"
                    >
                      {copiedKey === 'cli-cmd' ? (
                        <>
                          <Check className="w-3 h-3 text-[#4ADE80]" />
                          Copied
                        </>
                      ) : (
                        <>
                          <Copy className="w-3 h-3" />
                          Copy
                        </>
                      )}
                    </button>
                  </div>
                  <pre className="font-mono text-[11.5px] text-[#D8DEE9] overflow-x-auto leading-relaxed">
{`$ castforge swarm "Refactor pricing engine & add edge-case tests"
$ castforge index "invoice tax"    # 50,000-file BM25 + Merkle ranking
$ castforge mcp                    # Probe .mcp.json stdio JSON-RPC servers`}
                  </pre>
                </div>
              </div>

              {/* Right 5 Cols: Live Collapsible Tool-Call Timeline */}
              <div className="xl:col-span-5 flex flex-col min-h-0 bg-[#0B0E14] p-4 space-y-3 overflow-y-auto">
                <div className="flex items-center justify-between border-b border-[#1E2533] pb-2.5">
                  <h2 className="text-[12.5px] font-semibold uppercase tracking-wider text-[#93C5FD]">
                    Live Tool-Call Timeline ({agentTraceSteps.length})
                  </h2>
                  <span className="font-mono text-[11px] text-[#8C95A6]">
                    Surgical ReAct + Self-Heal
                  </span>
                </div>

                {agentTraceSteps.length === 0 ? (
                  <div className="p-4 rounded bg-[#11151E] border border-[#202736] text-[12.5px] text-[#8C95A6] space-y-2">
                    <p className="text-[#C8CFD9] font-medium">
                      Ready to stream live multi-turn tool calls
                    </p>
                    <p className="leading-relaxed">
                      Submit a mission on the left to watch Castforge call{' '}
                      <code className="font-mono text-[#93C5FD]">search_repo</code>,{' '}
                      <code className="font-mono text-[#93C5FD]">read_file_lines</code>,{' '}
                      <code className="font-mono text-[#93C5FD]">edit_file</code>, and{' '}
                      <code className="font-mono text-[#93C5FD]">run_diagnostics</code> with
                      automatic self-healing compiler retries.
                    </p>
                  </div>
                ) : (
                  <div className="space-y-2">
                    {agentTraceSteps.map((step) => {
                      const open = !!expandedTraces[step.id];
                      const statusColor =
                        step.status === 'completed'
                          ? 'text-[#4ADE80]'
                          : step.status === 'error'
                          ? 'text-[#F87171]'
                          : 'text-[#60A5FA]';
                      return (
                        <div
                          key={step.id}
                          className="rounded bg-[#11151E] border border-[#202736] overflow-hidden"
                        >
                          <button
                            type="button"
                            onClick={() =>
                              setExpandedTraces((prev) => ({
                                ...prev,
                                [step.id]: !prev[step.id],
                              }))
                            }
                            className="w-full px-3 py-2 flex items-center justify-between gap-2 text-left hover:bg-[#161C29]"
                          >
                            <div className="flex items-center gap-2 min-w-0">
                              {open ? (
                                <ChevronDown className="w-3.5 h-3.5 text-[#8C95A6] shrink-0" />
                              ) : (
                                <ChevronRight className="w-3.5 h-3.5 text-[#8C95A6] shrink-0" />
                              )}
                              <span className={`font-mono text-[11px] shrink-0 ${statusColor}`}>
                                {step.tool}
                              </span>
                              <span className="text-[12px] text-[#D8DEE9] truncate">
                                {step.summary}
                              </span>
                            </div>
                            <span className="font-mono text-[10.5px] text-[#6B778C] shrink-0">
                              {step.timestamp}
                            </span>
                          </button>
                          {open && (
                            <div className="px-3 pb-2.5 pt-1 border-t border-[#1D2433] space-y-2 text-[11.5px]">
                              {step.touchedFiles && step.touchedFiles.length > 0 && (
                                <div className="flex flex-wrap gap-2">
                                  {step.touchedFiles.map((fp) => (
                                    <button
                                      key={fp}
                                      type="button"
                                      onClick={() => {
                                        setSelectedDiffPath(fp);
                                        setActiveView('patch_review');
                                      }}
                                      className="font-mono text-[#60A5FA] hover:underline"
                                    >
                                      Inspect Diff: {fp}
                                    </button>
                                  ))}
                                </div>
                              )}
                              {step.detail && (
                                <pre className="p-2 rounded bg-[#090C12] font-mono text-[11px] text-[#C8CFD9] overflow-x-auto whitespace-pre-wrap">
                                  {step.detail}
                                </pre>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>
          )}

          {/* 2. SURGICAL PER-HUNK PATCH REVIEWER */}
          {activeView === 'patch_review' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-4 overflow-hidden">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="font-display text-[18px] font-semibold text-white">
                    Surgical Per-Hunk Patch Reviewer
                  </h1>
                  <p className="text-[12.5px] text-[#8C95A6]">
                    Accept or reject individual LCS diff hunks independently before committing or
                    merging worktrees.
                  </p>
                </div>
                <div className="flex items-center gap-2">
                  {modifiedFiles.map((f) => (
                    <button
                      key={f.path}
                      type="button"
                      onClick={() => {
                        setSelectedDiffPath(f.path);
                        setSelectedHunkIdx(0);
                      }}
                      className={`px-2.5 py-1 rounded font-mono text-[11.5px] border ${
                        activeDiffFile?.path === f.path
                          ? 'bg-[#1D2D4C] border-[#3B82F6] text-white'
                          : 'bg-[#11151E] border-[#242C3D] text-[#9AA6B8] hover:text-white'
                      }`}
                    >
                      {f.path}
                    </button>
                  ))}
                </div>
              </div>

              {!activeDiffFile || activeHunks.length === 0 ? (
                <div className="p-6 rounded bg-[#11151E] border border-[#202736] text-[13px] text-[#8C95A6]">
                  All diffs are clean. Launch an autonomous mission or edit a file to review
                  individual hunks here.
                </div>
              ) : (
                <>
                  {/* Per-Hunk Toolbar */}
                  <div className="px-3.5 py-2 rounded bg-[#11151E] border border-[#242C3D] flex flex-wrap items-center justify-between gap-3">
                    <div className="flex items-center gap-2.5 font-mono text-[12px]">
                      <span className="text-white font-semibold">
                        Hunk {Math.min(selectedHunkIdx + 1, activeHunks.length)} of{' '}
                        {activeHunks.length}
                      </span>
                      <button
                        type="button"
                        disabled={selectedHunkIdx === 0}
                        onClick={() => setSelectedHunkIdx((i) => Math.max(0, i - 1))}
                        className="px-2 py-0.5 bg-[#192030] disabled:opacity-40 rounded text-[#C8CFD9]"
                      >
                        Prev
                      </button>
                      <button
                        type="button"
                        disabled={selectedHunkIdx >= activeHunks.length - 1}
                        onClick={() =>
                          setSelectedHunkIdx((i) => Math.min(activeHunks.length - 1, i + 1))
                        }
                        className="px-2 py-0.5 bg-[#192030] disabled:opacity-40 rounded text-[#C8CFD9]"
                      >
                        Next
                      </button>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        data-testid="v3-accept-hunk-btn"
                        onClick={() => {
                          const target = activeHunks[selectedHunkIdx];
                          if (!target) return;
                          const result = acceptDiffHunk(
                            activeDiffFile.originalContent,
                            activeDiffFile.content,
                            target.id
                          );
                          onApplyHunkDecision(
                            activeDiffFile.path,
                            result.originalContent,
                            result.modifiedContent,
                            `Accepted ${target.header}`
                          );
                        }}
                        className="px-3 py-1 text-[12px] font-medium text-white bg-[#15803D] hover:bg-[#166534] rounded"
                      >
                        Accept Hunk
                      </button>
                      <button
                        type="button"
                        data-testid="v3-reject-hunk-btn"
                        onClick={() => {
                          const target = activeHunks[selectedHunkIdx];
                          if (!target) return;
                          const result = rejectDiffHunk(
                            activeDiffFile.originalContent,
                            activeDiffFile.content,
                            target.id
                          );
                          onApplyHunkDecision(
                            activeDiffFile.path,
                            result.originalContent,
                            result.modifiedContent,
                            `Rejected ${target.header}`
                          );
                        }}
                        className="px-3 py-1 text-[12px] font-medium text-[#FCA5A5] bg-[#2D1418] hover:bg-[#411B21] border border-[#EF4444]/40 rounded"
                      >
                        Reject Hunk
                      </button>
                      <button
                        type="button"
                        onClick={() => onAcceptFileAll(activeDiffFile.path)}
                        className="px-2.5 py-1 text-[12px] text-[#C8CFD9] bg-[#192030] hover:bg-[#232D42] rounded"
                      >
                        Accept All
                      </button>
                      <button
                        type="button"
                        onClick={() => onRevertFile(activeDiffFile.path)}
                        className="px-2.5 py-1 text-[12px] text-[#C8CFD9] bg-[#192030] hover:bg-[#232D42] rounded"
                      >
                        Revert File
                      </button>
                    </div>
                  </div>

                  {/* Hunks View */}
                  <div className="flex-1 min-h-0 overflow-y-auto space-y-3">
                    {activeHunks.map((hunk, hIdx) => (
                      <div
                        key={hunk.id}
                        onClick={() => setSelectedHunkIdx(hIdx)}
                        className={`rounded border overflow-hidden cursor-pointer ${
                          hIdx === selectedHunkIdx
                            ? 'border-[#3B82F6] bg-[#0B0E14]'
                            : 'border-[#202736] bg-[#0B0E14]'
                        }`}
                      >
                        <div className="px-3 py-1.5 bg-[#11151E] border-b border-[#1E2533] font-mono text-[11.5px] text-[#93C5FD]">
                          Hunk #{hunk.index + 1} · {hunk.header} (+{hunk.addedCount} / -{hunk.removedCount})
                        </div>
                        <div className="font-mono text-[12px] leading-relaxed">
                          {hunk.originalLines.map((line, i) => (
                            <div
                              key={`rem-${i}`}
                              className="px-3 py-0.5 flex gap-3 bg-[#2E1318] text-[#FCA5A5]"
                            >
                              <span className="w-9 text-right text-[#7F525A] select-none tabular-nums">
                                {hunk.originalStart + i + 1}
                              </span>
                              <span className="w-3 select-none">-</span>
                              <span className="whitespace-pre">{line || ' '}</span>
                            </div>
                          ))}
                          {hunk.modifiedLines.map((line, i) => (
                            <div
                              key={`add-${i}`}
                              className="px-3 py-0.5 flex gap-3 bg-[#102A1E] text-[#86EFAC]"
                            >
                              <span className="w-9 text-right text-[#4B7B63] select-none tabular-nums">
                                {hunk.modifiedStart + i + 1}
                              </span>
                              <span className="w-3 select-none">+</span>
                              <span className="whitespace-pre">{line || ' '}</span>
                            </div>
                          ))}
                        </div>
                      </div>
                    ))}
                  </div>
                </>
              )}
            </div>
          )}

          {/* 3. INTERACTIVE STREAMING TERMINAL */}
          {activeView === 'terminal' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-3 overflow-hidden">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <h1 className="font-display text-[18px] font-semibold text-white">
                    ConPTY / Streaming Policy-Gated Terminal
                  </h1>
                  <p className="text-[12px] text-[#8C95A6]">
                    Live disk execution with secret scrubbing, Up/Down history, and real process
                    termination (native Rust binary uses Windows ConPTY + VT100 ANSI grid).
                  </p>
                </div>
                <div className="flex items-center gap-2">
                  {['npm test', 'npx tsc --noEmit', 'git status', 'cat .env'].map((q) => (
                    <button
                      key={q}
                      type="button"
                      onClick={() => onRunTerminalCommand(q)}
                      className="px-2.5 py-1 font-mono text-[11.5px] bg-[#141A26] hover:bg-[#1E273A] border border-[#252E40] rounded text-[#C8CFD9]"
                    >
                      {q}
                    </button>
                  ))}
                  {activeTerminalProcessId && (
                    <button
                      type="button"
                      onClick={onStopTerminalProcess}
                      className="inline-flex items-center gap-1 px-2.5 py-1 text-[11.5px] font-medium text-white bg-[#B91C1C] hover:bg-[#991B1B] rounded"
                    >
                      <Square className="w-3 h-3" />
                      Stop Process
                    </button>
                  )}
                </div>
              </div>

              <div className="flex-1 min-h-0 rounded bg-[#090C12] border border-[#1E2533] p-3.5 overflow-y-auto font-mono text-[12px] space-y-1">
                {terminalEntries.map((entry) => (
                  <div
                    key={entry.id}
                    className={
                      entry.type === 'command'
                        ? 'text-[#60A5FA] font-semibold'
                        : entry.type === 'stderr'
                        ? 'text-[#F87171]'
                        : 'text-[#D8DEE9]'
                    }
                  >
                    <span className="text-[#4E596D] mr-2 select-none">[{entry.timestamp}]</span>
                    <span className="whitespace-pre-wrap">{entry.text}</span>
                  </div>
                ))}
              </div>

              <form onSubmit={submitTerminal} className="flex items-center gap-2">
                <span className="font-mono text-[#60A5FA] font-semibold">$</span>
                <input
                  type="text"
                  value={cmdInput}
                  onChange={(e) => setCmdInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'ArrowUp' && cmdHistory.length > 0) {
                      e.preventDefault();
                      const next =
                        historyCursor === null
                          ? cmdHistory.length - 1
                          : Math.max(0, historyCursor - 1);
                      setHistoryCursor(next);
                      setCmdInput(cmdHistory[next]);
                    } else if (e.key === 'ArrowDown' && historyCursor !== null) {
                      e.preventDefault();
                      if (historyCursor + 1 < cmdHistory.length) {
                        setHistoryCursor(historyCursor + 1);
                        setCmdInput(cmdHistory[historyCursor + 1]);
                      } else {
                        setHistoryCursor(null);
                        setCmdInput('');
                      }
                    }
                  }}
                  placeholder="Run command (npm test, npx tsc --noEmit, git status, cat .env)..."
                  className="flex-1 px-3 py-2 bg-[#11151E] border border-[#273042] rounded font-mono text-[12.5px] text-white focus:outline-none focus:border-[#3B82F6]"
                />
                <button
                  type="submit"
                  className="px-4 py-2 text-[12.5px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded"
                >
                  Run
                </button>
              </form>
            </div>
          )}

          {/* 4. 50,000-FILE BM25 + MERKLE REPO INDEX */}
          {activeView === 'repo_index' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-4 overflow-hidden">
              <div>
                <h1 className="font-display text-[18px] font-semibold text-white">
                  Large-Repo BM25 + Merkle Indexer (50,000-File Scale)
                </h1>
                <p className="text-[12.5px] text-[#8C95A6]">
                  Live lexical BM25 + symbol ranking across workspace modules and all{' '}
                  {rustManifest?.moduleCount ?? 29} Pure Rust v3 crate files (with secret files
                  excluded automatically).
                </p>
              </div>
              <div className="relative">
                <Search
                  className="w-4 h-4 text-[#6B778C] absolute left-3 top-2.5"
                  aria-hidden="true"
                />
                <input
                  type="text"
                  data-testid="v3-bm25-search-input"
                  value={bm25Query}
                  onChange={(e) => setBm25Query(e.target.value)}
                  placeholder="Query BM25 index (e.g., pricing coupon, pty vt100, mcp jsonrpc, diff hunk)..."
                  className="w-full pl-9 pr-3 py-2 bg-[#11151E] border border-[#273042] rounded font-mono text-[12.5px] text-white focus:outline-none focus:border-[#3B82F6]"
                />
              </div>
              <div className="flex-1 min-h-0 overflow-y-auto space-y-2">
                {bm25Results.map((hit) => (
                  <div
                    key={hit.path}
                    className="p-3 rounded bg-[#11151E] border border-[#202736] flex flex-wrap items-center justify-between gap-2"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        {hit.score > 0 && (
                          <span className="font-mono text-[11px] text-[#60A5FA] tabular-nums">
                            {hit.score.toFixed(2)}
                          </span>
                        )}
                        <span className="font-mono text-[12.5px] text-white truncate">
                          {hit.path}
                        </span>
                      </div>
                      {hit.symbols.length > 0 && (
                        <div className="font-mono text-[11px] text-[#4ADE80] truncate mt-0.5">
                          {hit.symbols.slice(0, 5).join(' · ')}
                        </div>
                      )}
                    </div>
                    <div className="flex items-center gap-3 text-[11px] font-mono text-[#8C95A6]">
                      <span>{hit.source}</span>
                      <span>{hit.lines}L</span>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}

          {/* 5. NATIVE STDIO MCP TOOLS HUB */}
          {activeView === 'mcp' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-4 overflow-y-auto">
              <div>
                <h1 className="font-display text-[18px] font-semibold text-white">
                  Model Context Protocol (MCP) — Native stdio JSON-RPC 2.0
                </h1>
                <p className="text-[12.5px] text-[#8C95A6]">
                  Drop-in Claude Code <code className="font-mono text-[#93C5FD]">.mcp.json</code>{' '}
                  registry. Discovered server tools are automatically bound to the Autonomous Agent.
                </p>
              </div>

              <div className="p-3.5 rounded bg-[#11151E] border border-[#242C3D] grid grid-cols-1 md:grid-cols-12 gap-2">
                <input
                  type="text"
                  value={newMcpName}
                  onChange={(e) => setNewMcpName(e.target.value)}
                  placeholder="Server name (e.g., filesystem)"
                  className="md:col-span-3 px-2.5 py-1.5 bg-[#0B0E14] border border-[#273042] rounded font-mono text-[12px] text-white"
                />
                <input
                  type="text"
                  value={newMcpCmd}
                  onChange={(e) => setNewMcpCmd(e.target.value)}
                  placeholder="Command (npx)"
                  className="md:col-span-2 px-2.5 py-1.5 bg-[#0B0E14] border border-[#273042] rounded font-mono text-[12px] text-white"
                />
                <input
                  type="text"
                  value={newMcpArgs}
                  onChange={(e) => setNewMcpArgs(e.target.value)}
                  placeholder="Args"
                  className="md:col-span-5 px-2.5 py-1.5 bg-[#0B0E14] border border-[#273042] rounded font-mono text-[12px] text-white"
                />
                <button
                  type="button"
                  onClick={() => {
                    if (!newMcpName.trim()) return;
                    setMcpServers((prev) => [
                      ...prev,
                      {
                        name: newMcpName.trim(),
                        command: newMcpCmd.trim() || 'npx',
                        args: newMcpArgs.trim(),
                        enabled: true,
                        tools: [{ name: 'tools/list', description: 'Discovered on stdio handshake' }],
                      },
                    ]);
                    setNewMcpName('');
                  }}
                  className="md:col-span-2 px-3 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded"
                >
                  Add Server
                </button>
              </div>

              <div className="space-y-3">
                {mcpServers.map((srv) => (
                  <div
                    key={srv.name}
                    className="p-4 rounded bg-[#11151E] border border-[#202736] space-y-2.5"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2.5">
                        <span className="font-semibold text-[13.5px] text-white">{srv.name}</span>
                        <code className="font-mono text-[11.5px] text-[#93C5FD]">
                          {srv.command} {srv.args}
                        </code>
                      </div>
                      <button
                        type="button"
                        onClick={() =>
                          setMcpServers((prev) =>
                            prev.map((s) =>
                              s.name === srv.name ? { ...s, enabled: !s.enabled } : s
                            )
                          )
                        }
                        className={`px-2.5 py-0.5 rounded font-mono text-[11px] ${
                          srv.enabled
                            ? 'bg-[#102A1E] text-[#4ADE80]'
                            : 'bg-[#1D2433] text-[#8C95A6]'
                        }`}
                      >
                        {srv.enabled ? `Active (${srv.tools.length} tools)` : 'Disabled'}
                      </button>
                    </div>
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                      {srv.tools.map((t) => (
                        <div
                          key={t.name}
                          className="px-2.5 py-1.5 rounded bg-[#0B0E14] border border-[#1E2533] text-[11.5px]"
                        >
                          <div className="font-mono text-[#E6E9EF]">{t.name}</div>
                          <div className="text-[#8C95A6] text-[11px]">{t.description}</div>
                        </div>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}

          {/* 6. WORKTREES & NON-OVERLAPPING FILE LOCKS */}
          {activeView === 'worktrees' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-4 overflow-y-auto">
              <div>
                <h1 className="font-display text-[18px] font-semibold text-white">
                  Parallel Git Worktrees &amp; Non-Overlapping File Locks
                </h1>
                <p className="text-[12.5px] text-[#8C95A6]">
                  Every specialist agent works inside an isolated Git branch with zero overlapping
                  file ownership before merging via <code className="font-mono">--no-ff</code>.
                </p>
              </div>
              <div className="space-y-3">
                {project.worktrees.map((wt) => (
                  <div
                    key={wt.branch}
                    className="p-4 rounded bg-[#11151E] border border-[#202736] flex flex-wrap items-center justify-between gap-3"
                  >
                    <div className="space-y-1">
                      <div className="flex items-center gap-2.5">
                        <span className="font-mono text-[13px] font-semibold text-white">
                          {wt.branch}
                        </span>
                        <span className="text-[11.5px] text-[#93C5FD]">{wt.agentName}</span>
                        <span className="font-mono text-[11px] text-[#4ADE80] uppercase">
                          {wt.status}
                        </span>
                      </div>
                      <div className="font-mono text-[11.5px] text-[#8C95A6]">
                        Owned Files: {wt.ownedFiles.join(', ') || 'none'}
                      </div>
                    </div>
                    {wt.status !== 'merged' && (
                      <button
                        type="button"
                        onClick={() => onMergeWorktree(wt.branch)}
                        className="px-3 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded"
                      >
                        Merge (--no-ff)
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}

          {/* 7. CHECKPOINTS TIME-MACHINE */}
          {activeView === 'checkpoints' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-4 overflow-y-auto">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="font-display text-[18px] font-semibold text-white">
                    Workspace Checkpoint Time-Machine
                  </h1>
                  <p className="text-[12.5px] text-[#8C95A6]">
                    Automatic pre-mission and manual full-workspace snapshots with 1-click rollback.
                  </p>
                </div>
                <div className="flex items-center gap-2">
                  <input
                    type="text"
                    value={cpLabel}
                    onChange={(e) => setCpLabel(e.target.value)}
                    placeholder="Checkpoint label..."
                    className="px-3 py-1.5 bg-[#11151E] border border-[#273042] rounded text-[12px] text-white"
                  />
                  <button
                    type="button"
                    onClick={() => {
                      onCreateCheckpoint(cpLabel.trim() || undefined);
                      setCpLabel('');
                    }}
                    className="px-3 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded"
                  >
                    Save Checkpoint
                  </button>
                </div>
              </div>
              <div className="space-y-2.5">
                {checkpoints.map((cp) => (
                  <div
                    key={cp.id}
                    className="p-3.5 rounded bg-[#11151E] border border-[#202736] flex items-center justify-between gap-3"
                  >
                    <div>
                      <div className="text-[13px] font-medium text-white">{cp.label}</div>
                      <div className="font-mono text-[11.5px] text-[#8C95A6]">
                        {cp.createdAt} · {cp.files.length} files · {cp.trigger}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => onRestoreCheckpoint(cp.id)}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] text-[#C8CFD9] bg-[#192030] hover:bg-[#232D42] border border-[#2B364C] rounded"
                    >
                      <RotateCcw className="w-3.5 h-3.5" aria-hidden="true" />
                      Restore
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}

          {/* 8. MULTI-PROVIDER GATEWAY & DPAPI VAULT */}
          {activeView === 'models' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-4 overflow-y-auto">
              <div>
                <h1 className="font-display text-[18px] font-semibold text-white">
                  Multi-Provider Gateway &amp; OS DPAPI Vault
                </h1>
                <p className="text-[12.5px] text-[#8C95A6]">
                  Zero vendor lock-in. Route Gemini, Anthropic Claude (with ephemeral prompt
                  caching), OpenAI GPT, DeepSeek, Qwen, and offline Ollama.
                </p>
              </div>
              <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3">
                {(
                  [
                    { key: 'gemini', label: 'Google Gemini', detail: 'Native functionDeclarations' },
                    { key: 'anthropic', label: 'Anthropic Claude', detail: 'Prompt Caching Enabled' },
                    { key: 'openai', label: 'OpenAI GPT', detail: 'Codex / GPT-4.1 Tools' },
                    { key: 'deepseek', label: 'DeepSeek Reasoner', detail: 'Compiler & Security Proofs' },
                    { key: 'qwen', label: 'Alibaba Qwen Coder', detail: 'Multi-Language Patching' },
                    { key: 'ollama', label: 'Local Ollama', detail: '100% Offline · $0.00 Cost' },
                  ] as const
                ).map((p) => {
                  const ready = providerReadiness[p.key];
                  return (
                    <div
                      key={p.key}
                      className="p-4 rounded bg-[#11151E] border border-[#202736] space-y-1.5"
                    >
                      <div className="flex items-center justify-between">
                        <span className="font-medium text-[13.5px] text-white">{p.label}</span>
                        <span
                          className={`font-mono text-[11px] ${
                            ready ? 'text-[#4ADE80]' : 'text-[#8C95A6]'
                          }`}
                        >
                          {ready ? 'Live Key Ready' : 'Standby'}
                        </span>
                      </div>
                      <div className="text-[12px] text-[#8C95A6]">{p.detail}</div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {/* 9. SECURITY AUDIT TRAIL */}
          {activeView === 'audit' && (
            <div className="flex-1 min-h-0 flex flex-col p-5 space-y-3 overflow-hidden">
              <div className="flex items-center justify-between">
                <div>
                  <h1 className="font-display text-[18px] font-semibold text-white">
                    Security Audit Trail (.castforge/audit.jsonl)
                  </h1>
                  <p className="text-[12.5px] text-[#8C95A6]">
                    Every file edit, command run, approval, checkpoint restore, and blocked policy
                    event logged immutably.
                  </p>
                </div>
                <span className="inline-flex items-center gap-1.5 font-mono text-[11.5px] text-[#4ADE80]">
                  <CheckCircle2 className="w-3.5 h-3.5" aria-hidden="true" />
                  DPAPI &amp; .env Isolation Active
                </span>
              </div>
              <div className="flex-1 min-h-0 overflow-y-auto rounded bg-[#090C12] border border-[#1E2533] p-3 font-mono text-[11.5px] space-y-1.5">
                {auditEvents.map((ev) => (
                  <div key={ev.id} className="flex items-start gap-2.5">
                    <span className="text-[#5C6678] shrink-0">[{ev.timestamp}]</span>
                    <span
                      className={`shrink-0 ${
                        ev.outcome === 'blocked' || ev.outcome === 'failed' || ev.outcome === 'rejected'
                          ? 'text-[#F87171]'
                          : 'text-[#4ADE80]'
                      }`}
                    >
                      {ev.outcome.toUpperCase()}
                    </span>
                    <span className="text-[#93C5FD] shrink-0">{ev.actor}</span>
                    <span className="text-[#D8DEE9]">
                      {ev.action} → {ev.target} — {ev.details}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}

          {/* 10. PURE RUST v3 CRATE SOURCE EXPLORER */}
          {activeView === 'rust_source' && (
            <div className="flex-1 min-h-0 grid grid-cols-1 md:grid-cols-12 overflow-hidden">
              <div className="md:col-span-4 border-r border-[#1E2533] bg-[#0B0E14] overflow-y-auto p-2.5 space-y-1">
                <div className="px-2 py-1.5 text-[11px] font-mono text-[#8C95A6] flex items-center justify-between">
                  <span>castforge-native v3.0.0</span>
                  <span>{rustManifest?.totalLines.toLocaleString() ?? 0} lines</span>
                </div>
                {rustManifest?.files.map((f) => {
                  const active = selectedRustFile?.path === f.path;
                  return (
                    <button
                      key={f.path}
                      type="button"
                      onClick={() => setSelectedRustPath(f.path)}
                      className={`w-full text-left px-2.5 py-2 rounded transition-colors ${
                        active
                          ? 'bg-[#1D2D4C] text-white'
                          : 'text-[#B4BCCB] hover:bg-[#141A26] hover:text-white'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-mono text-[11.5px] truncate">{f.label}</span>
                        <span className="font-mono text-[10.5px] text-[#6B778C] tabular-nums">
                          {f.lines}L
                        </span>
                      </div>
                      <div className="text-[10.5px] text-[#60A5FA]">{f.category}</div>
                    </button>
                  );
                })}
              </div>
              <div className="md:col-span-8 flex flex-col min-h-0 bg-[#0E1117]">
                {selectedRustFile ? (
                  <>
                    <div className="px-4 py-2 border-b border-[#1E2533] bg-[#0B0E14] flex items-center justify-between gap-2 shrink-0">
                      <span className="font-mono text-[12px] text-[#93C5FD] truncate">
                        {selectedRustFile.path}
                      </span>
                      <button
                        type="button"
                        onClick={() => copyText(selectedRustFile.path, selectedRustFile.content)}
                        className="inline-flex items-center gap-1 text-[11.5px] text-[#9AA6B8] hover:text-white"
                      >
                        {copiedKey === selectedRustFile.path ? (
                          <>
                            <Check className="w-3.5 h-3.5 text-[#4ADE80]" />
                            Copied
                          </>
                        ) : (
                          <>
                            <Copy className="w-3.5 h-3.5" />
                            Copy Rust Source
                          </>
                        )}
                      </button>
                    </div>
                    <div className="flex-1 overflow-auto p-3 font-mono text-[11.5px] leading-relaxed text-[#D8DEE9]">
                      <table className="w-full border-collapse">
                        <tbody>
                          {selectedRustFile.content.split('\n').map((line, i) => (
                            <tr key={i} className="hover:bg-[#141A26]">
                              <td className="select-none pr-3 text-right text-[#4E5768] tabular-nums w-10 align-top">
                                {i + 1}
                              </td>
                              <td className="whitespace-pre">{line || ' '}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  </>
                ) : (
                  <div className="p-6 text-[13px] text-[#8C95A6] flex items-center gap-2">
                    <RefreshCw className="w-4 h-4 animate-spin" />
                    Loading Pure Rust v3 crate...
                  </div>
                )}
              </div>
            </div>
          )}
        </main>
      </div>

      {/* Clone Public HTTPS Repo Modal */}
      {cloneOpen && (
        <div
          role="dialog"
          aria-modal="true"
          className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setCloneOpen(false);
          }}
        >
          <div className="w-full max-w-md bg-[#11151E] border border-[#2A3242] rounded-lg p-5 space-y-3">
            <h2 className="font-display text-[15px] font-semibold text-white">
              Clone Public HTTPS Git Repository
            </h2>
            <p className="text-[12px] text-[#8C95A6]">
              Shallow-clones any public <code className="font-mono">https://</code> repository
              directly to disk (SSRF-validated).
            </p>
            <input
              type="url"
              value={cloneUrl}
              onChange={(e) => setCloneUrl(e.target.value)}
              placeholder="https://github.com/owner/repo.git"
              className="w-full px-3 py-2 bg-[#0B0E14] border border-[#273042] rounded font-mono text-[12px] text-white"
            />
            {cloneErr && <div className="text-[12px] text-[#F87171]">{cloneErr}</div>}
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setCloneOpen(false)}
                className="px-3 py-1.5 text-[12px] text-[#C8CFD9] bg-[#192030] rounded"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={cloneBusy || !cloneUrl.trim()}
                onClick={async () => {
                  setCloneBusy(true);
                  setCloneErr(null);
                  const res = await onImportGitRepo(cloneUrl.trim());
                  setCloneBusy(false);
                  if (res.ok) {
                    setCloneOpen(false);
                    setCloneUrl('');
                  } else {
                    setCloneErr(res.error ?? 'Clone failed.');
                  }
                }}
                className="px-3.5 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-50 rounded"
              >
                {cloneBusy ? 'Cloning...' : 'Clone & Open'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
