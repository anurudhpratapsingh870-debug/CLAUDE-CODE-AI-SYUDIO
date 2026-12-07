import { useEffect, useMemo, useState } from 'react';
import {
  Check,
  CheckCircle2,
  FileCode2,
  GitBranch,
  GitCompareArrows,
  History,
  MessageSquarePlus,
  Play,
  RotateCcw,
  Send,
  Square,
  Terminal,
  Trash2,
  X,
  AlertCircle,
} from 'lucide-react';
import type {
  CheckpointRecord,
  DiagnosticItem,
  ProjectWorkspace,
  TerminalEntry,
  TestCaseResult,
} from '../types/platform';
import type { InlineDiffComment, WorkbenchDrawerTab } from '../types/workbench';
import {
  acceptDiffHunk,
  computeDiffHunks,
  rejectDiffHunk,
} from '../engine/diffHunks';

interface WorkbenchSplitDrawerProps {
  open: boolean;
  activeTab: WorkbenchDrawerTab;
  project: ProjectWorkspace;
  activeWorktreeBranch: string;
  selectedDiffPath: string;
  inlineComments: InlineDiffComment[];
  terminalEntries: TerminalEntry[];
  activeTerminalProcessId: string | null;
  diagnostics: DiagnosticItem[];
  testResults: TestCaseResult[];
  checkpoints: CheckpointRecord[];
  isRunningMission: boolean;
  onClose: () => void;
  onChangeTab: (tab: WorkbenchDrawerTab) => void;
  onSelectDiffPath: (path: string) => void;
  onApplyHunkDecision: (
    filePath: string,
    nextOriginal: string,
    nextContent: string,
    label: string
  ) => void;
  onAcceptFileAll: (filePath: string) => void;
  onRevertFile: (path: string) => void;
  onAddInlineComment: (filePath: string, lineNumber: number, lineSnippet: string, body: string) => void;
  onRemoveInlineComment: (commentId: string) => void;
  onSendCommentsToAgent: () => void;
  onRunTerminalCommand: (command: string) => void;
  onStopTerminalProcess: () => void;
  onRunAllTests: () => void;
  onCreateCheckpoint: (label?: string) => void;
  onRestoreCheckpoint: (checkpointId: string) => void;
  onMergeWorktree: (branch: string) => void;
}

export function WorkbenchSplitDrawer({
  open,
  activeTab,
  project,
  activeWorktreeBranch,
  selectedDiffPath,
  inlineComments,
  terminalEntries,
  activeTerminalProcessId,
  diagnostics,
  testResults,
  checkpoints,
  isRunningMission,
  onClose,
  onChangeTab,
  onSelectDiffPath,
  onApplyHunkDecision,
  onAcceptFileAll,
  onRevertFile,
  onAddInlineComment,
  onRemoveInlineComment,
  onSendCommentsToAgent,
  onRunTerminalCommand,
  onStopTerminalProcess,
  onRunAllTests,
  onCreateCheckpoint,
  onRestoreCheckpoint,
  onMergeWorktree,
}: WorkbenchSplitDrawerProps) {
  const modifiedFiles = useMemo(
    () => project.files.filter((f) => f.content !== f.originalContent),
    [project.files]
  );

  const [selectedHunkIdx, setSelectedHunkIdx] = useState(0);
  const [commentTarget, setCommentTarget] = useState<{
    filePath: string;
    lineNumber: number;
    lineSnippet: string;
  } | null>(null);
  const [commentDraft, setCommentDraft] = useState('');

  // Terminal state
  const [cmdInput, setCmdInput] = useState('');
  const [cmdHistory, setCmdHistory] = useState<string[]>([]);
  const [historyIdx, setHistoryIdx] = useState<number | null>(null);

  // Files inspector state
  const [previewFilePath, setPreviewFilePath] = useState(project.files[0]?.path ?? '');

  // Checkpoints input
  const [cpLabel, setCpLabel] = useState('');

  useEffect(() => {
    if (modifiedFiles.length > 0 && !modifiedFiles.some((f) => f.path === selectedDiffPath)) {
      onSelectDiffPath(modifiedFiles[0].path);
      setSelectedHunkIdx(0);
    }
  }, [modifiedFiles, selectedDiffPath, onSelectDiffPath]);

  useEffect(() => {
    if (project.files.length > 0 && !project.files.some((f) => f.path === previewFilePath)) {
      setPreviewFilePath(project.files[0].path);
    }
  }, [project.files, previewFilePath]);

  if (!open) return null;

  const activeDiffFile =
    modifiedFiles.find((f) => f.path === selectedDiffPath) ?? modifiedFiles[0] ?? null;
  const activeHunks = activeDiffFile
    ? computeDiffHunks(activeDiffFile.originalContent, activeDiffFile.content)
    : [];
  const unresolvedComments = inlineComments.filter((c) => !c.resolved);
  const previewFile =
    project.files.find((f) => f.path === previewFilePath) ?? project.files[0] ?? null;
  const errorCount = diagnostics.filter((d) => d.severity === 'error').length;
  const passedTests = testResults.filter((t) => t.status === 'passed').length;

  const submitComment = () => {
    if (!commentTarget || !commentDraft.trim()) return;
    onAddInlineComment(
      commentTarget.filePath,
      commentTarget.lineNumber,
      commentTarget.lineSnippet,
      commentDraft.trim()
    );
    setCommentDraft('');
    setCommentTarget(null);
  };

  const submitTerminal = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = cmdInput.trim();
    if (!trimmed) return;
    setCmdHistory((prev) => (prev[prev.length - 1] === trimmed ? prev : [...prev, trimmed]));
    setHistoryIdx(null);
    setCmdInput('');
    onRunTerminalCommand(trimmed);
  };

  const tabs: Array<{ id: WorkbenchDrawerTab; label: string; count?: string; icon: typeof GitCompareArrows }> = [
    {
      id: 'diff',
      label: 'Diff',
      count: modifiedFiles.length > 0 ? String(modifiedFiles.length) : undefined,
      icon: GitCompareArrows,
    },
    { id: 'terminal', label: 'Terminal', icon: Terminal },
    {
      id: 'files',
      label: 'Files & Tests',
      count: errorCount > 0 ? `${errorCount} err` : `${passedTests}/${testResults.length}`,
      icon: FileCode2,
    },
    {
      id: 'checkpoints',
      label: 'Checkpoints',
      count: checkpoints.length > 0 ? String(checkpoints.length) : undefined,
      icon: History,
    },
  ];

  return (
    <aside
      data-testid="workbench-split-drawer"
      aria-label="Inspectable split workbench"
      className="w-full lg:w-[46%] xl:w-[44%] max-w-[680px] min-w-[360px] h-full border-l border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#1E1E1C] flex flex-col shrink-0 transition-opacity duration-150"
    >
      {/* Drawer Header & Segmented Tabs */}
      <div className="h-12 px-3.5 border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-1 min-w-0 overflow-x-auto">
          {tabs.map((tab) => {
            const Icon = tab.icon;
            const active = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                data-testid={`drawer-tab-${tab.id}`}
                onClick={() => onChangeTab(tab.id)}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md text-[12.5px] whitespace-nowrap shrink-0 transition-colors ${
                  active
                    ? 'bg-[#F2F2F0] dark:bg-[#2B2B28] text-[#161615] dark:text-[#F2F2EE] font-medium'
                    : 'text-[#5C5C57] dark:text-[#A6A69E] hover:text-[#161615] dark:hover:text-[#F2F2EE]'
                }`}
              >
                <Icon className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                <span>{tab.label}</span>
                {tab.count && (
                  <span className="font-mono text-[11px] text-[#8A8A82] dark:text-[#787870] tabular-nums">
                    {tab.count}
                  </span>
                )}
              </button>
            );
          })}
        </div>
        <button
          type="button"
          data-testid="drawer-close-btn"
          onClick={onClose}
          aria-label="Close split workbench"
          className="p-1.5 rounded-md text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] hover:text-[#161615] dark:hover:text-white transition-colors shrink-0"
        >
          <X className="w-4 h-4" aria-hidden="true" />
        </button>
      </div>

      {/* 1. DIFF REVIEW TAB */}
      {activeTab === 'diff' && (
        <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
          {/* File Selector Strip */}
          {modifiedFiles.length > 0 && (
            <div className="px-4 py-2.5 border-b border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] flex items-center gap-2 overflow-x-auto shrink-0">
              {modifiedFiles.map((f) => {
                const h = computeDiffHunks(f.originalContent, f.content);
                const add = h.reduce((s, item) => s + item.addedCount, 0);
                const rem = h.reduce((s, item) => s + item.removedCount, 0);
                const isSelected = activeDiffFile?.path === f.path;
                return (
                  <button
                    key={f.path}
                    type="button"
                    onClick={() => {
                      onSelectDiffPath(f.path);
                      setSelectedHunkIdx(0);
                    }}
                    className={`inline-flex items-center gap-2 px-2.5 py-1 rounded-md font-mono text-[12px] whitespace-nowrap shrink-0 border transition-colors ${
                      isSelected
                        ? 'bg-[#FFFFFF] dark:bg-[#262624] border-[#D4D4CE] dark:border-[#3E3E3A] text-[#161615] dark:text-[#F2F2EE]'
                        : 'border-transparent text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#242422]'
                    }`}
                  >
                    <span>{f.path}</span>
                    <span className="text-[#15803D] dark:text-[#4ADE80]">+{add}</span>
                    {rem > 0 && <span className="text-[#B91C1C] dark:text-[#F87171]">-{rem}</span>}
                  </button>
                );
              })}
            </div>
          )}

          {!activeDiffFile || activeHunks.length === 0 ? (
            <div className="flex-1 flex flex-col items-center justify-center p-8 text-center space-y-2">
              <CheckCircle2 className="w-6 h-6 text-[#15803D] dark:text-[#4ADE80]" aria-hidden="true" />
              <p className="text-[14px] font-medium text-[#161615] dark:text-[#F2F2EE]">
                Working tree diff is clean
              </p>
              <p className="text-[13px] text-[#5C5C57] dark:text-[#A6A69E] max-w-xs">
                Ask Castforge to make a change in the thread and surgical hunks will appear here for line-by-line review.
              </p>
            </div>
          ) : (
            <>
              {/* Per-Hunk Action Bar */}
              <div className="px-4 py-2.5 border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex flex-wrap items-center justify-between gap-2 shrink-0">
                <div className="flex items-center gap-2 text-[12px] text-[#5C5C57] dark:text-[#A6A69E]">
                  <span className="font-mono tabular-nums text-[#161615] dark:text-[#F2F2EE]">
                    Hunk {Math.min(selectedHunkIdx + 1, activeHunks.length)}/{activeHunks.length}
                  </span>
                  <span aria-hidden="true">·</span>
                  <span>Click any line to leave a review comment</span>
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    data-testid="drawer-accept-hunk-btn"
                    onClick={() => {
                      const target = activeHunks[selectedHunkIdx];
                      if (!target) return;
                      const res = acceptDiffHunk(
                        activeDiffFile.originalContent,
                        activeDiffFile.content,
                        target.id
                      );
                      onApplyHunkDecision(
                        activeDiffFile.path,
                        res.originalContent,
                        res.modifiedContent,
                        `Accepted ${target.header}`
                      );
                    }}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md text-[12px] font-medium bg-[#15803D] hover:bg-[#166534] text-white whitespace-nowrap shrink-0 transition-colors"
                  >
                    <Check className="w-3.5 h-3.5" aria-hidden="true" />
                    Accept Hunk
                  </button>
                  <button
                    type="button"
                    data-testid="drawer-reject-hunk-btn"
                    onClick={() => {
                      const target = activeHunks[selectedHunkIdx];
                      if (!target) return;
                      const res = rejectDiffHunk(
                        activeDiffFile.originalContent,
                        activeDiffFile.content,
                        target.id
                      );
                      onApplyHunkDecision(
                        activeDiffFile.path,
                        res.originalContent,
                        res.modifiedContent,
                        `Rejected ${target.header}`
                      );
                    }}
                    className="px-2.5 py-1 rounded-md text-[12px] font-medium border border-[#E5E5E0] dark:border-[#3A3A36] text-[#B91C1C] dark:text-[#FCA5A5] hover:bg-[#FEF2F2] dark:hover:bg-[#2D1418] whitespace-nowrap shrink-0 transition-colors"
                  >
                    Reject
                  </button>
                  <button
                    type="button"
                    onClick={() => onAcceptFileAll(activeDiffFile.path)}
                    className="px-2.5 py-1 rounded-md text-[12px] text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] whitespace-nowrap shrink-0 transition-colors"
                  >
                    Accept All
                  </button>
                  <button
                    type="button"
                    onClick={() => onRevertFile(activeDiffFile.path)}
                    className="px-2.5 py-1 rounded-md text-[12px] text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] whitespace-nowrap shrink-0 transition-colors"
                  >
                    Revert
                  </button>
                </div>
              </div>

              {/* Hunks Stream + Inline Line Comments */}
              <div className="flex-1 min-h-0 overflow-y-auto p-4 space-y-4">
                {activeHunks.map((hunk, hIdx) => {
                  const isFocused = hIdx === selectedHunkIdx;
                  return (
                    <div
                      key={hunk.id}
                      onClick={() => setSelectedHunkIdx(hIdx)}
                      className={`rounded-lg border overflow-hidden transition-colors ${
                        isFocused
                          ? 'border-[#2563EB]/60 dark:border-[#60A5FA]/60'
                          : 'border-[#E5E5E0] dark:border-[#2F2F2C]'
                      }`}
                    >
                      <div className="px-3 py-1.5 bg-[#F5F5F2] dark:bg-[#252522] border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex items-center justify-between font-mono text-[11.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                        <span>{hunk.header}</span>
                        <span className="tabular-nums">
                          <span className="text-[#15803D] dark:text-[#4ADE80]">+{hunk.addedCount}</span>
                          {' / '}
                          <span className="text-[#B91C1C] dark:text-[#F87171]">-{hunk.removedCount}</span>
                        </span>
                      </div>
                      <div className="font-mono text-[12px] leading-[1.6] bg-[#FFFFFF] dark:bg-[#191918]">
                        {hunk.originalLines.map((line, i) => {
                          const lineNum = hunk.originalStart + i + 1;
                          return (
                            <div
                              key={`rem-${i}`}
                              className="px-3 py-0.5 flex items-start gap-3 bg-[#FEF2F2] dark:bg-[#2B1618] text-[#991B1B] dark:text-[#FCA5A5]"
                            >
                              <span className="w-8 text-right text-[#B91C1C]/60 dark:text-[#F87171]/50 select-none tabular-nums shrink-0">
                                {lineNum}
                              </span>
                              <span className="w-3 select-none shrink-0">-</span>
                              <span className="whitespace-pre-wrap break-all flex-1">{line || ' '}</span>
                            </div>
                          );
                        })}
                        {hunk.modifiedLines.map((line, i) => {
                          const lineNum = hunk.modifiedStart + i + 1;
                          const lineComments = inlineComments.filter(
                            (c) =>
                              !c.resolved &&
                              c.filePath === activeDiffFile.path &&
                              c.lineNumber === lineNum
                          );
                          const isCommentingThisLine =
                            commentTarget?.filePath === activeDiffFile.path &&
                            commentTarget?.lineNumber === lineNum;

                          return (
                            <div key={`add-${i}`}>
                              <div className="group px-3 py-0.5 flex items-start gap-3 bg-[#ECFDF3] dark:bg-[#12261C] text-[#14532D] dark:text-[#86EFAC] hover:bg-[#DCFCE7] dark:hover:bg-[#163023]">
                                <span className="w-8 text-right text-[#15803D]/60 dark:text-[#4ADE80]/50 select-none tabular-nums shrink-0">
                                  {lineNum}
                                </span>
                                <span className="w-3 select-none shrink-0">+</span>
                                <span className="whitespace-pre-wrap break-all flex-1">
                                  {line || ' '}
                                </span>
                                <button
                                  type="button"
                                  data-testid={`add-line-comment-${lineNum}`}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setCommentTarget({
                                      filePath: activeDiffFile.path,
                                      lineNumber: lineNum,
                                      lineSnippet: line,
                                    });
                                  }}
                                  title={`Comment on line ${lineNum}`}
                                  className="opacity-70 group-hover:opacity-100 p-0.5 rounded text-[#15803D] dark:text-[#86EFAC] hover:bg-black/5 dark:hover:bg-white/10 shrink-0"
                                >
                                  <MessageSquarePlus className="w-3.5 h-3.5" aria-hidden="true" />
                                </button>
                              </div>

                              {/* Inline Comment Input */}
                              {isCommentingThisLine && (
                                <div
                                  onClick={(e) => e.stopPropagation()}
                                  className="px-4 py-3 bg-[#F9F9F8] dark:bg-[#222220] border-y border-[#E5E5E0] dark:border-[#2F2F2C] space-y-2 font-sans"
                                >
                                  <div className="text-[11.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                                    Review note on{' '}
                                    <code className="font-mono text-[#161615] dark:text-[#F2F2EE]">
                                      {activeDiffFile.path}:{lineNum}
                                    </code>
                                  </div>
                                  <textarea
                                    rows={2}
                                    autoFocus
                                    data-testid="inline-comment-textarea"
                                    value={commentDraft}
                                    onChange={(e) => setCommentDraft(e.target.value)}
                                    onKeyDown={(e) => {
                                      if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
                                        e.preventDefault();
                                        submitComment();
                                      }
                                    }}
                                    placeholder="Suggest a fix or ask the agent to adjust this line..."
                                    className="w-full px-2.5 py-2 rounded-md border border-[#D4D4CE] dark:border-[#3A3A36] bg-[#FFFFFF] dark:bg-[#191918] text-[13px] text-[#161615] dark:text-[#F2F2EE] focus:outline-none focus:border-[#2563EB] resize-none"
                                  />
                                  <div className="flex justify-end gap-2">
                                    <button
                                      type="button"
                                      onClick={() => {
                                        setCommentTarget(null);
                                        setCommentDraft('');
                                      }}
                                      className="px-2.5 py-1 text-[12px] text-[#5C5C57] dark:text-[#A6A69E] hover:text-[#161615] dark:hover:text-white"
                                    >
                                      Cancel
                                    </button>
                                    <button
                                      type="button"
                                      data-testid="save-inline-comment-btn"
                                      onClick={submitComment}
                                      disabled={!commentDraft.trim()}
                                      className="px-3 py-1 rounded-md text-[12px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] disabled:opacity-40"
                                    >
                                      Add Comment
                                    </button>
                                  </div>
                                </div>
                              )}

                              {/* Existing Inline Comments on This Line */}
                              {lineComments.map((c) => (
                                <div
                                  key={c.id}
                                  className="px-4 py-2.5 bg-[#F9F9F8] dark:bg-[#232320] border-y border-[#E5E5E0] dark:border-[#2F2F2C] flex items-start justify-between gap-3 font-sans"
                                >
                                  <div className="space-y-0.5 min-w-0">
                                    <div className="text-[11.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                                      Your review comment · line {c.lineNumber} · {c.createdAt}
                                    </div>
                                    <div className="text-[13px] text-[#161615] dark:text-[#F2F2EE]">
                                      {c.body}
                                    </div>
                                  </div>
                                  <button
                                    type="button"
                                    onClick={() => onRemoveInlineComment(c.id)}
                                    aria-label="Remove review comment"
                                    className="p-1 text-[#8A8A82] hover:text-[#B91C1C] dark:hover:text-[#F87171] shrink-0"
                                  >
                                    <Trash2 className="w-3.5 h-3.5" aria-hidden="true" />
                                  </button>
                                </div>
                              ))}
                            </div>
                          );
                        })}
                      </div>
                    </div>
                  );
                })}
              </div>

              {/* Sticky Review Comments Dispatch Bar */}
              {unresolvedComments.length > 0 && (
                <div className="px-4 py-3 border-t border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] flex items-center justify-between gap-3 shrink-0">
                  <div className="text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                    <span className="font-medium text-[#161615] dark:text-[#F2F2EE]">
                      {unresolvedComments.length} pending review comment
                      {unresolvedComments.length === 1 ? '' : 's'}
                    </span>{' '}
                    ready to apply
                  </div>
                  <button
                    type="button"
                    data-testid="send-comments-to-agent-btn"
                    disabled={isRunningMission}
                    onClick={onSendCommentsToAgent}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-md text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90 disabled:opacity-40 whitespace-nowrap shrink-0 transition-opacity"
                  >
                    <Send className="w-3.5 h-3.5" aria-hidden="true" />
                    Send to Agent
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      )}

      {/* 2. CONPTY STREAMING TERMINAL TAB */}
      {activeTab === 'terminal' && (
        <div className="flex-1 min-h-0 flex flex-col overflow-hidden p-4 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
            <div className="flex flex-wrap items-center gap-1.5">
              {['npm test', 'npx tsc --noEmit', 'git status', 'cat .env'].map((cmd) => (
                <button
                  key={cmd}
                  type="button"
                  onClick={() => onRunTerminalCommand(cmd)}
                  className="px-2.5 py-1 rounded-md border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#252522] font-mono text-[11.5px] text-[#161615] dark:text-[#E5E5E0] hover:bg-[#EFEFED] dark:hover:bg-[#2E2E2A] whitespace-nowrap shrink-0 transition-colors"
                >
                  {cmd}
                </button>
              ))}
            </div>
            {activeTerminalProcessId && (
              <button
                type="button"
                onClick={onStopTerminalProcess}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md text-[12px] font-medium bg-[#B91C1C] text-white hover:bg-[#991B1B]"
              >
                <Square className="w-3 h-3" aria-hidden="true" />
                Stop Process
              </button>
            )}
          </div>

          <div className="flex-1 min-h-0 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#161615] text-[#ECECE9] p-3.5 overflow-y-auto font-mono text-[12px] space-y-1.5">
            {terminalEntries.map((entry) => (
              <div
                key={entry.id}
                className={
                  entry.type === 'command'
                    ? 'text-[#93C5FD] font-medium'
                    : entry.type === 'stderr' || entry.type === 'policy'
                    ? 'text-[#FCA5A5]'
                    : 'text-[#DCDCD5]'
                }
              >
                <span className="text-[#6E6E66] mr-2 select-none">[{entry.timestamp}]</span>
                <span className="whitespace-pre-wrap break-words">{entry.text}</span>
              </div>
            ))}
          </div>

          <form onSubmit={submitTerminal} className="flex items-center gap-2 shrink-0">
            <span className="font-mono text-[#5C5C57] dark:text-[#A6A69E] font-medium">$</span>
            <input
              type="text"
              value={cmdInput}
              onChange={(e) => setCmdInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'ArrowUp' && cmdHistory.length > 0) {
                  e.preventDefault();
                  const next = historyIdx === null ? cmdHistory.length - 1 : Math.max(0, historyIdx - 1);
                  setHistoryIdx(next);
                  setCmdInput(cmdHistory[next]);
                } else if (e.key === 'ArrowDown' && historyIdx !== null) {
                  e.preventDefault();
                  if (historyIdx + 1 < cmdHistory.length) {
                    setHistoryIdx(historyIdx + 1);
                    setCmdInput(cmdHistory[historyIdx + 1]);
                  } else {
                    setHistoryIdx(null);
                    setCmdInput('');
                  }
                }
              }}
              placeholder="Run command on workspace disk (Up/Down history)..."
              className="flex-1 px-3 py-2 rounded-md border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE] focus:outline-none focus:border-[#2563EB]"
            />
            <button
              type="submit"
              className="px-3.5 py-2 rounded-md text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90"
            >
              Run
            </button>
          </form>
        </div>
      )}

      {/* 3. FILES, COMPILER DIAGNOSTICS & UNIT TESTS TAB */}
      {activeTab === 'files' && (
        <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
          <div className="px-4 py-3 border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex items-center justify-between gap-3 shrink-0">
            <div className="flex items-center gap-3 text-[12.5px]">
              <span className={errorCount === 0 ? 'text-[#15803D] dark:text-[#4ADE80]' : 'text-[#B91C1C] dark:text-[#F87171]'}>
                {errorCount === 0 ? 'TypeScript: 0 errors' : `TypeScript: ${errorCount} error(s)`}
              </span>
              <span aria-hidden="true" className="text-[#8A8A82]">·</span>
              <span className="font-mono text-[12px] text-[#5C5C57] dark:text-[#A6A69E] tabular-nums">
                Tests: {passedTests}/{testResults.length} passing
              </span>
            </div>
            <button
              type="button"
              onClick={onRunAllTests}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md border border-[#E5E5E0] dark:border-[#2F2F2C] text-[12px] font-medium text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
            >
              <Play className="w-3 h-3" aria-hidden="true" />
              Run Suite
            </button>
          </div>

          {diagnostics.length > 0 && (
            <div className="px-4 py-2.5 border-b border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FEF2F2]/60 dark:bg-[#2B1618]/40 space-y-1.5 max-h-32 overflow-y-auto shrink-0">
              {diagnostics.map((d) => (
                <button
                  key={d.id}
                  type="button"
                  onClick={() => setPreviewFilePath(d.filePath)}
                  className="w-full text-left flex items-start gap-2 text-[12px]"
                >
                  <AlertCircle className="w-3.5 h-3.5 text-[#B91C1C] dark:text-[#F87171] mt-0.5 shrink-0" />
                  <span className="font-mono text-[#161615] dark:text-[#F2F2EE] shrink-0">
                    {d.filePath}:{d.line}
                  </span>
                  <span className="text-[#5C5C57] dark:text-[#A6A69E] truncate">{d.message}</span>
                </button>
              ))}
            </div>
          )}

          {/* File Strip + Clean Reader */}
          <div className="px-4 py-2 border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex items-center gap-1.5 overflow-x-auto shrink-0">
            {project.files.map((f) => (
              <button
                key={f.path}
                type="button"
                onClick={() => setPreviewFilePath(f.path)}
                className={`px-2.5 py-1 rounded-md font-mono text-[11.5px] whitespace-nowrap shrink-0 transition-colors ${
                  previewFile?.path === f.path
                    ? 'bg-[#F2F2F0] dark:bg-[#2B2B28] text-[#161615] dark:text-[#F2F2EE] font-medium'
                    : 'text-[#5C5C57] dark:text-[#A6A69E] hover:text-[#161615] dark:hover:text-white'
                }`}
              >
                {f.path}
              </button>
            ))}
          </div>

          <div className="flex-1 min-h-0 overflow-auto p-3 font-mono text-[12px] leading-[1.6] text-[#161615] dark:text-[#E5E5E0] bg-[#F9F9F8] dark:bg-[#191918]">
            {previewFile ? (
              <table className="w-full border-collapse">
                <tbody>
                  {previewFile.content.split('\n').map((line, idx) => (
                    <tr key={idx}>
                      <td className="w-9 pr-3 text-right text-[#8A8A82] dark:text-[#66665E] select-none tabular-nums align-top">
                        {idx + 1}
                      </td>
                      <td className="whitespace-pre-wrap break-all">{line || ' '}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : null}
          </div>
        </div>
      )}

      {/* 4. CHECKPOINTS TIME-MACHINE & WORKTREE LOCKS TAB */}
      {activeTab === 'checkpoints' && (
        <div className="flex-1 min-h-0 overflow-y-auto p-4 space-y-5">
          {/* Active Worktree Card */}
          <section className="space-y-2.5">
            <h3 className="text-[12.5px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
              Isolated Git Worktrees
            </h3>
            <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918]">
              {project.worktrees.map((wt) => (
                <div
                  key={wt.branch}
                  className="p-3 flex items-center justify-between gap-3"
                >
                  <div className="min-w-0 space-y-0.5">
                    <div className="flex items-center gap-2 font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]">
                      <GitBranch className="w-3.5 h-3.5 text-[#5C5C57] shrink-0" aria-hidden="true" />
                      <span className="truncate">{wt.branch}</span>
                      {wt.branch === activeWorktreeBranch && (
                        <span className="font-sans text-[11px] text-[#2563EB] dark:text-[#60A5FA]">
                          active
                        </span>
                      )}
                    </div>
                    <div className="text-[12px] text-[#5C5C57] dark:text-[#A6A69E] truncate">
                      {wt.agentName} · {wt.ownedFiles.join(', ') || 'No file locks'}
                    </div>
                  </div>
                  {wt.status !== 'merged' ? (
                    <button
                      type="button"
                      onClick={() => onMergeWorktree(wt.branch)}
                      className="px-2.5 py-1 rounded-md border border-[#E5E5E0] dark:border-[#3A3A36] bg-[#FFFFFF] dark:bg-[#252522] text-[12px] font-medium text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2E2E2A] whitespace-nowrap shrink-0"
                    >
                      Merge
                    </button>
                  ) : (
                    <span className="font-mono text-[11.5px] text-[#15803D] dark:text-[#4ADE80]">
                      Merged
                    </span>
                  )}
                </div>
              ))}
            </div>
          </section>

          {/* Checkpoint Time-Machine */}
          <section className="space-y-3">
            <div className="flex items-center justify-between">
              <h3 className="text-[12.5px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
                Workspace Checkpoints ({checkpoints.length})
              </h3>
            </div>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                onCreateCheckpoint(cpLabel.trim() || undefined);
                setCpLabel('');
              }}
              className="flex items-center gap-2"
            >
              <input
                type="text"
                value={cpLabel}
                onChange={(e) => setCpLabel(e.target.value)}
                placeholder="Snapshot label (optional)..."
                className="flex-1 px-3 py-1.5 rounded-md border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] text-[12.5px] text-[#161615] dark:text-[#F2F2EE] focus:outline-none focus:border-[#2563EB]"
              />
              <button
                type="submit"
                className="px-3 py-1.5 rounded-md text-[12px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] whitespace-nowrap shrink-0"
              >
                Save Snapshot
              </button>
            </form>

            {checkpoints.length === 0 ? (
              <p className="text-[12.5px] text-[#8A8A82]">
                Snapshots are saved automatically before every autonomous agent run.
              </p>
            ) : (
              <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C]">
                {checkpoints.map((cp) => (
                  <div
                    key={cp.id}
                    className="p-3 flex items-center justify-between gap-3 bg-[#FFFFFF] dark:bg-[#1E1E1C]"
                  >
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium text-[#161615] dark:text-[#F2F2EE] truncate">
                        {cp.label}
                      </div>
                      <div className="font-mono text-[11.5px] text-[#8A8A82] tabular-nums">
                        {cp.createdAt} · {cp.files.length} files · {cp.trigger}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => onRestoreCheckpoint(cp.id)}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md border border-[#E5E5E0] dark:border-[#3A3A36] text-[12px] text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] whitespace-nowrap shrink-0"
                    >
                      <RotateCcw className="w-3 h-3" aria-hidden="true" />
                      Restore
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
      )}
    </aside>
  );
}
