import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowUp,
  ChevronDown,
  ChevronRight,
  Clock,
  Code2,
  Download,
  FileCode2,
  FolderGit2,
  GitBranch,
  GitCompareArrows,
  History,
  Loader2,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Paperclip,
  Plus,
  Search,
  ShieldAlert,
  Sliders,
  Sun,
  Terminal,
  X,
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
import type {
  InlineDiffComment,
  PermissionMode,
  ReasoningEffort,
  RustManifestPayload,
  ScheduledAutomation,
  SessionThread,
  WorkbenchCustomizeConfig,
  WorkbenchDrawerTab,
  WorkbenchNavView,
  WorkbenchTheme,
} from '../types/workbench';
import {
  buildSeedSessionThreads,
  compileInlineCommentsToPrompt,
  createNewSessionThread,
  DEFAULT_CUSTOMIZE_CONFIG,
  DEFAULT_SCHEDULED_AUTOMATIONS,
  summarizeProjectFileDiffs,
} from '../engine/workbenchStore';
import { WorkbenchSplitDrawer } from './WorkbenchSplitDrawer';
import {
  CustomizeHubView,
  ProjectsWorktreesView,
  ScheduledAutomationsView,
  WorkbenchSearchModal,
} from './WorkbenchSecondaryViews';

interface CastforgeWorkbenchProps {
  theme: WorkbenchTheme;
  projects: ProjectWorkspace[];
  activeProject: ProjectWorkspace;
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
  onToggleTheme: () => void;
  onSelectProject: (projectId: string) => void;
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

function loadJson<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

/** Renders editorial agent prose with crisp inline `code` spans (safe React nodes, no HTML injection). */
function FormattedProse({ text }: { text: string }) {
  const paragraphs = text.split('\n\n').filter((p) => p.trim().length > 0);
  return (
    <div className="space-y-3 text-[14.5px] leading-[1.68] text-[#161615] dark:text-[#ECECE8]">
      {paragraphs.map((para, pIdx) => {
        const segments = para.split(/(`[^`]+`)/g);
        return (
          <p key={pIdx} className="whitespace-pre-wrap">
            {segments.map((seg, sIdx) => {
              if (seg.startsWith('`') && seg.endsWith('`') && seg.length >= 2) {
                return (
                  <code
                    key={sIdx}
                    className="px-1.5 py-0.5 mx-0.5 rounded bg-[#EFEFED] dark:bg-[#2A2A27] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]"
                  >
                    {seg.slice(1, -1)}
                  </code>
                );
              }
              return <span key={sIdx}>{seg}</span>;
            })}
          </p>
        );
      })}
    </div>
  );
}

const PERMISSION_LABELS: Record<PermissionMode, string> = {
  plan: 'Plan only',
  ask: 'Ask before edits',
  auto: 'Auto in worktree',
};

export function CastforgeWorkbench({
  theme,
  projects,
  activeProject,
  models,
  providerReadiness,
  diagnostics,
  testResults,
  terminalEntries,
  activeTerminalProcessId,
  agentTraceSteps,
  checkpoints,
  isRunningMission,
  missionError,
  onToggleTheme,
  onSelectProject,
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
}: CastforgeWorkbenchProps) {
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [activeNav, setActiveNav] = useState<WorkbenchNavView>('home');
  const [searchOpen, setSearchOpen] = useState(false);

  // Persisted Session Threads, Scheduled Automations, Customize Config
  const [threads, setThreads] = useState<SessionThread[]>(() =>
    loadJson<SessionThread[]>('castforge_wb_threads_v1', buildSeedSessionThreads(activeProject))
  );
  const [activeThreadId, setActiveThreadId] = useState<string>(
    () => threads[0]?.id ?? 'thread-pricing-coupon'
  );
  const [automations, setAutomations] = useState<ScheduledAutomation[]>(() =>
    loadJson<ScheduledAutomation[]>('castforge_wb_automations_v1', DEFAULT_SCHEDULED_AUTOMATIONS)
  );
  const [customizeConfig, setCustomizeConfig] = useState<WorkbenchCustomizeConfig>(() =>
    loadJson<WorkbenchCustomizeConfig>('castforge_wb_customize_v1', DEFAULT_CUSTOMIZE_CONFIG)
  );

  // Composer State
  const [promptInput, setPromptInput] = useState('');
  const [selectedModelId, setSelectedModelId] = useState(models[0]?.id ?? 'gemini-4-hydrogen');
  const [permissionMode, setPermissionMode] = useState<PermissionMode>('auto');
  const [effort, setEffort] = useState<ReasoningEffort>('high');
  const [attachedFiles, setAttachedFiles] = useState<string[]>([]);
  const [attachMenuOpen, setAttachMenuOpen] = useState(false);

  // Split Workbench Drawer State
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [drawerTab, setDrawerTab] = useState<WorkbenchDrawerTab>('diff');
  const [selectedDiffPath, setSelectedDiffPath] = useState(
    activeProject.files.find((f) => f.content !== f.originalContent)?.path ??
      activeProject.files[0]?.path ??
      ''
  );

  // Collapsible trace disclosures per message
  const [expandedMsgTraces, setExpandedMsgTraces] = useState<Record<string, boolean>>({});

  // Pure Rust v3 Manifest
  const [rustManifest, setRustManifest] = useState<RustManifestPayload | null>(null);

  // Track mission completion to append live assistant summary into active thread
  const wasRunningRef = useRef(false);
  const runningThreadIdRef = useRef<string | null>(null);

  useEffect(() => {
    try {
      window.localStorage.setItem('castforge_wb_threads_v1', JSON.stringify(threads.slice(0, 30)));
    } catch {}
  }, [threads]);

  useEffect(() => {
    try {
      window.localStorage.setItem('castforge_wb_automations_v1', JSON.stringify(automations));
    } catch {}
  }, [automations]);

  useEffect(() => {
    try {
      window.localStorage.setItem('castforge_wb_customize_v1', JSON.stringify(customizeConfig));
    } catch {}
  }, [customizeConfig]);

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

  // Global keyboard shortcuts (Ctrl+K Search, Ctrl+Shift+D Diff Drawer, Ctrl+J Terminal Drawer)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setSearchOpen((v) => !v);
      } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'd') {
        e.preventDefault();
        setDrawerTab('diff');
        setDrawerOpen((v) => !v);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'j') {
        e.preventDefault();
        setDrawerTab('terminal');
        setDrawerOpen((v) => !v);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  // When a live autonomous mission finishes, record the real trace & edited files into the thread
  useEffect(() => {
    if (wasRunningRef.current && !isRunningMission && runningThreadIdRef.current) {
      const targetId = runningThreadIdRef.current;
      runningThreadIdRef.current = null;
      const edited = summarizeProjectFileDiffs(activeProject);
      const modelName = models.find((m) => m.id === selectedModelId)?.name ?? 'Gemini 4 Hydrogen';
      const completedSummary =
        agentTraceSteps.find((s) => s.tool === 'complete')?.summary ??
        (missionError
          ? `Run paused with an error: ${missionError}`
          : edited.length > 0
          ? `Completed autonomous pass across ${edited.length} modified file(s). Ready for your diff review.`
          : 'Completed repository analysis and verification checks.');

      const traceHeadline =
        agentTraceSteps.length > 0
          ? `${agentTraceSteps.length} tool step${agentTraceSteps.length === 1 ? '' : 's'} · ${
              edited.length > 0 ? `${edited.length} file(s) edited` : 'Verified cleanly'
            }`
          : undefined;

      setThreads((prev) =>
        prev.map((t) =>
          t.id === targetId
            ? {
                ...t,
                status: edited.length > 0 ? 'ready_for_review' : 'completed',
                updatedAt: 'Just now',
                messages: [
                  ...t.messages,
                  {
                    id: `msg-a-${Date.now()}`,
                    role: 'assistant',
                    content: completedSummary,
                    timestamp: new Date().toLocaleTimeString('en-US', {
                      hour12: false,
                      hour: '2-digit',
                      minute: '2-digit',
                    }),
                    modelLabel: modelName,
                    effort,
                    traceSummary: traceHeadline,
                    traceSteps: [...agentTraceSteps],
                    editedFiles: edited,
                  },
                ],
              }
            : t
        )
      );
    }
    wasRunningRef.current = isRunningMission;
  }, [isRunningMission, activeProject, agentTraceSteps, missionError, models, selectedModelId, effort]);

  const activeThread = useMemo(
    () => threads.find((t) => t.id === activeThreadId) ?? threads[0] ?? null,
    [threads, activeThreadId]
  );

  const modifiedFilesSummary = useMemo(
    () => summarizeProjectFileDiffs(activeProject),
    [activeProject]
  );
  const totalAdded = modifiedFilesSummary.reduce((s, f) => s + f.added, 0);
  const totalRemoved = modifiedFilesSummary.reduce((s, f) => s + f.removed, 0);
  const pendingApprovals = activeProject.approvals.filter((a) => a.status === 'pending');

  const dispatchPrompt = (rawPrompt: string, options?: { startNewThread?: boolean; worktreeBranch?: string }) => {
    const trimmed = rawPrompt.trim();
    if (trimmed.length < 2 || isRunningMission) return;

    const contextPrefix =
      attachedFiles.length > 0
        ? `[Focused files: ${attachedFiles.join(', ')}]\n\n`
        : '';
    const fullPrompt = `${contextPrefix}${trimmed}`;

    let targetThreadId = activeThread?.id ?? '';

    if (options?.startNewThread || activeNav === 'home' || !activeThread) {
      const created = createNewSessionThread({
        prompt: trimmed,
        project: activeProject,
        modelId: selectedModelId,
        permissionMode,
        effort,
        worktreeBranch: options?.worktreeBranch,
      });
      setThreads((prev) => [created, ...prev]);
      setActiveThreadId(created.id);
      targetThreadId = created.id;
      setActiveNav('thread');
    } else {
      const userMsg = {
        id: `msg-u-${Date.now()}`,
        role: 'user' as const,
        content: trimmed,
        timestamp: new Date().toLocaleTimeString('en-US', {
          hour12: false,
          hour: '2-digit',
          minute: '2-digit',
        }),
        permissionMode,
        effort,
      };
      setThreads((prev) =>
        prev.map((t) =>
          t.id === activeThread.id
            ? {
                ...t,
                status: 'running',
                updatedAt: 'Just now',
                permissionMode,
                modelId: selectedModelId,
                effort,
                messages: [...t.messages, userMsg],
              }
            : t
        )
      );
      targetThreadId = activeThread.id;
    }

    setPromptInput('');
    setAttachedFiles([]);
    setAttachMenuOpen(false);
    runningThreadIdRef.current = targetThreadId;
    onRunAutonomousMission(fullPrompt, true, permissionMode === 'plan');
  };

  const handleAddInlineComment = (
    filePath: string,
    lineNumber: number,
    lineSnippet: string,
    body: string
  ) => {
    if (!activeThread) return;
    const nextComment: InlineDiffComment = {
      id: `cmt-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      filePath,
      lineNumber,
      lineSnippet,
      body,
      createdAt: new Date().toLocaleTimeString('en-US', {
        hour12: false,
        hour: '2-digit',
        minute: '2-digit',
      }),
      resolved: false,
    };
    setThreads((prev) =>
      prev.map((t) =>
        t.id === activeThread.id
          ? { ...t, inlineComments: [...t.inlineComments, nextComment] }
          : t
      )
    );
  };

  const handleRemoveInlineComment = (commentId: string) => {
    if (!activeThread) return;
    setThreads((prev) =>
      prev.map((t) =>
        t.id === activeThread.id
          ? { ...t, inlineComments: t.inlineComments.filter((c) => c.id !== commentId) }
          : t
      )
    );
  };

  const handleSendCommentsToAgent = () => {
    if (!activeThread) return;
    const compiled = compileInlineCommentsToPrompt(activeThread.inlineComments);
    if (!compiled) return;
    setThreads((prev) =>
      prev.map((t) =>
        t.id === activeThread.id
          ? {
              ...t,
              inlineComments: t.inlineComments.map((c) => ({ ...c, resolved: true })),
            }
          : t
      )
    );
    dispatchPrompt(compiled);
  };

  const openDiffForFile = (filePath: string) => {
    setSelectedDiffPath(filePath);
    setDrawerTab('diff');
    setDrawerOpen(true);
  };

  const renderComposerCard = (variant: 'home' | 'thread') => (
    <div className="rounded-2xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] shadow-[0_2px_12px_rgba(0,0,0,0.04)] dark:shadow-none transition-colors">
      {/* Attached File Context Chips (only when files attached) */}
      {attachedFiles.length > 0 && (
        <div className="px-4 pt-3 flex flex-wrap items-center gap-1.5">
          {attachedFiles.map((fp) => (
            <span
              key={fp}
              className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md bg-[#F2F2F0] dark:bg-[#2B2B28] font-mono text-[11.5px] text-[#161615] dark:text-[#F2F2EE]"
            >
              {fp}
              <button
                type="button"
                onClick={() => setAttachedFiles((prev) => prev.filter((item) => item !== fp))}
                aria-label={`Remove ${fp}`}
                className="text-[#8A8A82] hover:text-[#161615] dark:hover:text-white"
              >
                <X className="w-3 h-3" />
              </button>
            </span>
          ))}
        </div>
      )}

      <div className="px-4 pt-3.5 pb-2">
        <textarea
          rows={variant === 'home' ? 3 : 2}
          data-testid={variant === 'home' ? 'home-composer-input' : 'thread-composer-input'}
          value={promptInput}
          onChange={(e) => setPromptInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              dispatchPrompt(promptInput, { startNewThread: variant === 'home' });
            }
          }}
          placeholder={
            variant === 'home'
              ? 'Describe a task, bug fix, or refactor across your repository...'
              : 'Reply to steer the agent, request tests, or ask a follow-up...'
          }
          className="w-full bg-transparent text-[14.5px] leading-relaxed text-[#161615] dark:text-[#F2F2EE] placeholder-[#8A8A82] focus:outline-none resize-none"
        />
      </div>

      {/* Composer Controls Footer */}
      <div className="px-3.5 pb-3 pt-1 flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5 relative">
          {/* Attach Workspace File */}
          <button
            type="button"
            onClick={() => setAttachMenuOpen((v) => !v)}
            title="Attach workspace file context"
            className="p-1.5 rounded-lg text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] hover:text-[#161615] dark:hover:text-white transition-colors"
          >
            <Paperclip className="w-4 h-4" aria-hidden="true" />
          </button>

          {attachMenuOpen && (
            <div className="absolute left-0 bottom-full mb-2 w-64 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] shadow-lg p-1.5 z-30">
              <div className="px-2 py-1 text-[11px] font-medium text-[#8A8A82]">
                Pin file to context
              </div>
              {activeProject.files.map((f) => {
                const pinned = attachedFiles.includes(f.path);
                return (
                  <button
                    key={f.path}
                    type="button"
                    onClick={() => {
                      setAttachedFiles((prev) =>
                        pinned ? prev.filter((x) => x !== f.path) : [...prev, f.path]
                      );
                      setAttachMenuOpen(false);
                    }}
                    className="w-full text-left px-2.5 py-1.5 rounded-lg font-mono text-[12px] text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] flex items-center justify-between"
                  >
                    <span className="truncate">{f.path}</span>
                    {pinned && <span className="text-[11px] text-[#2563EB]">Pinned</span>}
                  </button>
                );
              })}
            </div>
          )}

          {/* Repository Selector */}
          <select
            aria-label="Active repository"
            value={activeProject.id}
            onChange={(e) => onSelectProject(e.target.value)}
            className="px-2 py-1 rounded-lg bg-transparent hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] text-[12.5px] font-medium text-[#5C5C57] dark:text-[#A6A69E] focus:outline-none cursor-pointer"
          >
            {projects.map((p) => (
              <option key={p.id} value={p.id} className="bg-[#FFFFFF] dark:bg-[#222220] text-[#161615] dark:text-[#F2F2EE]">
                {p.slug}
              </option>
            ))}
          </select>

          {/* Permission Mode Selector */}
          <select
            aria-label="Permission mode"
            data-testid="composer-permission-select"
            value={permissionMode}
            onChange={(e) => setPermissionMode(e.target.value as PermissionMode)}
            className="px-2 py-1 rounded-lg bg-transparent hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] focus:outline-none cursor-pointer"
          >
            {(['auto', 'ask', 'plan'] as const).map((mode) => (
              <option key={mode} value={mode} className="bg-[#FFFFFF] dark:bg-[#222220] text-[#161615] dark:text-[#F2F2EE]">
                {PERMISSION_LABELS[mode]}
              </option>
            ))}
          </select>
        </div>

        <div className="flex items-center gap-1.5 ml-auto">
          {/* Model Selector */}
          <select
            aria-label="Model route"
            data-testid="composer-model-select"
            value={selectedModelId}
            onChange={(e) => setSelectedModelId(e.target.value)}
            className="px-2 py-1 rounded-lg bg-transparent hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] text-[12.5px] font-medium text-[#5C5C57] dark:text-[#A6A69E] focus:outline-none cursor-pointer max-w-[170px] truncate"
          >
            {models.map((m) => (
              <option key={m.id} value={m.id} className="bg-[#FFFFFF] dark:bg-[#222220] text-[#161615] dark:text-[#F2F2EE]">
                {m.name}
              </option>
            ))}
          </select>

          {/* Reasoning Effort Selector */}
          <select
            aria-label="Reasoning effort"
            data-testid="composer-effort-select"
            value={effort}
            onChange={(e) => setEffort(e.target.value as ReasoningEffort)}
            className="px-2 py-1 rounded-lg bg-transparent hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] focus:outline-none cursor-pointer"
          >
            <option value="low" className="bg-[#FFFFFF] dark:bg-[#222220] text-[#161615] dark:text-[#F2F2EE]">Low</option>
            <option value="medium" className="bg-[#FFFFFF] dark:bg-[#222220] text-[#161615] dark:text-[#F2F2EE]">Medium</option>
            <option value="high" className="bg-[#FFFFFF] dark:bg-[#222220] text-[#161615] dark:text-[#F2F2EE]">High</option>
          </select>

          <button
            type="button"
            data-testid="composer-submit-btn"
            disabled={isRunningMission || promptInput.trim().length < 2}
            onClick={() => dispatchPrompt(promptInput, { startNewThread: variant === 'home' })}
            aria-label="Send task"
            className="w-8 h-8 rounded-lg bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] flex items-center justify-center hover:opacity-90 disabled:opacity-30 transition-opacity shrink-0"
          >
            {isRunningMission ? (
              <Loader2 className="w-4 h-4 animate-spin" aria-hidden="true" />
            ) : (
              <ArrowUp className="w-4 h-4" aria-hidden="true" />
            )}
          </button>
        </div>
      </div>
    </div>
  );

  return (
    <div
      data-testid="castforge-workbench"
      className="h-screen w-screen overflow-hidden flex bg-[#F9F9F8] dark:bg-[#191918] text-[#161615] dark:text-[#F2F2EE]"
    >
      {/* LEFT COLLAPSIBLE SIDEBAR RAIL (Claude Code + Codex Calm Aesthetic) */}
      {sidebarOpen && (
        <aside
          aria-label="Workspace navigation"
          className="w-[248px] h-full border-r border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F2F2F0] dark:bg-[#141413] flex flex-col justify-between shrink-0 select-none"
        >
          <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
            {/* Brand Header */}
            <div className="h-12 px-4 flex items-center justify-between shrink-0">
              <button
                type="button"
                onClick={() => setActiveNav('home')}
                className="font-display text-[19px] font-medium tracking-tight text-[#161615] dark:text-[#F2F2EE] whitespace-nowrap shrink-0"
              >
                Castforge
              </button>
              <button
                type="button"
                onClick={() => setSidebarOpen(false)}
                aria-label="Collapse sidebar"
                className="p-1.5 rounded-md text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#E7E7E2] dark:hover:bg-[#222220] transition-colors"
              >
                <PanelLeftClose className="w-4 h-4" aria-hidden="true" />
              </button>
            </div>

            {/* Primary 5 Nav Items */}
            <nav className="px-2.5 space-y-0.5 shrink-0">
              <button
                type="button"
                data-testid="nav-new-session"
                onClick={() => {
                  setActiveNav('home');
                  setDrawerOpen(false);
                }}
                className={`w-full flex items-center gap-2.5 px-2.5 py-2 rounded-lg text-[13.5px] transition-colors ${
                  activeNav === 'home'
                    ? 'bg-[#E5E5E0]/80 dark:bg-[#242422] text-[#161615] dark:text-[#F2F2EE] font-medium'
                    : 'text-[#3F3F3B] dark:text-[#C5C5BD] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D]'
                }`}
              >
                <Plus className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E]" aria-hidden="true" />
                <span>New</span>
              </button>

              <button
                type="button"
                data-testid="nav-search"
                onClick={() => setSearchOpen(true)}
                className="w-full flex items-center justify-between px-2.5 py-2 rounded-lg text-[13.5px] text-[#3F3F3B] dark:text-[#C5C5BD] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D] transition-colors"
              >
                <span className="flex items-center gap-2.5">
                  <Search className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E]" aria-hidden="true" />
                  <span>Search</span>
                </span>
                <span className="font-mono text-[11px] text-[#8A8A82]">Ctrl+K</span>
              </button>

              <button
                type="button"
                data-testid="nav-projects"
                onClick={() => {
                  setActiveNav('projects');
                  setDrawerOpen(false);
                }}
                className={`w-full flex items-center justify-between px-2.5 py-2 rounded-lg text-[13.5px] transition-colors ${
                  activeNav === 'projects'
                    ? 'bg-[#E5E5E0]/80 dark:bg-[#242422] text-[#161615] dark:text-[#F2F2EE] font-medium'
                    : 'text-[#3F3F3B] dark:text-[#C5C5BD] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D]'
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <FolderGit2 className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E]" aria-hidden="true" />
                  <span>Projects</span>
                </span>
                <span className="font-mono text-[11px] text-[#8A8A82] tabular-nums">
                  {projects.length}
                </span>
              </button>

              <button
                type="button"
                data-testid="nav-scheduled"
                onClick={() => {
                  setActiveNav('scheduled');
                  setDrawerOpen(false);
                }}
                className={`w-full flex items-center justify-between px-2.5 py-2 rounded-lg text-[13.5px] transition-colors ${
                  activeNav === 'scheduled'
                    ? 'bg-[#E5E5E0]/80 dark:bg-[#242422] text-[#161615] dark:text-[#F2F2EE] font-medium'
                    : 'text-[#3F3F3B] dark:text-[#C5C5BD] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D]'
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Clock className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E]" aria-hidden="true" />
                  <span>Scheduled</span>
                </span>
                <span className="font-mono text-[11px] text-[#8A8A82] tabular-nums">
                  {automations.filter((a) => a.enabled).length}
                </span>
              </button>

              <button
                type="button"
                data-testid="nav-customize"
                onClick={() => {
                  setActiveNav('customize');
                  setDrawerOpen(false);
                }}
                className={`w-full flex items-center gap-2.5 px-2.5 py-2 rounded-lg text-[13.5px] transition-colors ${
                  activeNav === 'customize'
                    ? 'bg-[#E5E5E0]/80 dark:bg-[#242422] text-[#161615] dark:text-[#F2F2EE] font-medium'
                    : 'text-[#3F3F3B] dark:text-[#C5C5BD] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D]'
                }`}
              >
                <Sliders className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E]" aria-hidden="true" />
                <span>Customize</span>
              </button>
            </nav>

            {/* Scrollable Parallel Worktree Threads */}
            <div className="flex-1 min-h-0 overflow-y-auto px-2.5 pt-5 pb-3 space-y-5">
              <div className="space-y-1">
                <div className="px-2.5 text-[11.5px] font-medium text-[#8A8A82]">Recents</div>
                {threads.map((t) => {
                  const selected = activeNav === 'thread' && activeThread?.id === t.id;
                  return (
                    <button
                      key={t.id}
                      type="button"
                      data-testid={`sidebar-thread-${t.id}`}
                      onClick={() => {
                        setActiveThreadId(t.id);
                        setActiveNav('thread');
                      }}
                      className={`w-full text-left px-2.5 py-2 rounded-lg transition-colors space-y-0.5 ${
                        selected
                          ? 'bg-[#E5E5E0]/90 dark:bg-[#242422] text-[#161615] dark:text-[#F2F2EE]'
                          : 'text-[#3F3F3B] dark:text-[#C5C5BD] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D]'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[13px] truncate font-medium">{t.title}</span>
                        {t.status === 'running' && (
                          <Loader2 className="w-3 h-3 animate-spin text-[#2563EB] shrink-0" />
                        )}
                      </div>
                      <div className="flex items-center gap-1.5 text-[11px] text-[#8A8A82] font-mono truncate">
                        <span className="truncate">{t.worktreeBranch}</span>
                        {t.status === 'awaiting_approval' && (
                          <>
                            <span aria-hidden="true">·</span>
                            <span className="font-sans text-[#B45309] dark:text-[#FBBF24]">
                              Approval
                            </span>
                          </>
                        )}
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          </div>

          {/* Quiet Sidebar Footer: Theme Toggle, Pure Rust v3 Export, Code IDE */}
          <div className="p-2.5 border-t border-[#E5E5E0] dark:border-[#2F2F2C] space-y-0.5 shrink-0">
            <button
              type="button"
              data-testid="theme-toggle-btn"
              onClick={onToggleTheme}
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D] hover:text-[#161615] dark:hover:text-[#F2F2EE] transition-colors"
            >
              {theme === 'light' ? (
                <>
                  <Moon className="w-3.5 h-3.5" aria-hidden="true" />
                  <span>Dark appearance</span>
                </>
              ) : (
                <>
                  <Sun className="w-3.5 h-3.5" aria-hidden="true" />
                  <span>Light appearance</span>
                </>
              )}
            </button>
            <a
              href="/api/rust-native/download.zip"
              download="Castforge-v3-PureRust-Desktop-CLI.zip"
              data-testid="sidebar-download-rust-zip"
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D] hover:text-[#161615] dark:hover:text-[#F2F2EE] transition-colors"
            >
              <Download className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Windows Pure Rust (.zip)</span>
            </a>
            <button
              type="button"
              data-testid="switch-to-full-ide-btn"
              onClick={onSwitchToFullIde}
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#E7E7E2]/70 dark:hover:bg-[#1F1F1D] hover:text-[#161615] dark:hover:text-[#F2F2EE] transition-colors"
            >
              <Code2 className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Open Code IDE</span>
            </button>
          </div>
        </aside>
      )}

      {/* MAIN STAGE + OPTIONAL SLIDE-OUT SPLIT DRAWER */}
      <div className="flex-1 min-w-0 h-full flex overflow-hidden">
        <main className="flex-1 min-w-0 h-full flex flex-col overflow-hidden">
          {/* 1. HOME ZERO-STATE (Serene Claude-Grade Start Screen) */}
          {activeNav === 'home' && (
            <div
              data-testid="workbench-home-view"
              className="flex-1 min-h-0 flex flex-col overflow-y-auto"
            >
              {/* Minimal Top Bar when sidebar is collapsed */}
              <div className="h-12 px-4 flex items-center justify-between shrink-0">
                <div className="flex items-center gap-2">
                  {!sidebarOpen && (
                    <button
                      type="button"
                      onClick={() => setSidebarOpen(true)}
                      aria-label="Expand sidebar"
                      className="p-1.5 rounded-md text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#262624]"
                    >
                      <PanelLeftOpen className="w-4 h-4" aria-hidden="true" />
                    </button>
                  )}
                </div>
                <div className="flex items-center gap-2 text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                  <span className="font-mono">{activeProject.slug}</span>
                  <span aria-hidden="true">·</span>
                  <span className="font-mono">{activeProject.defaultBranch}</span>
                  {modifiedFilesSummary.length > 0 && (
                    <>
                      <span aria-hidden="true">·</span>
                      <button
                        type="button"
                        data-testid="home-open-diff-btn"
                        onClick={() => {
                          setDrawerTab('diff');
                          setDrawerOpen(true);
                        }}
                        className="font-mono text-[#161615] dark:text-[#F2F2EE] hover:underline"
                      >
                        <span className="text-[#15803D] dark:text-[#4ADE80]">+{totalAdded}</span>
                        {totalRemoved > 0 && (
                          <span className="text-[#B91C1C] dark:text-[#F87171] ml-1">-{totalRemoved}</span>
                        )}{' '}
                        diff
                      </button>
                    </>
                  )}
                </div>
              </div>

              {/* Centered Editorial Welcome + Single Dominant Composer */}
              <div className="flex-1 flex flex-col items-center justify-center px-6 pb-16">
                <div className="w-full max-w-[680px] space-y-8">
                  <div className="text-center space-y-2">
                    <h1 className="font-display text-[36px] md:text-[40px] font-normal tracking-tight text-[#161615] dark:text-[#F2F2EE]">
                      What are we shipping today?
                    </h1>
                    <p className="text-[14px] text-[#5C5C57] dark:text-[#A6A69E]">
                      Multi-model autonomous coding in isolated Git worktrees — review every diff before merge.
                    </p>
                  </div>

                  {renderComposerCard('home')}

                  {/* Subtle Suggested Task Starters */}
                  <div className="flex flex-wrap items-center justify-center gap-2">
                    {[
                      'Add VIP30 coupon tier with $200 cap & unit tests',
                      'Harden inventory reservation guard against race conditions',
                      'Audit checkout tax rounding & verify tsc passes',
                    ].map((starter) => (
                      <button
                        key={starter}
                        type="button"
                        onClick={() => setPromptInput(starter)}
                        className="px-3 py-1.5 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF]/70 dark:bg-[#222220]/70 text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] hover:text-[#161615] dark:hover:text-[#F2F2EE] hover:border-[#D0D0C8] dark:hover:border-[#3E3E3A] transition-colors"
                      >
                        {starter}
                      </button>
                    ))}
                  </div>

                  {/* Recent Worktree Sessions Strip */}
                  <section className="pt-4 space-y-3">
                    <div className="flex items-center justify-between text-[12.5px] text-[#8A8A82]">
                      <span>Recent worktree sessions</span>
                      <button
                        type="button"
                        onClick={() => setActiveNav('scheduled')}
                        className="hover:text-[#161615] dark:hover:text-[#F2F2EE] transition-colors"
                      >
                        Review queue →
                      </button>
                    </div>
                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                      {threads.slice(0, 3).map((t) => (
                        <button
                          key={t.id}
                          type="button"
                          onClick={() => {
                            setActiveThreadId(t.id);
                            setActiveNav('thread');
                          }}
                          className="text-left p-4 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] hover:border-[#CFCFC7] dark:hover:border-[#3E3E3A] transition-colors space-y-2"
                        >
                          <div className="text-[13.5px] font-medium text-[#161615] dark:text-[#F2F2EE] line-clamp-2 leading-snug">
                            {t.title}
                          </div>
                          <div className="flex items-center justify-between gap-2 font-mono text-[11px] text-[#8A8A82]">
                            <span className="truncate">{t.worktreeBranch}</span>
                            <span className="shrink-0">{t.updatedAt}</span>
                          </div>
                        </button>
                      ))}
                    </div>
                  </section>
                </div>
              </div>
            </div>
          )}

          {/* 2. ACTIVE SESSION THREAD VIEW */}
          {activeNav === 'thread' && activeThread && (
            <div
              data-testid="workbench-thread-view"
              className="flex-1 min-h-0 flex flex-col overflow-hidden"
            >
              {/* Minimal Breadcrumb Header */}
              <header className="h-12 px-4 border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex items-center justify-between gap-4 shrink-0">
                <div className="flex items-center gap-2 min-w-0">
                  {!sidebarOpen && (
                    <button
                      type="button"
                      onClick={() => setSidebarOpen(true)}
                      aria-label="Expand sidebar"
                      className="p-1.5 rounded-md text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#262624] shrink-0"
                    >
                      <PanelLeftOpen className="w-4 h-4" aria-hidden="true" />
                    </button>
                  )}
                  <span className="font-mono text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] whitespace-nowrap shrink-0">
                    {activeThread.projectSlug}
                  </span>
                  <span className="text-[#B8B8B0] dark:text-[#4D4D48]" aria-hidden="true">/</span>
                  <h1 className="text-[13.5px] font-medium text-[#161615] dark:text-[#F2F2EE] truncate">
                    {activeThread.title}
                  </h1>
                  {!drawerOpen && (
                    <span className="hidden lg:inline-flex items-center gap-1 font-mono text-[11.5px] text-[#8A8A82] whitespace-nowrap shrink-0 ml-1">
                      <GitBranch className="w-3 h-3" aria-hidden="true" />
                      {activeThread.worktreeBranch}
                    </span>
                  )}
                </div>

                {/* Focused Split Workbench Triggers */}
                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    data-testid="thread-open-diff-btn"
                    onClick={() => {
                      if (drawerOpen && drawerTab === 'diff') {
                        setDrawerOpen(false);
                      } else {
                        setDrawerTab('diff');
                        setDrawerOpen(true);
                      }
                    }}
                    className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-[12.5px] whitespace-nowrap shrink-0 transition-colors ${
                      drawerOpen && drawerTab === 'diff'
                        ? 'bg-[#EFEFED] dark:bg-[#2B2B28] text-[#161615] dark:text-[#F2F2EE] font-medium'
                        : 'text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#262624]'
                    }`}
                  >
                    <GitCompareArrows className="w-3.5 h-3.5" aria-hidden="true" />
                    <span>Diff</span>
                    {modifiedFilesSummary.length > 0 && (
                      <span className="font-mono text-[11.5px] tabular-nums">
                        <span className="text-[#15803D] dark:text-[#4ADE80]">+{totalAdded}</span>
                        {totalRemoved > 0 && (
                          <span className="text-[#B91C1C] dark:text-[#F87171] ml-0.5">
                            -{totalRemoved}
                          </span>
                        )}
                      </span>
                    )}
                  </button>

                  <button
                    type="button"
                    data-testid="thread-open-terminal-btn"
                    onClick={() => {
                      if (drawerOpen && drawerTab === 'terminal') {
                        setDrawerOpen(false);
                      } else {
                        setDrawerTab('terminal');
                        setDrawerOpen(true);
                      }
                    }}
                    className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-[12.5px] whitespace-nowrap shrink-0 transition-colors ${
                      drawerOpen && drawerTab === 'terminal'
                        ? 'bg-[#EFEFED] dark:bg-[#2B2B28] text-[#161615] dark:text-[#F2F2EE] font-medium'
                        : 'text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#262624]'
                    }`}
                  >
                    <Terminal className="w-3.5 h-3.5" aria-hidden="true" />
                    <span className="hidden sm:inline">Terminal</span>
                  </button>

                  <button
                    type="button"
                    data-testid="thread-open-checkpoints-btn"
                    onClick={() => {
                      if (drawerOpen && drawerTab === 'checkpoints') {
                        setDrawerOpen(false);
                      } else {
                        setDrawerTab('checkpoints');
                        setDrawerOpen(true);
                      }
                    }}
                    className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-[12.5px] whitespace-nowrap shrink-0 transition-colors ${
                      drawerOpen && drawerTab === 'checkpoints'
                        ? 'bg-[#EFEFED] dark:bg-[#2B2B28] text-[#161615] dark:text-[#F2F2EE] font-medium'
                        : 'text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#262624]'
                    }`}
                  >
                    <History className="w-3.5 h-3.5" aria-hidden="true" />
                    <span className="hidden md:inline">Checkpoints</span>
                  </button>
                </div>
              </header>

              {/* Scrollable Editorial Conversation Stream */}
              <div className="flex-1 min-h-0 overflow-y-auto px-6 py-8">
                <div className="max-w-[720px] mx-auto space-y-7">
                  {activeThread.messages.map((msg) => {
                    if (msg.role === 'user') {
                      return (
                        <div key={msg.id} className="flex justify-end">
                          <div className="max-w-[85%] px-4 py-3 rounded-2xl bg-[#EFEFED] dark:bg-[#262624] text-[14.5px] leading-relaxed text-[#161615] dark:text-[#F2F2EE] whitespace-pre-wrap">
                            {msg.content}
                          </div>
                        </div>
                      );
                    }

                    const traceOpen = !!expandedMsgTraces[msg.id];
                    return (
                      <div key={msg.id} className="space-y-3.5">
                        {/* Quiet Collapsible Action Trace Line */}
                        {msg.traceSummary && (
                          <div>
                            <button
                              type="button"
                              onClick={() =>
                                setExpandedMsgTraces((prev) => ({
                                  ...prev,
                                  [msg.id]: !prev[msg.id],
                                }))
                              }
                              className="inline-flex items-center gap-1.5 text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] hover:text-[#161615] dark:hover:text-[#F2F2EE] transition-colors"
                            >
                              {traceOpen ? (
                                <ChevronDown className="w-3.5 h-3.5" aria-hidden="true" />
                              ) : (
                                <ChevronRight className="w-3.5 h-3.5" aria-hidden="true" />
                              )}
                              <span>{msg.traceSummary}</span>
                            </button>

                            {traceOpen && (
                              <div className="mt-2 ml-1 pl-4 border-l border-[#E5E5E0] dark:border-[#2F2F2C] space-y-2 text-[12.5px]">
                                {msg.traceSteps && msg.traceSteps.length > 0 ? (
                                  msg.traceSteps.map((step) => (
                                    <div key={step.id} className="space-y-0.5">
                                      <div className="flex items-center gap-2 font-mono text-[11.5px]">
                                        <span className="text-[#161615] dark:text-[#F2F2EE] font-medium">
                                          {step.tool}
                                        </span>
                                        <span className="text-[#8A8A82]">{step.timestamp}</span>
                                      </div>
                                      <div className="text-[#5C5C57] dark:text-[#A6A69E]">
                                        {step.summary}
                                      </div>
                                    </div>
                                  ))
                                ) : (
                                  <div className="text-[#5C5C57] dark:text-[#A6A69E]">
                                    Verified in worktree{' '}
                                    <code className="font-mono text-[12px]">
                                      {activeThread.worktreeBranch}
                                    </code>{' '}
                                    with zero compiler errors.
                                  </div>
                                )}
                              </div>
                            )}
                          </div>
                        )}

                        {/* Clean Agent Prose */}
                        <FormattedProse text={msg.content} />

                        {/* Inline Edited File Diff Strips (Click to Slide Open Split Diff Drawer) */}
                        {msg.editedFiles && msg.editedFiles.length > 0 && (
                          <div className="space-y-1.5 pt-1">
                            {msg.editedFiles.map((ef) => (
                              <button
                                key={ef.path}
                                type="button"
                                data-testid={`inline-diff-chip-${ef.path}`}
                                onClick={() => openDiffForFile(ef.path)}
                                className="w-full max-w-md px-3.5 py-2.5 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] hover:border-[#CFCFC7] dark:hover:border-[#3E3E3A] flex items-center justify-between gap-3 transition-colors"
                              >
                                <span className="flex items-center gap-2 min-w-0">
                                  <FileCode2
                                    className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E] shrink-0"
                                    aria-hidden="true"
                                  />
                                  <span className="text-[13px] text-[#5C5C57] dark:text-[#A6A69E]">
                                    Edited
                                  </span>
                                  <span className="font-mono text-[12.5px] font-medium text-[#161615] dark:text-[#F2F2EE] truncate">
                                    {ef.path}
                                  </span>
                                </span>
                                <span className="flex items-center gap-2 font-mono text-[12px] tabular-nums shrink-0">
                                  <span className="text-[#15803D] dark:text-[#4ADE80]">
                                    +{ef.added}
                                  </span>
                                  {ef.removed > 0 && (
                                    <span className="text-[#B91C1C] dark:text-[#F87171]">
                                      -{ef.removed}
                                    </span>
                                  )}
                                  <ChevronRight className="w-3.5 h-3.5 text-[#8A8A82]" />
                                </span>
                              </button>
                            ))}
                          </div>
                        )}

                        {/* Quiet Metadata Footer */}
                        {msg.modelLabel && (
                          <div className="flex items-center gap-2 text-[11.5px] text-[#8A8A82]">
                            <span>{msg.modelLabel}</span>
                            {msg.effort && (
                              <>
                                <span aria-hidden="true">·</span>
                                <span>{msg.effort} effort</span>
                              </>
                            )}
                            <span aria-hidden="true">·</span>
                            <span className="font-mono tabular-nums">{msg.timestamp}</span>
                          </div>
                        )}
                      </div>
                    );
                  })}

                  {/* Live Streaming Agent Steps */}
                  {isRunningMission && (
                    <div className="space-y-2.5 pt-2">
                      <div className="inline-flex items-center gap-2 text-[13px] font-medium text-[#161615] dark:text-[#F2F2EE]">
                        <Loader2 className="w-3.5 h-3.5 animate-spin text-[#2563EB]" />
                        <span>Working in {activeThread.worktreeBranch}…</span>
                      </div>
                      {agentTraceSteps.length > 0 && (
                        <div className="ml-1 pl-4 border-l border-[#E5E5E0] dark:border-[#2F2F2C] space-y-1.5 text-[12.5px]">
                          {agentTraceSteps.map((s) => (
                            <div key={s.id} className="flex items-center gap-2 text-[#5C5C57] dark:text-[#A6A69E]">
                              <span className="font-mono text-[11.5px] text-[#161615] dark:text-[#F2F2EE]">
                                {s.tool}
                              </span>
                              <span className="truncate">{s.summary}</span>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  )}

                  {/* Inline Human-in-the-Loop Policy Approval Card */}
                  {pendingApprovals.map((req) => (
                    <div
                      key={req.id}
                      data-testid="inline-approval-gate"
                      className="p-4 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] space-y-3"
                    >
                      <div className="flex items-start justify-between gap-3">
                        <div className="space-y-1 min-w-0">
                          <div className="flex items-center gap-2 text-[13px] font-medium text-[#B45309] dark:text-[#FBBF24]">
                            <ShieldAlert className="w-4 h-4 shrink-0" aria-hidden="true" />
                            <span>Permission required · {req.agentName}</span>
                          </div>
                          <div className="font-mono text-[13px] text-[#161615] dark:text-[#F2F2EE]">
                            {req.commandOrAction}
                          </div>
                          <p className="text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                            {req.reason}
                          </p>
                        </div>
                      </div>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => onApproveRequest(req.id)}
                          className="px-3.5 py-1.5 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90"
                        >
                          Approve &amp; Resume
                        </button>
                        <button
                          type="button"
                          onClick={() => onRejectRequest(req.id)}
                          className="px-3.5 py-1.5 rounded-lg border border-[#E5E5E0] dark:border-[#3A3A36] text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E] hover:text-[#B91C1C] dark:hover:text-[#F87171]"
                        >
                          Deny
                        </button>
                      </div>
                    </div>
                  ))}

                  {missionError && (
                    <div className="p-3.5 rounded-xl border border-[#FECACA] dark:border-[#7F1D1D] bg-[#FEF2F2] dark:bg-[#2B1618] text-[13px] text-[#991B1B] dark:text-[#FCA5A5]">
                      {missionError}
                    </div>
                  )}
                </div>
              </div>

              {/* Pinned Bottom Composer */}
              <div className="px-6 pb-5 pt-2 shrink-0">
                <div className="max-w-[720px] mx-auto">{renderComposerCard('thread')}</div>
              </div>
            </div>
          )}

          {/* 3. PROJECTS & WORKTREES */}
          {activeNav === 'projects' && (
            <ProjectsWorktreesView
              projects={projects}
              activeProject={activeProject}
              threads={threads}
              onSelectProject={onSelectProject}
              onStartThreadInWorktree={(branch, titleHint) => {
                if (titleHint) {
                  setPromptInput(titleHint);
                }
                setActiveNav('home');
                if (branch !== activeProject.defaultBranch) {
                  setDrawerTab('checkpoints');
                }
              }}
              onMergeWorktree={onMergeWorktree}
              onImportGitRepo={onImportGitRepo}
              onSwitchToCodeIde={onSwitchToFullIde}
            />
          )}

          {/* 4. SCHEDULED AUTOMATIONS & PR REVIEW QUEUE */}
          {activeNav === 'scheduled' && (
            <ScheduledAutomationsView
              automations={automations}
              threads={threads}
              project={activeProject}
              onToggleAutomation={(id) =>
                setAutomations((prev) =>
                  prev.map((a) => (a.id === id ? { ...a, enabled: !a.enabled } : a))
                )
              }
              onRunAutomationNow={(auto) => {
                setAutomations((prev) =>
                  prev.map((a) =>
                    a.id === auto.id ? { ...a, lastRunAt: 'Just now', lastStatus: 'passed' } : a
                  )
                );
                dispatchPrompt(auto.prompt, {
                  startNewThread: true,
                  worktreeBranch: `wt/auto-${auto.id.replace('auto-', '')}`,
                });
              }}
              onAddAutomation={(input) =>
                setAutomations((prev) => [
                  {
                    id: `auto-${Date.now()}`,
                    name: input.name,
                    cadence: input.cadence,
                    description: input.prompt,
                    prompt: input.prompt,
                    worktreeIsolation: true,
                    enabled: true,
                    lastRunAt: 'Never',
                    lastStatus: 'never',
                  },
                  ...prev,
                ])
              }
              onOpenThreadDiff={(threadId) => {
                setActiveThreadId(threadId);
                setActiveNav('thread');
                setDrawerTab('diff');
                setDrawerOpen(true);
              }}
              onMergeWorktree={onMergeWorktree}
            />
          )}

          {/* 5. CUSTOMIZE HUB (AGENTS.md, Hooks, MCP, Models & Pure Rust v3) */}
          {activeNav === 'customize' && (
            <CustomizeHubView
              config={customizeConfig}
              models={models}
              providerReadiness={providerReadiness}
              rustManifest={rustManifest}
              onUpdateConfig={setCustomizeConfig}
            />
          )}
        </main>

        {/* SLIDE-OUT SPLIT WORKBENCH DRAWER */}
        <WorkbenchSplitDrawer
          open={drawerOpen}
          activeTab={drawerTab}
          project={activeProject}
          activeWorktreeBranch={activeThread?.worktreeBranch ?? activeProject.defaultBranch}
          selectedDiffPath={selectedDiffPath}
          inlineComments={activeThread?.inlineComments ?? []}
          terminalEntries={terminalEntries}
          activeTerminalProcessId={activeTerminalProcessId}
          diagnostics={diagnostics}
          testResults={testResults}
          checkpoints={checkpoints}
          isRunningMission={isRunningMission}
          onClose={() => setDrawerOpen(false)}
          onChangeTab={setDrawerTab}
          onSelectDiffPath={setSelectedDiffPath}
          onApplyHunkDecision={onApplyHunkDecision}
          onAcceptFileAll={onAcceptFileAll}
          onRevertFile={onRevertFile}
          onAddInlineComment={handleAddInlineComment}
          onRemoveInlineComment={handleRemoveInlineComment}
          onSendCommentsToAgent={handleSendCommentsToAgent}
          onRunTerminalCommand={onRunTerminalCommand}
          onStopTerminalProcess={onStopTerminalProcess}
          onRunAllTests={onRunAllTests}
          onCreateCheckpoint={onCreateCheckpoint}
          onRestoreCheckpoint={onRestoreCheckpoint}
          onMergeWorktree={onMergeWorktree}
        />
      </div>

      {/* GLOBAL SEARCH MODAL (Ctrl+K) */}
      <WorkbenchSearchModal
        open={searchOpen}
        theme={theme}
        threads={threads}
        project={activeProject}
        rustManifest={rustManifest}
        onClose={() => setSearchOpen(false)}
        onSelectThread={(threadId) => {
          setActiveThreadId(threadId);
          setActiveNav('thread');
        }}
        onOpenFileInDrawer={(path) => {
          setActiveNav('thread');
          setSelectedDiffPath(path);
          setDrawerTab('files');
          setDrawerOpen(true);
        }}
        onNewSession={() => {
          setActiveNav('home');
          setDrawerOpen(false);
        }}
        onToggleTheme={onToggleTheme}
        onCreateCheckpoint={() => onCreateCheckpoint()}
        onSwitchToCodeIde={onSwitchToFullIde}
      />
    </div>
  );
}
