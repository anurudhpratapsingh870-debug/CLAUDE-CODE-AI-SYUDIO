import { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronRight,
  Code2,
  Columns2,
  ExternalLink,
  Eye,
  FileCode2,
  GitBranch,
  GitMerge,
  Globe,
  History,
  Loader2,
  Monitor,
  Network,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  Send,
  ShieldAlert,
  Smartphone,
  Sparkles,
  Square,
  Tablet,
  Terminal,
  X,
  XCircle,
} from 'lucide-react';
import type {
  AgentTraceStep,
  AuditEvent,
  DiagnosticItem,
  ModelProfile,
  ProjectWorkspace,
  RoutingRule,
  SandboxConfig,
  TerminalEntry,
  TestCaseResult,
  WebSearchResult,
} from '../types/platform';
import {
  extractSymbols,
  searchWorkspace,
} from '../engine/codeIntelligence';
import { getReadyTasks } from '../engine/orchestrator';
import {
  MonacoCodeEditor,
  MonacoDiffView,
  type EditorJumpTarget,
  type EditorSelectionRange,
} from './MonacoCodeEditor';
import { DiffHunkToolbar } from './DiffHunkToolbar';
import { InlineEditBar, type InlineEditProposal } from './InlineEditBar';
import { AgentToolTimeline, CheckpointsPanel } from './AgentTimelinePanel';
import { FileTreeExplorer } from './FileTreeExplorer';
import type { ExplorerSidebarTab } from './ActivityBar';

export interface AutonomousRunSummary {
  id: string;
  brief: string;
  timestamp: string;
  modelUsed: string;
  architectureSummary: string;
  editedFiles: Array<{ path: string; changeNote: string; agentName: string }>;
  verificationNotes: string[];
  webCitationsCount: number;
}

interface CodingWorkspaceViewProps {
  project: ProjectWorkspace;
  activeFilePath: string;
  openTabs: string[];
  models: ModelProfile[];
  routingRules: RoutingRule[];
  automaticRouting: boolean;
  sandboxConfig: SandboxConfig;
  terminalEntries: TerminalEntry[];
  testResults: TestCaseResult[];
  diagnostics: DiagnosticItem[];
  auditEvents: AuditEvent[];
  webSearchHistory: WebSearchResult[];
  autonomousRuns: AutonomousRunSummary[];
  agentTraceSteps: AgentTraceStep[];
  activeTerminalProcessId: string | null;
  inlineEditSignal: number;
  isSearchingWeb: boolean;
  webSearchError: string | null;
  isRunningMission: boolean;
  isRunningFileAgent: boolean;
  missionError: string | null;
  missionFocusSignal: number;
  sidebarTab: ExplorerSidebarTab;
  showSidebar: boolean;
  showBottomPanel: boolean;
  showRightPanel: boolean;
  bridgeConnected?: boolean;
  editorTabRequest: { mode: 'code' | 'diff' | 'preview'; nonce: number } | null;
  onChangeSidebarTab: (tab: ExplorerSidebarTab) => void;
  onOpenFile: (path: string) => void;
  onCloseTab: (path: string) => void;
  onUpdateFileContent: (path: string, content: string) => void;
  onRevertFile: (path: string) => void;
  onApplyHunkDecision: (
    filePath: string,
    nextOriginal: string,
    nextContent: string,
    label: string
  ) => void;
  onAcceptFileAll: (filePath: string) => void;
  onCreateFile: (path: string) => void;
  onDeleteFile: (path: string) => void;
  onMergeWorktree: (branch: string) => void;
  onToggleSandboxRuntime: () => void;
  onRunTerminalCommand: (command: string) => void;
  onStopTerminalProcess: () => void;
  onSaveWorkspaceNow: () => void;
  onRunAllTests: () => void;
  onApproveRequest: (approvalId: string) => void;
  onRejectRequest: (approvalId: string) => void;
  onStepOrchestrator: () => void;
  onRunAutonomousMission: (
    brief: string,
    enableWebSearch: boolean,
    planFirst?: boolean
  ) => Promise<void>;
  onRunAgentOnActiveFile: (instruction: string) => Promise<void>;
  onRunInlineEdit: (input: {
    filePath: string;
    startLine: number;
    endLine: number;
    selectedText: string;
    instruction: string;
    preferredModel: string;
  }) => Promise<{ ok: boolean; proposal?: InlineEditProposal; error?: string }>;
  onAcceptInlineEdit: (filePath: string, updatedContent: string, summary: string) => void;
  onCreateManualCheckpoint: (label?: string) => void;
  onRestoreCheckpoint: (checkpointId: string) => void;
  onRunWebSearch: (query: string, urlToInspect?: string) => Promise<void>;
  onOpenAgentCanvas: () => void;
  onOpenTauriModal: () => void;
}

const MISSION_PRESETS = [
  {
    label: 'Add VIP30 flash-sale coupon & storefront banner',
    prompt:
      'Add a VIP30 (30% off) flash-sale coupon code to the checkout pricing logic and add a live VIP30 Flash Sale banner and interactive coupon button to public/preview.html.',
  },
  {
    label: 'Add inventory low-stock indicator & search filter',
    prompt:
      'Add a low-stock indicator helper in the TypeScript module and an interactive live product search filter bar with stock badges in public/preview.html.',
  },
  {
    label: 'Harden input validation & order summary UI',
    prompt:
      'Add strict negative-price and max-quantity input validation to the TypeScript logic and display a clear savings breakdown and validation status in public/preview.html.',
  },
];

export function CodingWorkspaceView({
  project,
  activeFilePath,
  openTabs,
  sandboxConfig,
  terminalEntries,
  testResults,
  diagnostics,
  auditEvents,
  webSearchHistory,
  autonomousRuns,
  agentTraceSteps,
  activeTerminalProcessId,
  inlineEditSignal,
  isSearchingWeb,
  webSearchError,
  isRunningMission,
  isRunningFileAgent,
  missionError,
  missionFocusSignal,
  sidebarTab,
  showSidebar,
  showBottomPanel,
  showRightPanel,
  bridgeConnected = false,
  editorTabRequest,
  onChangeSidebarTab,
  onOpenFile,
  onCloseTab,
  onUpdateFileContent,
  onRevertFile,
  onApplyHunkDecision,
  onAcceptFileAll,
  onCreateFile,
  onDeleteFile,
  onMergeWorktree,
  onToggleSandboxRuntime,
  onRunTerminalCommand,
  onStopTerminalProcess,
  onSaveWorkspaceNow,
  onRunAllTests,
  onApproveRequest,
  onRejectRequest,
  onStepOrchestrator,
  onRunAutonomousMission,
  onRunAgentOnActiveFile,
  onRunInlineEdit,
  onAcceptInlineEdit,
  onCreateManualCheckpoint,
  onRestoreCheckpoint,
  onRunWebSearch,
  onOpenAgentCanvas,
  onOpenTauriModal,
}: CodingWorkspaceViewProps) {
  const [centerMode, setCenterMode] = useState<'code' | 'diff' | 'preview'>('code');
  const [bottomTab, setBottomTab] = useState<'terminal' | 'tests' | 'problems' | 'audit'>('terminal');
  const [rightTab, setRightTab] = useState<'composer' | 'checkpoints'>('composer');
  const [previewViewport, setPreviewViewport] = useState<'desktop' | 'tablet' | 'mobile'>('desktop');
  const [previewKey, setPreviewKey] = useState(0);

  // Resizable panel dimensions
  const [leftWidth, setLeftWidth] = useState(252);
  const [rightWidth, setRightWidth] = useState(372);
  const [bottomHeight, setBottomHeight] = useState(208);

  // Monaco cursor, selection, jump-to-line & Ctrl+K floating inline edit state
  const [cursorPos, setCursorPos] = useState({ line: 1, col: 1 });
  const [editorSelection, setEditorSelection] = useState<EditorSelectionRange>({
    startLine: 1,
    endLine: 1,
    selectedText: '',
  });
  const [jumpTarget, setJumpTarget] = useState<EditorJumpTarget | null>(null);
  const [inlineEditOpen, setInlineEditOpen] = useState(false);
  const [inlineEditSubmitting, setInlineEditSubmitting] = useState(false);
  const [inlineEditError, setInlineEditError] = useState<string | null>(null);
  const [inlineEditProposal, setInlineEditProposal] = useState<InlineEditProposal | null>(null);
  const [savedToast, setSavedToast] = useState(false);

  // Sidebar search & web research states
  const [codeQuery, setCodeQuery] = useState('');
  const [webQuery, setWebQuery] = useState('');
  const [webUrl, setWebUrl] = useState('');

  // Terminal input + Arrow Up/Down history recall
  const [terminalInput, setTerminalInput] = useState('');
  const [commandHistory, setCommandHistory] = useState<string[]>([
    'npm test',
    'git status',
    'ls',
  ]);
  const [historyCursor, setHistoryCursor] = useState(-1);
  const terminalEndRef = useRef<HTMLDivElement | null>(null);

  // Autonomous Composer prompt
  const [composerPrompt, setComposerPrompt] = useState('');
  const [enableWebGrounding, setEnableWebGrounding] = useState(true);
  const [planFirstMode, setPlanFirstMode] = useState(false);
  const composerRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    if (missionFocusSignal > 0) {
      setRightTab('composer');
      composerRef.current?.focus();
    }
  }, [missionFocusSignal]);

  useEffect(() => {
    if (inlineEditSignal > 0) {
      setCenterMode('code');
      setInlineEditError(null);
      setInlineEditProposal(null);
      setInlineEditOpen(true);
    }
  }, [inlineEditSignal]);

  useEffect(() => {
    if (editorTabRequest) {
      setCenterMode(editorTabRequest.mode);
    }
  }, [editorTabRequest]);

  useEffect(() => {
    terminalEndRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [terminalEntries]);

  const activeFile = useMemo(
    () => project.files.find((f) => f.path === activeFilePath) ?? project.files[0],
    [project.files, activeFilePath]
  );

  const previewFile = useMemo(
    () => project.files.find((f) => f.path.endsWith('.html')),
    [project.files]
  );

  const symbols = useMemo(
    () => project.files.flatMap((f) => extractSymbols(f.path, f.content)),
    [project.files]
  );
  const searchHits = useMemo(
    () => (codeQuery.trim().length >= 2 ? searchWorkspace(project.files, codeQuery.trim()) : []),
    [project.files, codeQuery]
  );

  const modifiedFiles = useMemo(
    () => project.files.filter((f) => f.content !== f.originalContent),
    [project.files]
  );

  const pendingApprovals = useMemo(
    () => project.approvals.filter((a) => a.status === 'pending'),
    [project.approvals]
  );

  const readyTasks = useMemo(() => getReadyTasks(project.tasks), [project.tasks]);
  const passedTests = testResults.filter((t) => t.status === 'passed').length;
  const errorCount = diagnostics.filter((d) => d.severity === 'error').length;

  // Pointer-based pane resizing helpers
  const startResizeLeft = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startW = leftWidth;
    const onMove = (ev: MouseEvent) => {
      setLeftWidth(Math.max(190, Math.min(420, startW + (ev.clientX - startX))));
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const startResizeRight = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startW = rightWidth;
    const onMove = (ev: MouseEvent) => {
      setRightWidth(Math.max(290, Math.min(540, startW - (ev.clientX - startX))));
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const startResizeBottom = (e: React.MouseEvent) => {
    e.preventDefault();
    const startY = e.clientY;
    const startH = bottomHeight;
    const onMove = (ev: MouseEvent) => {
      setBottomHeight(Math.max(130, Math.min(420, startH - (ev.clientY - startY))));
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const handleSaveShortcut = () => {
    onSaveWorkspaceNow();
    setSavedToast(true);
    window.setTimeout(() => setSavedToast(false), 1600);
  };

  const handleOpenFileAtLine = (filePath: string, line = 1, column = 1) => {
    onOpenFile(filePath);
    setCenterMode('code');
    setJumpTarget({ filePath, line, column, nonce: Date.now() });
  };

  const handleTerminalSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const cmd = terminalInput.trim();
    if (!cmd) return;
    setCommandHistory((prev) => [cmd, ...prev.filter((c) => c !== cmd)].slice(0, 40));
    setHistoryCursor(-1);
    onRunTerminalCommand(cmd);
    setTerminalInput('');
  };

  const handleTerminalKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowUp') {
      if (commandHistory.length === 0) return;
      e.preventDefault();
      const nextIdx = Math.min(historyCursor + 1, commandHistory.length - 1);
      setHistoryCursor(nextIdx);
      setTerminalInput(commandHistory[nextIdx]);
    } else if (e.key === 'ArrowDown') {
      if (historyCursor <= 0) {
        setHistoryCursor(-1);
        setTerminalInput('');
        return;
      }
      e.preventDefault();
      const nextIdx = historyCursor - 1;
      setHistoryCursor(nextIdx);
      setTerminalInput(commandHistory[nextIdx]);
    }
  };

  const handleWebSearchSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (webQuery.trim().length < 2) return;
    await onRunWebSearch(webQuery.trim(), webUrl.trim() || undefined);
  };

  const handleRunAutonomous = async (overridePrompt?: string) => {
    const brief = (overridePrompt ?? composerPrompt).trim();
    if (brief.length < 4 || isRunningMission) return;
    setRightTab('composer');
    if (!overridePrompt) setComposerPrompt('');
    await onRunAutonomousMission(brief, enableWebGrounding, planFirstMode);
  };

  const handleEditActiveFile = async () => {
    const brief = composerPrompt.trim();
    if (brief.length < 4 || isRunningFileAgent) return;
    setComposerPrompt('');
    await onRunAgentOnActiveFile(brief);
  };

  const handleSubmitInlineEdit = async (instruction: string, preferredModel: string) => {
    if (!activeFile) return;
    setInlineEditSubmitting(true);
    setInlineEditError(null);
    setInlineEditProposal(null);
    try {
      const res = await onRunInlineEdit({
        filePath: activeFile.path,
        startLine: editorSelection.startLine,
        endLine: editorSelection.endLine,
        selectedText: editorSelection.selectedText,
        instruction,
        preferredModel,
      });
      if (!res.ok || !res.proposal) {
        setInlineEditError(res.error ?? 'Inline edit failed.');
      } else {
        setInlineEditProposal(res.proposal);
      }
    } finally {
      setInlineEditSubmitting(false);
    }
  };

  const breadcrumbs = activeFile ? activeFile.path.split('/') : [];

  return (
    <div className="flex-1 min-h-0 flex flex-col bg-[#0B0E14] overflow-hidden">
      {/* Main 3-Column IDE Body */}
      <div className="flex-1 min-h-0 flex overflow-hidden">
        {/* LEFT EXPLORER / WEB RESEARCH / SOURCE CONTROL SIDEBAR */}
        {showSidebar && (
          <>
            <aside
              style={{ width: `${leftWidth}px` }}
              className="bg-[#0D1017] border-r border-[#1E2430] flex flex-col shrink-0 overflow-hidden"
            >
              {/* Compact Sidebar Mode Switcher */}
              <div className="h-9 px-2 border-b border-[#1E2430] flex items-center gap-1 shrink-0 bg-[#0B0E14]">
                {(
                  [
                    { id: 'files', label: 'Files' },
                    { id: 'search', label: 'Code' },
                    { id: 'web', label: 'Web' },
                    { id: 'git', label: 'Git' },
                  ] as const
                ).map((tab) => (
                  <button
                    key={tab.id}
                    type="button"
                    onClick={() => onChangeSidebarTab(tab.id)}
                    className={`flex-1 py-1 text-[11.5px] font-medium rounded transition-colors ${
                      sidebarTab === tab.id
                        ? 'bg-[#1A2232] text-white'
                        : 'text-[#8C95A6] hover:text-white hover:bg-[#141924]'
                    }`}
                  >
                    {tab.label}
                    {tab.id === 'git' && modifiedFiles.length > 0 && (
                      <span className="ml-1 text-[10px] font-mono text-[#60A5FA]">
                        {modifiedFiles.length}
                      </span>
                    )}
                  </button>
                ))}
              </div>

              {/* Files Tree */}
              {sidebarTab === 'files' && (
                <div className="flex-1 min-h-0 overflow-hidden">
                  <FileTreeExplorer
                    projectName={project.name}
                    files={project.files}
                    activeFilePath={activeFile?.path ?? ''}
                    onOpenFile={(fp) => {
                      onOpenFile(fp);
                      if (centerMode === 'preview') setCenterMode('code');
                    }}
                    onCreateFile={onCreateFile}
                    onDeleteFile={onDeleteFile}
                  />
                </div>
              )}

              {/* Code Search & Symbols */}
              {sidebarTab === 'search' && (
                <div className="flex-1 overflow-y-auto p-3 space-y-4">
                  <div className="space-y-1.5">
                    <label className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6]">
                      Workspace Ripgrep
                    </label>
                    <div className="relative">
                      <Search className="w-3.5 h-3.5 text-[#6B7485] absolute left-2.5 top-2" />
                      <input
                        type="text"
                        value={codeQuery}
                        onChange={(e) => setCodeQuery(e.target.value)}
                        placeholder="Search code symbols or strings..."
                        className="w-full pl-8 pr-2.5 py-1.5 text-[12px] bg-[#11151E] border border-[#242B3A] rounded text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
                      />
                    </div>
                    {codeQuery.trim().length >= 2 && (
                      <div className="space-y-1 pt-1">
                        {searchHits.length === 0 ? (
                          <p className="text-[11.5px] text-[#6B7485]">No matches found.</p>
                        ) : (
                          searchHits.slice(0, 14).map((hit, idx) => (
                            <button
                              key={`${hit.filePath}-${hit.line}-${idx}`}
                              type="button"
                              onClick={() => {
                                onOpenFile(hit.filePath);
                                setCenterMode('code');
                              }}
                              className="w-full text-left p-2 rounded bg-[#11151E] hover:bg-[#1A2232] border border-[#1E2430] transition-colors"
                            >
                              <div className="flex items-center justify-between text-[11px] font-mono text-[#60A5FA]">
                                <span className="truncate">{hit.filePath}</span>
                                <span className="text-[#6B7485] shrink-0">:{hit.line}</span>
                              </div>
                              <div className="mt-0.5 font-mono text-[11px] text-[#C8CFD9] truncate">
                                {hit.snippet}
                              </div>
                            </button>
                          ))
                        )}
                      </div>
                    )}
                  </div>

                  <div className="space-y-1.5">
                    <div className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6]">
                      Indexed Symbols ({symbols.length})
                    </div>
                    <div className="space-y-1">
                      {symbols.slice(0, 18).map((sym, i) => (
                        <button
                          key={`${sym.filePath}-${sym.name}-${i}`}
                          type="button"
                          onClick={() => {
                            onOpenFile(sym.filePath);
                            setCenterMode('code');
                          }}
                          className="w-full px-2 py-1 rounded hover:bg-[#171C26] flex items-center justify-between gap-2 text-left text-[12px]"
                        >
                          <span className="font-mono text-[#E6E9EF] truncate">{sym.name}</span>
                          <span className="text-[10.5px] font-mono text-[#6B7485] shrink-0">
                            {sym.kind}
                          </span>
                        </button>
                      ))}
                    </div>
                  </div>
                </div>
              )}

              {/* Live Internet Search */}
              {sidebarTab === 'web' && (
                <div className="flex-1 overflow-y-auto p-3 space-y-3" data-testid="web-search-panel">
                  <form onSubmit={handleWebSearchSubmit} className="space-y-2">
                    <label className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6] flex items-center gap-1.5">
                      <Globe className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                      Live Internet Search
                    </label>
                    <input
                      type="text"
                      aria-label="Live internet search query"
                      value={webQuery}
                      onChange={(e) => setWebQuery(e.target.value)}
                      placeholder="e.g. egui Rust Windows 11 Mica"
                      className="w-full px-2.5 py-1.5 text-[12px] bg-[#11151E] border border-[#242B3A] rounded text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
                    />
                    <input
                      type="url"
                      aria-label="Optional reference URL"
                      value={webUrl}
                      onChange={(e) => setWebUrl(e.target.value)}
                      placeholder="Optional docs URL (https://...)"
                      className="w-full px-2.5 py-1.5 text-[11.5px] font-mono bg-[#11151E] border border-[#242B3A] rounded text-[#C8CFD9] placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
                    />
                    <button
                      type="submit"
                      disabled={isSearchingWeb || webQuery.trim().length < 2}
                      className="w-full py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-50 rounded flex items-center justify-center gap-1.5 transition-colors"
                    >
                      {isSearchingWeb ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                      ) : (
                        <Search className="w-3.5 h-3.5" aria-hidden="true" />
                      )}
                      Search Internet
                    </button>
                  </form>

                  {webSearchError && (
                    <div className="p-2.5 rounded bg-[#2A1419] border border-[#EF4444]/40 text-[11.5px] text-[#FCA5A5]">
                      {webSearchError}
                    </div>
                  )}

                  {webSearchHistory.length === 0 ? (
                    <p className="text-[11.5px] text-[#6B7485] leading-relaxed">
                      Search live engineering docs, npm packages, and technical references. Autonomous missions also attach web grounding automatically.
                    </p>
                  ) : (
                    <div className="space-y-2.5">
                      {webSearchHistory.slice(0, 5).map((item, idx) => (
                        <div
                          key={`${item.query}-${idx}`}
                          className="p-2.5 rounded bg-[#11151E] border border-[#1E2430] space-y-2"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-[12px] font-medium text-white truncate">
                              {item.query}
                            </span>
                            <span className="text-[10px] font-mono text-[#60A5FA] shrink-0">
                              {item.citations.length} src
                            </span>
                          </div>
                          <p className="text-[11.5px] text-[#B4BCCB] leading-relaxed line-clamp-4">
                            {item.summary}
                          </p>
                          {item.citations.length > 0 && (
                            <div className="space-y-1 pt-1 border-t border-[#1C2230]">
                              {item.citations.slice(0, 4).map((c, ci) => (
                                <a
                                  key={`${c.uri}-${ci}`}
                                  href={c.uri}
                                  target="_blank"
                                  rel="noopener noreferrer"
                                  className="flex items-center justify-between gap-1.5 text-[11px] text-[#93C5FD] hover:underline"
                                >
                                  <span className="truncate">{c.title}</span>
                                  <ExternalLink className="w-3 h-3 shrink-0" aria-hidden="true" />
                                </a>
                              ))}
                            </div>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {/* Source Control & Worktrees */}
              {sidebarTab === 'git' && (
                <div className="flex-1 overflow-y-auto p-3 space-y-4">
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6]">
                      Modified Files ({modifiedFiles.length})
                    </div>
                    {modifiedFiles.length === 0 ? (
                      <p className="text-[12px] text-[#6B7485]">Working tree clean.</p>
                    ) : (
                      modifiedFiles.map((f) => (
                        <div
                          key={f.path}
                          className="p-2 rounded bg-[#11151E] border border-[#1E2430] flex items-center justify-between gap-1.5"
                        >
                          <button
                            type="button"
                            onClick={() => {
                              onOpenFile(f.path);
                              setCenterMode('diff');
                            }}
                            className="text-left font-mono text-[11.5px] text-[#FBBF24] hover:underline truncate flex-1"
                          >
                            {f.path}
                          </button>
                          <button
                            type="button"
                            onClick={() => onRevertFile(f.path)}
                            title="Revert file"
                            className="p-1 text-[#8C95A6] hover:text-white rounded"
                          >
                            <RotateCcw className="w-3.5 h-3.5" aria-hidden="true" />
                          </button>
                        </div>
                      ))
                    )}
                  </div>

                  <div className="space-y-1.5">
                    <div className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6]">
                      Isolated Git Worktrees ({project.worktrees.length})
                    </div>
                    {project.worktrees.length === 0 ? (
                      <p className="text-[12px] text-[#6B7485]">No active agent worktrees.</p>
                    ) : (
                      project.worktrees.map((wt) => (
                        <div
                          key={wt.branch}
                          className="p-2.5 rounded bg-[#11151E] border border-[#1E2430] space-y-1.5"
                        >
                          <div className="flex items-center justify-between gap-2 min-w-0">
                            <span className="inline-flex items-center gap-1 font-mono text-[11.5px] text-[#60A5FA] min-w-0">
                              <GitBranch className="w-3 h-3 shrink-0" aria-hidden="true" />
                              <span className="truncate">{wt.branch}</span>
                            </span>
                            <span className="text-[10px] font-mono text-[#8C95A6] shrink-0">
                              {wt.status.replace(/_/g, ' ')}
                            </span>
                          </div>
                          <div className="text-[11px] text-[#9AA3B2]">{wt.agentName}</div>
                          {wt.status !== 'merged' && (
                            <button
                              type="button"
                              onClick={() => onMergeWorktree(wt.branch)}
                              className="w-full py-1 text-[11px] font-medium text-[#D8DEE9] bg-[#182133] hover:bg-[#22304A] border border-[#2C3B57] rounded flex items-center justify-center gap-1"
                            >
                              <GitMerge className="w-3 h-3 text-[#22C55E]" aria-hidden="true" />
                              Merge into {project.defaultBranch}
                            </button>
                          )}
                        </div>
                      ))
                    )}
                  </div>
                </div>
              )}
            </aside>

            {/* Draggable Left Resize Sash */}
            <div
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize left explorer"
              onMouseDown={startResizeLeft}
              className="w-1 bg-transparent hover:bg-[#3B82F6]/60 cursor-col-resize transition-colors shrink-0"
            />
          </>
        )}

        {/* CENTER MONACO EDITOR + DIFF + PREVIEW + BOTTOM TERMINAL */}
        <main className="flex-1 min-w-0 flex flex-col bg-[#0E1117] overflow-hidden">
          {/* Editor Tabs + Mode Switcher */}
          <div className="h-9 bg-[#0B0E14] border-b border-[#1E2430] flex items-center justify-between gap-2 px-1 shrink-0">
            <div className="flex items-center overflow-x-auto no-scrollbar min-w-0">
              {openTabs.map((tabPath) => {
                const file = project.files.find((f) => f.path === tabPath);
                if (!file) return null;
                const isSelected = activeFile?.path === tabPath;
                const isModified = file.content !== file.originalContent;
                const shortName = tabPath.split('/').pop() ?? tabPath;
                return (
                  <div
                    key={tabPath}
                    className={`group h-9 flex items-center gap-1.5 px-3 border-r border-[#1E2430] text-[12px] shrink-0 cursor-pointer transition-colors ${
                      isSelected
                        ? 'bg-[#0E1117] text-white border-t-2 border-t-[#3B82F6]'
                        : 'bg-[#0B0E14] text-[#8C95A6] hover:text-[#D8DEE9] hover:bg-[#11151E]'
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() => onOpenFile(tabPath)}
                      className="flex items-center gap-1.5 font-mono"
                    >
                      <FileCode2 className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                      <span>{shortName}</span>
                      {isModified && (
                        <span className="text-[11px] font-semibold text-[#F59E0B]">M</span>
                      )}
                    </button>
                    {openTabs.length > 1 && (
                      <button
                        type="button"
                        aria-label={`Close ${shortName}`}
                        onClick={() => onCloseTab(tabPath)}
                        className="p-0.5 rounded text-[#6B7485] hover:text-white hover:bg-[#232A38] opacity-70 group-hover:opacity-100"
                      >
                        <X className="w-3 h-3" aria-hidden="true" />
                      </button>
                    )}
                  </div>
                );
              })}
            </div>

            {/* Center View Mode Switcher: Inline AI (Ctrl+K) + Code / Diff / Live Preview */}
            <div className="flex items-center gap-1 pr-1.5 shrink-0">
              {activeFile && centerMode === 'code' && (
                <button
                  type="button"
                  data-testid="open-inline-ai-btn"
                  onClick={() => {
                    setInlineEditError(null);
                    setInlineEditProposal(null);
                    setInlineEditOpen((v) => !v);
                  }}
                  className={`px-2 py-1 text-[11px] font-medium rounded inline-flex items-center gap-1 border transition-colors whitespace-nowrap ${
                    inlineEditOpen
                      ? 'bg-[#1D2D4F] text-white border-[#3B82F6]/60'
                      : 'text-[#93C5FD] bg-[#121826] hover:bg-[#1A2438] border-[#24324D]'
                  }`}
                  title="Floating Inline AI Code Edit (Ctrl+K)"
                >
                  <Sparkles className="w-3 h-3" aria-hidden="true" />
                  Inline AI
                  <span className="hidden xl:inline font-mono text-[10px] text-[#60A5FA]/80">
                    Ctrl+K
                  </span>
                </button>
              )}
              {activeFile && activeFile.content !== activeFile.originalContent && (
                <button
                  type="button"
                  onClick={() => onRevertFile(activeFile.path)}
                  className="px-2 py-1 text-[11px] text-[#9AA3B2] hover:text-white hover:bg-[#1A202D] rounded inline-flex items-center gap-1 whitespace-nowrap"
                  title="Revert active file to original commit"
                >
                  <RotateCcw className="w-3 h-3" aria-hidden="true" />
                  Revert
                </button>
              )}
              <div className="flex items-center bg-[#121620] border border-[#242B3A] rounded p-0.5">
                <button
                  type="button"
                  data-testid="tab-code-mode"
                  onClick={() => setCenterMode('code')}
                  className={`px-2 py-0.5 text-[11.5px] font-medium rounded inline-flex items-center gap-1 transition-colors whitespace-nowrap ${
                    centerMode === 'code'
                      ? 'bg-[#2563EB] text-white'
                      : 'text-[#8C95A6] hover:text-white'
                  }`}
                >
                  <Code2 className="w-3.5 h-3.5" aria-hidden="true" />
                  Code
                </button>
                <button
                  type="button"
                  data-testid="tab-diff-mode"
                  onClick={() => setCenterMode('diff')}
                  className={`px-2 py-0.5 text-[11.5px] font-medium rounded inline-flex items-center gap-1 transition-colors whitespace-nowrap ${
                    centerMode === 'diff'
                      ? 'bg-[#2563EB] text-white'
                      : 'text-[#8C95A6] hover:text-white'
                  }`}
                >
                  <Columns2 className="w-3.5 h-3.5" aria-hidden="true" />
                  Diff
                </button>
                <button
                  type="button"
                  data-testid="tab-preview-mode"
                  onClick={() => setCenterMode('preview')}
                  className={`px-2 py-0.5 text-[11.5px] font-medium rounded inline-flex items-center gap-1 transition-colors whitespace-nowrap ${
                    centerMode === 'preview'
                      ? 'bg-[#2563EB] text-white'
                      : 'text-[#8C95A6] hover:text-white'
                  }`}
                >
                  <Eye className="w-3.5 h-3.5" aria-hidden="true" />
                  Live Preview
                </button>
              </div>
            </div>
          </div>

          {/* Breadcrumb Bar */}
          {activeFile && (
            <div className="h-7 px-3 bg-[#0E1117] border-b border-[#191E2A] flex items-center justify-between text-[11.5px] text-[#8C95A6] shrink-0">
              <div className="flex items-center gap-1 font-mono truncate">
                <span className="text-[#6B7485]">{project.slug}</span>
                {breadcrumbs.map((part, idx) => (
                  <span key={`${part}-${idx}`} className="inline-flex items-center gap-1">
                    <ChevronRight className="w-3 h-3 text-[#4B5568]" aria-hidden="true" />
                    <span className={idx === breadcrumbs.length - 1 ? 'text-[#E6E9EF]' : ''}>
                      {part}
                    </span>
                  </span>
                ))}
              </div>
              <div className="flex items-center gap-3 text-[11px] font-mono shrink-0">
                {savedToast && <span className="text-[#4ADE80]">Saved to workspace disk</span>}
                {activeFile.worktreeBranch && (
                  <span className="text-[#60A5FA]">{activeFile.worktreeBranch}</span>
                )}
              </div>
            </div>
          )}

          {/* Monaco Editor / Per-Hunk Monaco Diff / Responsive Live App Preview */}
          <div className="flex-1 min-h-0 relative overflow-hidden flex flex-col">
            {centerMode === 'code' && activeFile && (
              <>
                <InlineEditBar
                  open={inlineEditOpen}
                  file={activeFile}
                  selection={editorSelection}
                  isSubmitting={inlineEditSubmitting}
                  error={inlineEditError}
                  proposal={inlineEditProposal}
                  onSubmit={handleSubmitInlineEdit}
                  onAcceptProposal={() => {
                    if (!inlineEditProposal) return;
                    onAcceptInlineEdit(
                      activeFile.path,
                      inlineEditProposal.updatedContent,
                      inlineEditProposal.summary
                    );
                    setInlineEditProposal(null);
                    setInlineEditOpen(false);
                  }}
                  onDiscardProposal={() => setInlineEditProposal(null)}
                  onClose={() => {
                    setInlineEditOpen(false);
                    setInlineEditProposal(null);
                    setInlineEditError(null);
                  }}
                />
                <div className="flex-1 min-h-0">
                  <MonacoCodeEditor
                    file={activeFile}
                    diagnostics={diagnostics}
                    jumpTarget={jumpTarget}
                    onChange={(val) => onUpdateFileContent(activeFile.path, val)}
                    onCursorChange={(line, col) => setCursorPos({ line, col })}
                    onSelectionChange={setEditorSelection}
                    onSaveShortcut={handleSaveShortcut}
                    onTriggerInlineEdit={(sel) => {
                      setEditorSelection(sel);
                      setInlineEditError(null);
                      setInlineEditProposal(null);
                      setInlineEditOpen(true);
                    }}
                  />
                </div>
              </>
            )}

            {centerMode === 'diff' && activeFile && (
              <div className="flex-1 min-h-0 flex flex-col">
                <DiffHunkToolbar
                  file={activeFile}
                  onApplyHunkDecision={(nextOrig, nextMod, label) =>
                    onApplyHunkDecision(activeFile.path, nextOrig, nextMod, label)
                  }
                  onAcceptAll={() => onAcceptFileAll(activeFile.path)}
                  onRevertFile={() => onRevertFile(activeFile.path)}
                />
                <div className="flex-1 min-h-0">
                  <MonacoDiffView file={activeFile} />
                </div>
              </div>
            )}

            {centerMode === 'preview' && (
              <div className="h-full flex flex-col bg-[#0B0E14]" data-testid="live-preview-pane">
                <div className="h-9 px-3 border-b border-[#1E2430] bg-[#11151E] flex items-center justify-between gap-3 shrink-0">
                  <div className="flex items-center gap-1.5 text-[11.5px] font-mono text-[#9AA3B2] bg-[#0B0E14] border border-[#242B3A] rounded px-2.5 py-1 flex-1 max-w-[380px] truncate">
                    <Globe className="w-3.5 h-3.5 text-[#4ADE80] shrink-0" aria-hidden="true" />
                    <span className="truncate">
                      http://sandbox.local:3000/{previewFile?.path ?? 'public/preview.html'}
                    </span>
                  </div>
                  <div className="flex items-center gap-1">
                    {(
                      [
                        { id: 'desktop', icon: Monitor, label: 'Desktop viewport' },
                        { id: 'tablet', icon: Tablet, label: 'Tablet viewport' },
                        { id: 'mobile', icon: Smartphone, label: 'Mobile viewport' },
                      ] as const
                    ).map((vp) => {
                      const Icon = vp.icon;
                      return (
                        <button
                          key={vp.id}
                          type="button"
                          aria-label={vp.label}
                          onClick={() => setPreviewViewport(vp.id)}
                          className={`p-1.5 rounded transition-colors ${
                            previewViewport === vp.id
                              ? 'bg-[#2563EB] text-white'
                              : 'text-[#8C95A6] hover:text-white hover:bg-[#1B2232]'
                          }`}
                        >
                          <Icon className="w-3.5 h-3.5" aria-hidden="true" />
                        </button>
                      );
                    })}
                    <button
                      type="button"
                      aria-label="Reload preview"
                      onClick={() => setPreviewKey((k) => k + 1)}
                      className="p-1.5 text-[#8C95A6] hover:text-white hover:bg-[#1B2232] rounded ml-1"
                    >
                      <RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />
                    </button>
                  </div>
                </div>
                <div className="flex-1 min-h-0 flex justify-center bg-[#090B10] p-3 overflow-auto">
                  {previewFile ? (
                    <iframe
                      key={`${previewFile.path}-${previewKey}`}
                      title="Sandbox Live App Preview"
                      sandbox="allow-scripts"
                      srcDoc={previewFile.content}
                      style={{
                        width:
                          previewViewport === 'mobile'
                            ? '390px'
                            : previewViewport === 'tablet'
                            ? '768px'
                            : '100%',
                      }}
                      className="h-full bg-[#0F1218] border border-[#242B3A] rounded transition-all"
                    />
                  ) : (
                    <div className="self-center text-[13px] text-[#6B7485]">
                      No HTML preview file found in this workspace.
                    </div>
                  )}
                </div>
              </div>
            )}
          </div>

          {/* BOTTOM SANDBOX TERMINAL / TESTS / PROBLEMS / AUDIT PANEL */}
          {showBottomPanel && (
            <>
              <div
                role="separator"
                aria-orientation="horizontal"
                aria-label="Resize bottom panel"
                onMouseDown={startResizeBottom}
                className="h-1 bg-[#1E2430] hover:bg-[#3B82F6]/70 cursor-row-resize transition-colors shrink-0"
              />
              <section
                style={{ height: `${bottomHeight}px` }}
                className="bg-[#0B0E14] flex flex-col shrink-0 overflow-hidden"
              >
                <div className="h-8 px-3 border-b border-[#1E2430] flex items-center justify-between gap-2 shrink-0 bg-[#0D1017]">
                  <div className="flex items-center gap-4 text-[11.5px]">
                    {(
                      [
                        { id: 'terminal', label: 'Sandbox Terminal' },
                        { id: 'tests', label: `Tests (${passedTests}/${testResults.length})` },
                        { id: 'problems', label: `Problems (${diagnostics.length})` },
                        { id: 'audit', label: `Audit (${auditEvents.length})` },
                      ] as const
                    ).map((t) => (
                      <button
                        key={t.id}
                        type="button"
                        onClick={() => setBottomTab(t.id)}
                        className={`h-8 border-b-2 font-medium transition-colors ${
                          bottomTab === t.id
                            ? 'text-white border-[#3B82F6]'
                            : 'text-[#8C95A6] border-transparent hover:text-white'
                        }`}
                      >
                        {t.label}
                      </button>
                    ))}
                  </div>

                  {bottomTab === 'terminal' && (
                    <div className="flex items-center gap-1.5 text-[11px] font-mono">
                      {activeTerminalProcessId && (
                        <button
                          type="button"
                          data-testid="stop-process-btn"
                          onClick={onStopTerminalProcess}
                          className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded bg-[#991B1B] hover:bg-[#B91C1C] text-white border border-[#EF4444]/60 transition-colors whitespace-nowrap"
                        >
                          <Square className="w-2.5 h-2.5 fill-current" aria-hidden="true" />
                          Stop Process
                        </button>
                      )}
                      <div className="hidden lg:flex items-center gap-1.5">
                        {['npm test', 'git status', 'ls', 'search monaco editor'].map((cmd) => (
                          <button
                            key={cmd}
                            type="button"
                            onClick={() => onRunTerminalCommand(cmd)}
                            className="px-2 py-0.5 rounded bg-[#141924] hover:bg-[#1E2638] text-[#9AA3B2] hover:text-white border border-[#242B3A] whitespace-nowrap"
                          >
                            {cmd}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {bottomTab === 'tests' && (
                    <button
                      type="button"
                      onClick={onRunAllTests}
                      className="inline-flex items-center gap-1 px-2.5 py-0.5 text-[11px] font-medium text-white bg-[#16A34A] hover:bg-[#15803D] rounded whitespace-nowrap"
                    >
                      <Play className="w-3 h-3" aria-hidden="true" />
                      Run Suite
                    </button>
                  )}
                </div>

                {/* Terminal Content */}
                {bottomTab === 'terminal' && (
                  <div className="flex-1 min-h-0 flex flex-col">
                    <div className="flex-1 overflow-y-auto px-3 py-2 font-mono text-[12px] space-y-1">
                      {terminalEntries.map((entry) => (
                        <div
                          key={entry.id}
                          className={
                            entry.type === 'command'
                              ? 'text-[#60A5FA] font-semibold'
                              : entry.type === 'policy'
                              ? 'text-[#FBBF24]'
                              : entry.type === 'stderr'
                              ? 'text-[#F87171]'
                              : 'text-[#D1D7E3]'
                          }
                        >
                          {entry.text}
                        </div>
                      ))}
                      <div ref={terminalEndRef} />
                    </div>
                    <form
                      onSubmit={handleTerminalSubmit}
                      className="px-3 py-1.5 border-t border-[#1A202D] flex items-center gap-2 bg-[#090B10]"
                    >
                      <Terminal className="w-3.5 h-3.5 text-[#3B82F6] shrink-0" aria-hidden="true" />
                      <input
                        type="text"
                        aria-label="Sandbox terminal command"
                        value={terminalInput}
                        onChange={(e) => setTerminalInput(e.target.value)}
                        onKeyDown={handleTerminalKeyDown}
                        placeholder='Run command (npm test, npx tsc --noEmit, git status, ls) — Up/Down for history...'
                        className="flex-1 bg-transparent font-mono text-[12px] text-white placeholder-[#556075] focus:outline-none"
                      />
                    </form>
                  </div>
                )}

                {/* Tests Content */}
                {bottomTab === 'tests' && (
                  <div className="flex-1 overflow-y-auto p-3 space-y-1.5 text-[12px]">
                    {testResults.map((t) => (
                      <div
                        key={t.id}
                        className="px-3 py-1.5 rounded bg-[#11151E] border border-[#1E2430] flex items-center justify-between gap-3"
                      >
                        <div className="flex items-center gap-2 min-w-0">
                          {t.status === 'passed' ? (
                            <CheckCircle2 className="w-3.5 h-3.5 text-[#22C55E] shrink-0" />
                          ) : (
                            <XCircle className="w-3.5 h-3.5 text-[#EF4444] shrink-0" />
                          )}
                          <span className="text-[#E6E9EF] truncate">{t.name}</span>
                          <span className="font-mono text-[11px] text-[#6B7485] truncate">
                            {t.filePath}
                          </span>
                        </div>
                        <span className="font-mono text-[11px] text-[#8C95A6] tabular-nums shrink-0">
                          {t.durationMs}ms
                        </span>
                      </div>
                    ))}
                  </div>
                )}

                {/* Problems Content — Clickable exact-line Monaco jump */}
                {bottomTab === 'problems' && (
                  <div className="flex-1 overflow-y-auto p-3 space-y-1.5 text-[12px]">
                    {diagnostics.length === 0 ? (
                      <p className="text-[#4ADE80] font-mono text-[12px]">
                        Zero TypeScript compiler or security diagnostics detected.
                      </p>
                    ) : (
                      diagnostics.map((d) => (
                        <button
                          key={d.id}
                          type="button"
                          onClick={() => handleOpenFileAtLine(d.filePath, d.line, d.column ?? 1)}
                          className="w-full text-left px-3 py-1.5 rounded bg-[#11151E] hover:bg-[#19202F] border border-[#1E2430] flex items-center justify-between gap-3 transition-colors"
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <AlertTriangle
                              className={`w-3.5 h-3.5 shrink-0 ${
                                d.severity === 'error' ? 'text-[#EF4444]' : 'text-[#F59E0B]'
                              }`}
                            />
                            {d.code && (
                              <span className="font-mono text-[10.5px] text-[#9AA3B2] shrink-0">
                                {d.code}
                              </span>
                            )}
                            <span className="text-[#E6E9EF] truncate">{d.message}</span>
                          </span>
                          <span className="font-mono text-[11px] text-[#60A5FA] shrink-0 tabular-nums">
                            {d.filePath}:{d.line}:{d.column ?? 1}
                          </span>
                        </button>
                      ))
                    )}
                  </div>
                )}

                {/* Audit Content */}
                {bottomTab === 'audit' && (
                  <div className="flex-1 overflow-y-auto p-3 space-y-1.5 font-mono text-[11.5px]">
                    {auditEvents.slice(0, 25).map((ev) => (
                      <div
                        key={ev.id}
                        className="px-2.5 py-1.5 rounded bg-[#11151E] border border-[#1E2430] flex items-center justify-between gap-3"
                      >
                        <div className="min-w-0 truncate text-[#C8CFD9]">
                          <span className="text-[#6B7485] mr-2">{ev.timestamp}</span>
                          <span className="text-[#60A5FA] mr-2">{ev.actor}</span>
                          <span>{ev.details}</span>
                        </div>
                        <span
                          className={`shrink-0 uppercase text-[10px] ${
                            ev.outcome === 'blocked' || ev.outcome === 'failed'
                              ? 'text-[#F87171]'
                              : 'text-[#4ADE80]'
                          }`}
                        >
                          {ev.outcome}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </section>
            </>
          )}
        </main>

        {/* RIGHT CURSOR / TEMPEST AUTONOMOUS COMPOSER PANEL */}
        {showRightPanel && (
          <>
            <div
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize autonomous composer"
              onMouseDown={startResizeRight}
              className="w-1 bg-transparent hover:bg-[#3B82F6]/60 cursor-col-resize transition-colors shrink-0"
            />
            <aside
              style={{ width: `${rightWidth}px` }}
              data-testid="autonomous-composer"
              className="bg-[#0D1017] border-l border-[#1E2430] flex flex-col shrink-0 overflow-hidden"
            >
              {/* Composer / Checkpoints Header */}
              <div className="h-9 px-2 border-b border-[#1E2430] flex items-center justify-between gap-2 bg-[#0B0E14] shrink-0">
                <div className="flex items-center gap-1 min-w-0">
                  <button
                    type="button"
                    data-testid="right-tab-composer"
                    onClick={() => setRightTab('composer')}
                    className={`inline-flex items-center gap-1.5 px-2 py-1 text-[11.5px] font-medium rounded transition-colors whitespace-nowrap ${
                      rightTab === 'composer'
                        ? 'bg-[#1A2232] text-white'
                        : 'text-[#8C95A6] hover:text-white hover:bg-[#141924]'
                    }`}
                  >
                    <Sparkles className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Composer
                  </button>
                  <button
                    type="button"
                    data-testid="right-tab-checkpoints"
                    onClick={() => setRightTab('checkpoints')}
                    className={`inline-flex items-center gap-1.5 px-2 py-1 text-[11.5px] font-medium rounded transition-colors whitespace-nowrap ${
                      rightTab === 'checkpoints'
                        ? 'bg-[#1A2232] text-white'
                        : 'text-[#8C95A6] hover:text-white hover:bg-[#141924]'
                    }`}
                  >
                    <History className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Checkpoints
                    {(project.checkpoints?.length ?? 0) > 0 && (
                      <span className="text-[10px] font-mono text-[#60A5FA] tabular-nums">
                        {project.checkpoints?.length}
                      </span>
                    )}
                  </button>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    onClick={onOpenAgentCanvas}
                    className="inline-flex items-center gap-1 px-2 py-0.5 text-[11px] font-medium text-[#93C5FD] bg-[#141E33] hover:bg-[#1C2A47] border border-[#24375C] rounded transition-colors whitespace-nowrap"
                    title="Open visual multi-agent workflow canvas"
                  >
                    <Network className="w-3 h-3" aria-hidden="true" />
                    Canvas
                  </button>
                  <button
                    type="button"
                    onClick={onToggleSandboxRuntime}
                    className="px-2 py-0.5 text-[10.5px] font-mono text-[#9AA3B2] hover:text-white bg-[#141924] border border-[#242B3A] rounded whitespace-nowrap"
                    title="Toggle execution sandbox runtime"
                  >
                    {sandboxConfig.runtime === 'cloud_microvm' ? 'MicroVM' : 'Docker'}
                  </button>
                </div>
              </div>

              {/* Scrollable Composer Feed or Checkpoints Tab */}
              <div className="flex-1 overflow-y-auto p-3 space-y-3">
                {rightTab === 'checkpoints' ? (
                  <CheckpointsPanel
                    checkpoints={project.checkpoints ?? []}
                    onCreateManualCheckpoint={() => onCreateManualCheckpoint()}
                    onRestoreCheckpoint={onRestoreCheckpoint}
                  />
                ) : (
                  <>
                    {/* Inline Pending Approval Prompt */}
                    {pendingApprovals.map((apr) => (
                      <div
                        key={apr.id}
                        className="p-3 rounded-md bg-[#231B0E] border border-[#F59E0B]/50 space-y-2"
                      >
                        <div className="flex items-center gap-1.5 text-[12px] font-semibold text-[#FDE68A]">
                          <ShieldAlert className="w-4 h-4 text-[#F59E0B]" aria-hidden="true" />
                          Approval Required · {apr.agentName}
                        </div>
                        <p className="text-[11.5px] text-[#E6E9EF] font-mono">
                          {apr.commandOrAction}
                        </p>
                        <p className="text-[11.5px] text-[#C8CFD9]">{apr.reason}</p>
                        <div className="flex items-center gap-2 pt-1">
                          <button
                            type="button"
                            onClick={() => onApproveRequest(apr.id)}
                            className="flex-1 py-1 text-[11.5px] font-medium text-white bg-[#16A34A] hover:bg-[#15803D] rounded"
                          >
                            Approve &amp; Resume
                          </button>
                          <button
                            type="button"
                            onClick={() => onRejectRequest(apr.id)}
                            className="px-3 py-1 text-[11.5px] font-medium text-[#FCA5A5] bg-[#36171C] hover:bg-[#491E25] rounded"
                          >
                            Reject
                          </button>
                        </div>
                      </div>
                    ))}

                    {/* Live Running Status */}
                    {(isRunningMission || isRunningFileAgent) && (
                      <div className="p-3 rounded-md bg-[#121B2E] border border-[#3B82F6]/50 space-y-2">
                        <div className="flex items-center gap-2 text-[12.5px] font-medium text-white">
                          <Loader2 className="w-4 h-4 text-[#60A5FA] animate-spin shrink-0" />
                          {isRunningMission
                            ? 'Executing Multi-Turn Self-Healing Agent...'
                            : `Editing ${activeFile?.path ?? 'active file'}...`}
                        </div>
                        <p className="text-[11.5px] text-[#93C5FD] leading-relaxed">
                          {isRunningMission
                            ? 'Inspecting files, writing real code edits, running TypeScript compiler & tests, and auto-healing any errors.'
                            : 'Applying scoped changes in isolated Git worktree and running real compiler checks.'}
                        </p>
                      </div>
                    )}

                    {/* Live Collapsible Tool-Call Timeline */}
                    <AgentToolTimeline
                      steps={agentTraceSteps}
                      onOpenFileAtLine={handleOpenFileAtLine}
                    />

                    {missionError && (
                      <div className="p-3 rounded-md bg-[#2A1419] border border-[#EF4444]/50 text-[12px] text-[#FCA5A5]">
                        {missionError}
                      </div>
                    )}

                    {/* Autonomous Mission Run History */}
                    {autonomousRuns.length > 0 && (
                      <div className="space-y-3">
                        {autonomousRuns.slice(0, 4).map((run) => (
                          <div
                            key={run.id}
                            data-testid="autonomous-run-card"
                            className="p-3 rounded-md bg-[#11151E] border border-[#222A3B] space-y-2.5"
                          >
                            <div className="flex items-start justify-between gap-2">
                              <span className="text-[12.5px] font-semibold text-white leading-snug">
                                {run.brief}
                              </span>
                              <span className="text-[10px] font-mono text-[#4ADE80] shrink-0">
                                {run.timestamp}
                              </span>
                            </div>

                            {run.architectureSummary && (
                              <p className="text-[12px] text-[#B4BCCB] leading-relaxed">
                                {run.architectureSummary}
                              </p>
                            )}

                            {run.editedFiles.length > 0 && (
                              <div className="space-y-1.5 pt-1 border-t border-[#1E2430]">
                                <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[#8C95A6]">
                                  Live Edited Files ({run.editedFiles.length})
                                </div>
                                {run.editedFiles.map((ef) => (
                                  <div
                                    key={ef.path}
                                    className="p-2 rounded bg-[#0B0E14] border border-[#1E2430] space-y-1"
                                  >
                                    <div className="flex items-center justify-between gap-2">
                                      <button
                                        type="button"
                                        onClick={() => handleOpenFileAtLine(ef.path, 1)}
                                        className="font-mono text-[11.5px] text-[#60A5FA] hover:underline truncate"
                                      >
                                        {ef.path}
                                      </button>
                                      <button
                                        type="button"
                                        onClick={() => {
                                          onOpenFile(ef.path);
                                          setCenterMode('diff');
                                        }}
                                        className="text-[10.5px] text-[#9AA3B2] hover:text-white shrink-0"
                                      >
                                        Diff
                                      </button>
                                    </div>
                                    <p className="text-[11px] text-[#8C95A6] leading-snug">
                                      {ef.changeNote}
                                    </p>
                                  </div>
                                ))}
                              </div>
                            )}

                            <div className="flex items-center gap-2 pt-1">
                              <button
                                type="button"
                                onClick={() => setCenterMode('diff')}
                                className="flex-1 py-1 text-[11.5px] font-medium text-[#D8DEE9] bg-[#161C29] hover:bg-[#1E2738] border border-[#2A3346] rounded"
                              >
                                Review Hunks
                              </button>
                              <button
                                type="button"
                                onClick={() => {
                                  setPreviewKey((k) => k + 1);
                                  setCenterMode('preview');
                                }}
                                className="flex-1 py-1 text-[11.5px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded"
                              >
                                Open Preview
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    )}

                    {/* Active Multi-Agent Workforce Progress List */}
                    <div className="space-y-2">
                      <div className="flex items-center justify-between">
                        <span className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6]">
                          Agent Workforce ({project.tasks.length})
                        </span>
                        {readyTasks.length > 0 && (
                          <button
                            type="button"
                            onClick={onStepOrchestrator}
                            className="inline-flex items-center gap-1 text-[11px] text-[#4ADE80] hover:underline"
                          >
                            <Play className="w-3 h-3" aria-hidden="true" />
                            Step Ready ({readyTasks.length})
                          </button>
                        )}
                      </div>

                      <div className="space-y-1.5">
                        {project.tasks.map((task) => (
                          <div
                            key={task.id}
                            className="p-2.5 rounded bg-[#11151E] border border-[#1E2430] space-y-1"
                          >
                            <div className="flex items-center justify-between gap-2 text-[11.5px]">
                              <span className="font-medium text-white truncate">
                                {task.agentName}
                              </span>
                              <span
                                className={`font-mono text-[10.5px] shrink-0 ${
                                  task.status === 'completed'
                                    ? 'text-[#4ADE80]'
                                    : task.status === 'awaiting_approval'
                                    ? 'text-[#FBBF24]'
                                    : task.status === 'failed'
                                    ? 'text-[#F87171]'
                                    : 'text-[#8C95A6]'
                                }`}
                              >
                                {task.status.replace('_', ' ')}
                              </span>
                            </div>
                            <div className="text-[11.5px] text-[#B4BCCB] leading-snug">
                              {task.title}
                            </div>
                            {task.ownedFiles.length > 0 && (
                              <div className="flex flex-wrap gap-1 pt-0.5">
                                {task.ownedFiles.map((fp) => (
                                  <button
                                    key={fp}
                                    type="button"
                                    onClick={() => handleOpenFileAtLine(fp, 1)}
                                    className="px-1.5 py-0.5 text-[10px] font-mono bg-[#0B0E14] text-[#93C5FD] hover:text-white rounded border border-[#1F293B]"
                                  >
                                    {fp}
                                  </button>
                                ))}
                              </div>
                            )}
                          </div>
                        ))}
                      </div>
                    </div>
                  </>
                )}
              </div>

              {/* Bottom Prompt Dock */}
              <div className="p-3 border-t border-[#1E2430] bg-[#0B0E14] space-y-2.5 shrink-0">
                {/* One-click Mission Presets */}
                <div className="flex flex-wrap gap-1.5">
                  {MISSION_PRESETS.map((preset) => (
                    <button
                      key={preset.label}
                      type="button"
                      disabled={isRunningMission}
                      onClick={() => setComposerPrompt(preset.prompt)}
                      className="text-left px-2 py-1 text-[10.5px] text-[#9AA3B2] hover:text-white bg-[#121620] hover:bg-[#1A2130] border border-[#222938] rounded transition-colors truncate max-w-full"
                    >
                      {preset.label}
                    </button>
                  ))}
                </div>

                <textarea
                  ref={composerRef}
                  rows={3}
                  aria-label="Autonomous coding mission prompt"
                  data-testid="composer-prompt-input"
                  value={composerPrompt}
                  onChange={(e) => setComposerPrompt(e.target.value)}
                  onKeyDown={(e) => {
                    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
                      e.preventDefault();
                      handleRunAutonomous();
                    }
                  }}
                  placeholder="Describe a feature or fix to build autonomously with tool-calling & self-healing... (Ctrl+Enter)"
                  className="w-full p-2.5 text-[12.5px] bg-[#11151E] border border-[#2A3242] rounded text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6] resize-none leading-relaxed"
                />

                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <div className="flex items-center gap-3">
                    <label className="inline-flex items-center gap-1.5 text-[11px] text-[#9AA3B2] cursor-pointer">
                      <input
                        type="checkbox"
                        checked={enableWebGrounding}
                        onChange={(e) => setEnableWebGrounding(e.target.checked)}
                        className="accent-[#3B82F6]"
                      />
                      <Globe className="w-3 h-3 text-[#60A5FA]" aria-hidden="true" />
                      Web
                    </label>
                    <label
                      className="inline-flex items-center gap-1.5 text-[11px] text-[#9AA3B2] cursor-pointer"
                      title="Require explicit approval before applying autonomous edits"
                    >
                      <input
                        type="checkbox"
                        checked={planFirstMode}
                        onChange={(e) => setPlanFirstMode(e.target.checked)}
                        className="accent-[#3B82F6]"
                      />
                      Plan First
                    </label>
                  </div>

                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      disabled={isRunningFileAgent || isRunningMission || composerPrompt.trim().length < 4}
                      onClick={handleEditActiveFile}
                      className="px-2.5 py-1.5 text-[11.5px] font-medium text-[#D8DEE9] bg-[#161B26] hover:bg-[#1E2535] border border-[#2A3242] disabled:opacity-40 rounded transition-colors whitespace-nowrap"
                      title="Edit only the currently open Monaco file"
                    >
                      Edit File
                    </button>
                    <button
                      type="button"
                      data-testid="run-autonomous-btn"
                      disabled={isRunningMission || composerPrompt.trim().length < 4}
                      onClick={() => handleRunAutonomous()}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-40 rounded transition-colors whitespace-nowrap"
                    >
                      {isRunningMission ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                      ) : (
                        <Send className="w-3.5 h-3.5" aria-hidden="true" />
                      )}
                      Run Agent
                    </button>
                  </div>
                </div>
              </div>
            </aside>
          </>
        )}
      </div>

      {/* WINDOWS 11 / CURSOR IDE STATUS BAR */}
      <footer
        aria-label="IDE Status Bar"
        className="h-6 bg-[#090B10] border-t border-[#1E2430] px-3 flex items-center justify-between gap-4 text-[11px] font-mono text-[#8C95A6] shrink-0 select-none"
      >
        <div className="flex items-center gap-3.5 min-w-0">
          <span className="inline-flex items-center gap-1 text-[#93C5FD]">
            <GitBranch className="w-3 h-3" aria-hidden="true" />
            {project.defaultBranch}
          </span>
          <button
            type="button"
            onClick={() => setBottomTab('problems')}
            className={`hover:text-white tabular-nums ${
              errorCount > 0 ? 'text-[#F87171]' : 'text-[#8C95A6]'
            }`}
          >
            {errorCount} errors · {diagnostics.length} diagnostics
          </button>
          <button
            type="button"
            onClick={() => setBottomTab('tests')}
            className="hover:text-white text-[#4ADE80] tabular-nums"
          >
            Tests {passedTests}/{testResults.length}
          </button>
          <span className="hidden md:inline text-[#6B7485]">
            OpenSandbox: {sandboxConfig.runtime === 'cloud_microvm' ? 'Cloud MicroVM' : 'Local Docker'}
          </span>
        </div>

        <div className="flex items-center gap-3.5 shrink-0">
          <span className="tabular-nums">
            Ln {cursorPos.line}, Col {cursorPos.col}
          </span>
          <span className="hidden sm:inline">UTF-8</span>
          <span className="uppercase">{activeFile?.language ?? 'ts'}</span>
          <span className="hidden lg:inline text-[#93C5FD]">gemini-4-hydrogen</span>
          <button
            type="button"
            onClick={onOpenTauriModal}
            className={bridgeConnected ? 'hover:text-white text-[#4ADE80]' : 'hover:text-white text-[#60A5FA]'}
          >
            {bridgeConnected ? 'Windows 11 · Rust Bridge Live' : 'Windows 11 · Pure Rust'}
          </button>
        </div>
      </footer>
    </div>
  );
}
