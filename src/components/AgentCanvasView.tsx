import { useMemo, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  FileCode2,
  GitBranch,
  GitMerge,
  Globe,
  Loader2,
  Play,
  RefreshCw,
  ShieldAlert,
  Sparkles,
  XCircle,
} from 'lucide-react';
import type {
  AgentRole,
  AgentTask,
  DiagnosticItem,
  ModelProfile,
  ProjectWorkspace,
  TestCaseResult,
} from '../types/platform';
import {
  computeVerificationGate,
  detectFileOwnershipConflicts,
  getReadyTasks,
} from '../engine/orchestrator';

interface AgentCanvasViewProps {
  project: ProjectWorkspace;
  models: ModelProfile[];
  testResults: TestCaseResult[];
  diagnostics: DiagnosticItem[];
  isRunningMission: boolean;
  missionError: string | null;
  onApproveRequest: (approvalId: string) => void;
  onRejectRequest: (approvalId: string) => void;
  onStepOrchestrator: () => void;
  onRetryTask: (taskId: string) => void;
  onMergeWorktree: (branch: string) => void;
  onOpenFileInIde: (filePath: string) => void;
  onRunAutonomousMission: (brief: string, enableWebSearch: boolean) => Promise<void>;
}

const STAGE_COLUMNS: Array<{ id: string; title: string; roles: AgentRole[] }> = [
  { id: 'stage-discover', title: '1. Research & Plan', roles: ['orchestrator', 'research', 'architect'] },
  { id: 'stage-build', title: '2. Parallel Worktree Coders', roles: ['coder'] },
  { id: 'stage-verify', title: '3. Testing & Security', roles: ['tester', 'security'] },
  { id: 'stage-deliver', title: '4. Integration & Merge', roles: ['integrator'] },
];

export function AgentCanvasView({
  project,
  models,
  testResults,
  diagnostics,
  isRunningMission,
  missionError,
  onApproveRequest,
  onRejectRequest,
  onStepOrchestrator,
  onRetryTask,
  onMergeWorktree,
  onOpenFileInIde,
  onRunAutonomousMission,
}: AgentCanvasViewProps) {
  const [selectedTaskId, setSelectedTaskId] = useState<string>(project.tasks[0]?.id ?? '');
  const [missionBrief, setMissionBrief] = useState('');
  const [enableWebSearch, setEnableWebSearch] = useState(true);

  const conflicts = useMemo(() => detectFileOwnershipConflicts(project.tasks), [project.tasks]);
  const readyTasks = useMemo(() => getReadyTasks(project.tasks), [project.tasks]);
  const pendingApprovals = useMemo(
    () => project.approvals.filter((a) => a.status === 'pending'),
    [project.approvals]
  );

  const gate = useMemo(
    () => computeVerificationGate(project.tasks, testResults, diagnostics),
    [project.tasks, testResults, diagnostics]
  );

  const selectedTask: AgentTask | undefined =
    project.tasks.find((t) => t.id === selectedTaskId) ?? project.tasks[0];

  const stagesWithTasks = useMemo(
    () =>
      STAGE_COLUMNS.map((col) => ({
        ...col,
        tasks: project.tasks.filter((t) => col.roles.includes(t.role)),
      })),
    [project.tasks]
  );

  const statusTone = (status: AgentTask['status']) => {
    switch (status) {
      case 'completed':
        return {
          border: 'border-[#22C55E]/40',
          badge: 'text-[#4ADE80]',
          icon: <CheckCircle2 className="w-3.5 h-3.5 text-[#22C55E]" aria-hidden="true" />,
          label: 'Completed',
        };
      case 'running':
        return {
          border: 'border-[#3B82F6]/60',
          badge: 'text-[#60A5FA]',
          icon: <Loader2 className="w-3.5 h-3.5 text-[#3B82F6] animate-spin" aria-hidden="true" />,
          label: 'Running',
        };
      case 'awaiting_approval':
        return {
          border: 'border-[#F59E0B]/70',
          badge: 'text-[#FBBF24]',
          icon: <AlertTriangle className="w-3.5 h-3.5 text-[#F59E0B]" aria-hidden="true" />,
          label: 'Approval Needed',
        };
      case 'failed':
        return {
          border: 'border-[#EF4444]/60',
          badge: 'text-[#F87171]',
          icon: <XCircle className="w-3.5 h-3.5 text-[#EF4444]" aria-hidden="true" />,
          label: 'Failed',
        };
      default:
        return {
          border: 'border-[#242B3A]',
          badge: 'text-[#8C95A6]',
          icon: <Clock className="w-3.5 h-3.5 text-[#6B7485]" aria-hidden="true" />,
          label: 'Queued',
        };
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!missionBrief.trim()) return;
    const text = missionBrief.trim();
    setMissionBrief('');
    await onRunAutonomousMission(text, enableWebSearch);
  };

  const testsPassed = testResults.filter((t) => t.status === 'passed').length;

  return (
    <div className="flex-1 min-h-0 flex flex-col bg-[#0B0E14] overflow-hidden" data-testid="agent-canvas-view">
      {/* Top Autonomous Mission Bar */}
      <div className="px-5 py-3 border-b border-[#1E2430] bg-[#0E1117] flex flex-wrap items-center justify-between gap-3 shrink-0">
        <div>
          <h1 className="font-display text-[16px] font-semibold text-white">
            Multi-Agent Workflow Canvas · {project.name}
          </h1>
          <p className="text-[12px] text-[#8C95A6]">
            Parallel specialist worktrees with strict file-ownership isolation and verification gates.
          </p>
        </div>

        <form onSubmit={handleSubmit} className="flex flex-wrap items-center gap-2 flex-1 max-w-[680px] justify-end">
          <input
            type="text"
            aria-label="Autonomous canvas mission instruction"
            value={missionBrief}
            onChange={(e) => setMissionBrief(e.target.value)}
            placeholder="Dispatch an autonomous engineering mission across parallel agents..."
            className="flex-1 min-w-[240px] px-3 py-1.5 text-[12.5px] bg-[#0B0E14] border border-[#2A3242] rounded text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
          />
          <label className="inline-flex items-center gap-1.5 text-[11.5px] text-[#9AA3B2] cursor-pointer px-1">
            <input
              type="checkbox"
              checked={enableWebSearch}
              onChange={(e) => setEnableWebSearch(e.target.checked)}
              className="accent-[#3B82F6]"
            />
            <Globe className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
            Web
          </label>
          <button
            type="submit"
            disabled={isRunningMission || missionBrief.trim().length < 4}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-50 rounded transition-colors"
          >
            {isRunningMission ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <Sparkles className="w-3.5 h-3.5" aria-hidden="true" />
            )}
            Run Autonomous Mission
          </button>
          <button
            type="button"
            onClick={onStepOrchestrator}
            disabled={readyTasks.length === 0}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] font-medium text-[#D8DEE9] bg-[#161B26] hover:bg-[#1E2535] border border-[#2A3242] disabled:opacity-40 rounded transition-colors"
          >
            <Play className="w-3.5 h-3.5 text-[#22C55E]" aria-hidden="true" />
            Step Ready ({readyTasks.length})
          </button>
        </form>
      </div>

      {missionError && (
        <div className="px-5 py-2 bg-[#2A1419] border-b border-[#EF4444]/40 text-[12px] text-[#FCA5A5]">
          {missionError}
        </div>
      )}

      {/* Attention Banner for Pending Human Approval Gates */}
      {pendingApprovals.length > 0 && (
        <div className="px-5 py-2.5 bg-[#231B0E] border-b border-[#F59E0B]/40 flex flex-wrap items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-2.5 text-[12.5px] text-[#FDE68A]">
            <ShieldAlert className="w-4 h-4 text-[#F59E0B] shrink-0" aria-hidden="true" />
            <span>
              <strong className="text-white">{pendingApprovals[0].agentName}</strong> requests approval for{' '}
              <code className="font-mono text-[#FBBF24]">{pendingApprovals[0].commandOrAction}</code> —{' '}
              {pendingApprovals[0].reason}
            </span>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => onRejectRequest(pendingApprovals[0].id)}
              className="px-2.5 py-1 text-[11.5px] font-medium text-[#FCA5A5] bg-[#36171C] hover:bg-[#491E25] border border-[#EF4444]/40 rounded"
            >
              Reject
            </button>
            <button
              type="button"
              onClick={() => onApproveRequest(pendingApprovals[0].id)}
              className="px-2.5 py-1 text-[11.5px] font-medium text-white bg-[#16A34A] hover:bg-[#15803D] rounded"
            >
              Approve &amp; Resume
            </button>
          </div>
        </div>
      )}

      {/* Main Split: Visual DAG Stage + Right Node Inspector */}
      <div className="flex-1 min-h-0 flex overflow-hidden">
        {/* Dotted Engineering DAG Canvas */}
        <div
          className="flex-1 overflow-auto p-6 relative"
          style={{
            backgroundImage: 'radial-gradient(#1D2433 1px, transparent 1px)',
            backgroundSize: '20px 20px',
          }}
        >
          {/* Compact Verification Gate Strip */}
          <div className="mb-5 grid grid-cols-2 lg:grid-cols-4 gap-3">
            <div className="px-3.5 py-2.5 rounded-md bg-[#11151E]/95 border border-[#1E2430]">
              <div className="text-[11px] text-[#8C95A6]">Isolated Tests</div>
              <div className="mt-0.5 text-[15px] font-mono font-semibold text-white tabular-nums">
                {testsPassed} / {testResults.length} passed
              </div>
            </div>
            <div className="px-3.5 py-2.5 rounded-md bg-[#11151E]/95 border border-[#1E2430]">
              <div className="text-[11px] text-[#8C95A6]">File Lock Conflicts</div>
              <div
                className={`mt-0.5 text-[15px] font-mono font-semibold tabular-nums ${
                  conflicts.length === 0 ? 'text-[#4ADE80]' : 'text-[#F87171]'
                }`}
              >
                {conflicts.length === 0 ? '0 conflicts' : `${conflicts.length} conflict(s)`}
              </div>
            </div>
            <div className="px-3.5 py-2.5 rounded-md bg-[#11151E]/95 border border-[#1E2430]">
              <div className="text-[11px] text-[#8C95A6]">Active Worktrees</div>
              <div className="mt-0.5 text-[15px] font-mono font-semibold text-white tabular-nums">
                {project.worktrees.length} branch(es)
              </div>
            </div>
            <div className="px-3.5 py-2.5 rounded-md bg-[#11151E]/95 border border-[#1E2430]">
              <div className="text-[11px] text-[#8C95A6]">Delivery Gate</div>
              <div
                className={`mt-0.5 text-[15px] font-semibold ${
                  gate.verified ? 'text-[#4ADE80]' : 'text-[#FBBF24]'
                }`}
              >
                {gate.verified ? 'Verified & Mergeable' : 'Verification In Progress'}
              </div>
            </div>
          </div>

          {/* Visual 4-Stage Pipeline with SVG Connectors */}
          <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-4 gap-5 items-start">
            {stagesWithTasks.map((stage, stageIdx) => (
              <div key={stage.id} className="relative space-y-3">
                <div className="flex items-center justify-between pb-1.5 border-b border-[#1E2430]">
                  <span className="text-[11.5px] font-semibold text-[#9AA3B2] tracking-wide uppercase">
                    {stage.title}
                  </span>
                  <span className="text-[11px] font-mono text-[#6B7485] tabular-nums">
                    {stage.tasks.length}
                  </span>
                </div>

                {/* Directional flow arrow between stages on wide screens */}
                {stageIdx < stagesWithTasks.length - 1 && (
                  <svg
                    className="hidden xl:block absolute -right-4 top-24 w-4 h-6 text-[#334155] pointer-events-none"
                    viewBox="0 0 16 24"
                    fill="none"
                    aria-hidden="true"
                  >
                    <path
                      d="M0 12 H13 M9 7 L14 12 L9 17"
                      stroke="currentColor"
                      strokeWidth="1.5"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    />
                  </svg>
                )}

                {stage.tasks.length === 0 ? (
                  <div className="p-4 rounded-md bg-[#10141D]/80 border border-dashed border-[#242B3A] text-[12px] text-[#6B7485]">
                    No agents assigned in this stage.
                  </div>
                ) : (
                  stage.tasks.map((task) => {
                    const tone = statusTone(task.status);
                    const isSelected = selectedTask?.id === task.id;
                    const model = models.find((m) => m.id === task.assignedModelId);
                    return (
                      <button
                        key={task.id}
                        type="button"
                        onClick={() => setSelectedTaskId(task.id)}
                        className={`w-full text-left p-3.5 rounded-md bg-[#11151E] border transition-colors ${
                          isSelected
                            ? 'border-[#3B82F6] ring-1 ring-[#3B82F6]/40'
                            : `${tone.border} hover:border-[#3A465C]`
                        }`}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-[11.5px] font-semibold text-[#E6E9EF] truncate">
                            {task.agentName}
                          </span>
                          <span className={`inline-flex items-center gap-1 text-[11px] ${tone.badge} shrink-0`}>
                            {tone.icon}
                            {tone.label}
                          </span>
                        </div>

                        <div className="mt-1.5 text-[12.5px] font-medium text-white leading-snug">
                          {task.title}
                        </div>

                        <div className="mt-2.5 flex items-center justify-between gap-2 text-[11px] font-mono text-[#7C8598] min-w-0">
                          <span className="inline-flex items-center gap-1 min-w-0">
                            <GitBranch className="w-3 h-3 text-[#60A5FA] shrink-0" aria-hidden="true" />
                            <span className="truncate">{task.worktreeBranch}</span>
                          </span>
                          <span className="truncate max-w-[110px] text-[#9AA3B2] shrink-0">
                            {model?.name ?? task.assignedModelId}
                          </span>
                        </div>

                        {task.ownedFiles.length > 0 && (
                          <div className="mt-2 pt-2 border-t border-[#1C2230] flex flex-wrap gap-1">
                            {task.ownedFiles.map((fp) => (
                              <span
                                key={fp}
                                className="px-1.5 py-0.5 text-[10.5px] font-mono bg-[#0B0E14] text-[#93C5FD] rounded border border-[#1E2738]"
                              >
                                {fp}
                              </span>
                            ))}
                          </div>
                        )}
                      </button>
                    );
                  })
                )}
              </div>
            ))}
          </div>
        </div>

        {/* Right Node Inspector */}
        <aside className="w-[340px] border-l border-[#1E2430] bg-[#0E1117] flex flex-col shrink-0 overflow-hidden">
          <div className="px-4 py-3 border-b border-[#1E2430] flex items-center justify-between">
            <span className="text-[12px] font-semibold text-white uppercase tracking-wider">
              Agent Inspector
            </span>
            {selectedTask && (
              <span className="text-[11px] font-mono text-[#8C95A6]">{selectedTask.role}</span>
            )}
          </div>

          {selectedTask ? (
            <div className="flex-1 overflow-y-auto p-4 space-y-4 text-[12.5px]">
              <div>
                <h2 className="font-display text-[14.5px] font-semibold text-white">
                  {selectedTask.title}
                </h2>
                <p className="mt-1 text-[#9AA3B2] leading-relaxed">{selectedTask.description}</p>
              </div>

              <div className="p-3 rounded bg-[#11151E] border border-[#1E2430] space-y-2 text-[12px]">
                <div className="flex justify-between">
                  <span className="text-[#8C95A6]">Agent</span>
                  <span className="text-white font-medium">{selectedTask.agentName}</span>
                </div>
                <div className="flex justify-between">
                  <span className="text-[#8C95A6]">Worktree</span>
                  <span className="font-mono text-[#60A5FA]">{selectedTask.worktreeBranch}</span>
                </div>
                <div className="flex justify-between">
                  <span className="text-[#8C95A6]">Routed Model</span>
                  <span className="font-mono text-[#E6E9EF]">{selectedTask.assignedModelId}</span>
                </div>
                <div className="flex justify-between">
                  <span className="text-[#8C95A6]">Progress</span>
                  <span className="font-mono text-white tabular-nums">{selectedTask.progress}%</span>
                </div>
              </div>

              {selectedTask.summary && (
                <div className="p-3 rounded bg-[#0F1B15] border border-[#22C55E]/30 text-[#BBF7D0] text-[12px]">
                  {selectedTask.summary}
                </div>
              )}

              <div>
                <div className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6] mb-2">
                  Owned Files (Click to Open in Monaco)
                </div>
                {selectedTask.ownedFiles.length === 0 ? (
                  <p className="text-[12px] text-[#6B7485]">Read-only analysis task.</p>
                ) : (
                  <div className="space-y-1.5">
                    {selectedTask.ownedFiles.map((fp) => (
                      <button
                        key={fp}
                        type="button"
                        onClick={() => onOpenFileInIde(fp)}
                        className="w-full px-2.5 py-1.5 rounded bg-[#11151E] hover:bg-[#1A2334] border border-[#222A3A] flex items-center justify-between text-left transition-colors"
                      >
                        <span className="inline-flex items-center gap-1.5 font-mono text-[12px] text-[#93C5FD] truncate">
                          <FileCode2 className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                          {fp}
                        </span>
                        <span className="text-[11px] text-[#8C95A6]">Open</span>
                      </button>
                    ))}
                  </div>
                )}
              </div>

              <div>
                <div className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6] mb-2">
                  Execution Trace
                </div>
                <div className="p-2.5 rounded bg-[#0B0E14] border border-[#1E2430] font-mono text-[11.5px] text-[#C8CFD9] space-y-1.5 max-h-[180px] overflow-y-auto">
                  {selectedTask.logs.map((line, i) => (
                    <div key={i} className="leading-snug">
                      {line}
                    </div>
                  ))}
                </div>
              </div>

              <div className="flex items-center gap-2 pt-1">
                {selectedTask.status === 'failed' && (
                  <button
                    type="button"
                    onClick={() => onRetryTask(selectedTask.id)}
                    className="flex-1 inline-flex items-center justify-center gap-1.5 px-3 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded"
                  >
                    <RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />
                    Retry Task
                  </button>
                )}
                {selectedTask.worktreeBranch !== 'main' && (
                  <button
                    type="button"
                    onClick={() => onMergeWorktree(selectedTask.worktreeBranch)}
                    className="flex-1 inline-flex items-center justify-center gap-1.5 px-3 py-1.5 text-[12px] font-medium text-[#D8DEE9] bg-[#161B26] hover:bg-[#1E2638] border border-[#2A3242] rounded"
                  >
                    <GitMerge className="w-3.5 h-3.5 text-[#22C55E]" aria-hidden="true" />
                    Merge Worktree
                  </button>
                )}
              </div>
            </div>
          ) : (
            <div className="p-5 text-[12.5px] text-[#6B7485]">
              Select any specialist agent node on the canvas to inspect its worktree, owned files, and logs.
            </div>
          )}
        </aside>
      </div>
    </div>
  );
}
