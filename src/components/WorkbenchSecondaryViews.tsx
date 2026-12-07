import { useMemo, useState } from 'react';
import {
  Check,
  Clock,
  Code2,
  Copy,
  Download,
  FileCode2,
  FolderGit2,
  GitBranch,
  GitCompareArrows,
  MessageSquare,
  Moon,
  Play,
  Plug,
  Plus,
  Search,
  Shield,
  Sliders,
  Sun,
  X,
} from 'lucide-react';
import type {
  ModelProfile,
  ProjectWorkspace,
  ProviderReadiness,
} from '../types/platform';
import type {
  RustManifestPayload,
  ScheduledAutomation,
  SessionThread,
  WorkbenchCustomizeConfig,
  WorkbenchTheme,
} from '../types/workbench';
import { rankWorkbenchSearch } from '../engine/workbenchStore';

/* ============================================================================
 * 1. PROJECTS & ISOLATED GIT WORKTREES VIEW
 * ============================================================================ */

interface ProjectsWorktreesViewProps {
  projects: ProjectWorkspace[];
  activeProject: ProjectWorkspace;
  threads: SessionThread[];
  onSelectProject: (projectId: string) => void;
  onStartThreadInWorktree: (branch: string, titleHint?: string) => void;
  onMergeWorktree: (branch: string) => void;
  onImportGitRepo: (repoUrl: string) => Promise<{ ok: boolean; error?: string }>;
  onSwitchToCodeIde: () => void;
}

export function ProjectsWorktreesView({
  projects,
  activeProject,
  threads,
  onSelectProject,
  onStartThreadInWorktree,
  onMergeWorktree,
  onImportGitRepo,
  onSwitchToCodeIde,
}: ProjectsWorktreesViewProps) {
  const [cloneUrl, setCloneUrl] = useState('');
  const [cloneBusy, setCloneBusy] = useState(false);
  const [cloneError, setCloneError] = useState<string | null>(null);

  const handleClone = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!cloneUrl.trim() || cloneBusy) return;
    setCloneBusy(true);
    setCloneError(null);
    const res = await onImportGitRepo(cloneUrl.trim());
    setCloneBusy(false);
    if (res.ok) {
      setCloneUrl('');
    } else {
      setCloneError(res.error ?? 'Failed to clone repository.');
    }
  };

  return (
    <div
      data-testid="workbench-projects-view"
      className="flex-1 min-h-0 overflow-y-auto px-6 md:px-10 py-10"
    >
      <div className="max-w-4xl mx-auto space-y-10">
        <header className="flex flex-wrap items-end justify-between gap-4 border-b border-[#E5E5E0] dark:border-[#2F2F2C] pb-6">
          <div className="space-y-1">
            <h1 className="font-display text-[30px] font-normal tracking-tight text-[#161615] dark:text-[#F2F2EE]">
              Projects &amp; Worktrees
            </h1>
            <p className="text-[14px] text-[#5C5C57] dark:text-[#A6A69E]">
              Organize repositories, spin up conflict-free Git worktrees, or clone any public HTTPS repo to disk.
            </p>
          </div>
          <button
            type="button"
            onClick={onSwitchToCodeIde}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] text-[13px] font-medium text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] whitespace-nowrap shrink-0 transition-colors"
          >
            <Code2 className="w-4 h-4" aria-hidden="true" />
            Open Full Code IDE
          </button>
        </header>

        {/* Clone Public HTTPS Repository */}
        <section className="space-y-2.5">
          <h2 className="text-[13px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
            Clone Public Git Repository
          </h2>
          <form onSubmit={handleClone} className="flex flex-wrap items-center gap-2.5">
            <input
              type="url"
              value={cloneUrl}
              onChange={(e) => setCloneUrl(e.target.value)}
              placeholder="https://github.com/owner/repository.git"
              className="flex-1 min-w-[260px] px-3.5 py-2.5 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] font-mono text-[13px] text-[#161615] dark:text-[#F2F2EE] focus:outline-none focus:border-[#2563EB]"
            />
            <button
              type="submit"
              disabled={cloneBusy || !cloneUrl.trim()}
              className="px-4 py-2.5 rounded-lg text-[13px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90 disabled:opacity-40 whitespace-nowrap shrink-0"
            >
              {cloneBusy ? 'Cloning...' : 'Clone Repository'}
            </button>
          </form>
          {cloneError && (
            <p className="text-[12.5px] text-[#B91C1C] dark:text-[#F87171]">{cloneError}</p>
          )}
        </section>

        {/* Active Repositories */}
        <section className="space-y-3">
          <h2 className="text-[13px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
            Local Workspaces ({projects.length})
          </h2>
          <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220]">
            {projects.map((proj) => {
              const isActive = proj.id === activeProject.id;
              const modified = proj.files.filter((f) => f.content !== f.originalContent).length;
              const repoThreads = threads.filter((t) => t.projectId === proj.id).length;
              return (
                <div
                  key={proj.id}
                  className="p-5 flex flex-wrap items-center justify-between gap-4"
                >
                  <div className="space-y-1 min-w-0">
                    <div className="flex items-center gap-2.5">
                      <FolderGit2 className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E] shrink-0" aria-hidden="true" />
                      <span className="text-[15px] font-semibold text-[#161615] dark:text-[#F2F2EE]">
                        {proj.name}
                      </span>
                      {isActive && (
                        <span className="text-[12px] text-[#2563EB] dark:text-[#60A5FA] font-medium">
                          Active
                        </span>
                      )}
                    </div>
                    <p className="text-[13px] text-[#5C5C57] dark:text-[#A6A69E]">
                      {proj.description}
                    </p>
                    <div className="flex flex-wrap items-center gap-2 text-[12px] font-mono text-[#8A8A82] tabular-nums">
                      <span>{proj.slug}</span>
                      <span aria-hidden="true">·</span>
                      <span>{proj.defaultBranch}</span>
                      <span aria-hidden="true">·</span>
                      <span>{proj.files.length} files</span>
                      <span aria-hidden="true">·</span>
                      <span>{modified} modified</span>
                      <span aria-hidden="true">·</span>
                      <span>{repoThreads} threads</span>
                    </div>
                  </div>
                  <div className="flex items-center gap-2 shrink-0">
                    {!isActive && (
                      <button
                        type="button"
                        onClick={() => onSelectProject(proj.id)}
                        className="px-3.5 py-1.5 rounded-lg border border-[#E5E5E0] dark:border-[#3A3A36] text-[13px] font-medium text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
                      >
                        Switch Workspace
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => {
                        if (!isActive) onSelectProject(proj.id);
                        onStartThreadInWorktree(proj.defaultBranch);
                      }}
                      className="px-3.5 py-1.5 rounded-lg text-[13px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90"
                    >
                      New Session
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </section>

        {/* Active Project Worktrees */}
        <section className="space-y-3">
          <h2 className="text-[13px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
            Isolated Git Worktrees in {activeProject.slug} ({activeProject.worktrees.length})
          </h2>
          <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220]">
            {activeProject.worktrees.map((wt) => (
              <div
                key={wt.branch}
                className="p-4 flex flex-wrap items-center justify-between gap-4"
              >
                <div className="space-y-1 min-w-0">
                  <div className="flex items-center gap-2.5 font-mono text-[13px] text-[#161615] dark:text-[#F2F2EE]">
                    <GitBranch className="w-3.5 h-3.5 text-[#5C5C57] shrink-0" aria-hidden="true" />
                    <span className="font-medium">{wt.branch}</span>
                    <span aria-hidden="true" className="text-[#8A8A82]">·</span>
                    <span className="font-sans text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                      {wt.agentName}
                    </span>
                    <span aria-hidden="true" className="text-[#8A8A82]">·</span>
                    <span
                      className={`font-sans text-[12px] ${
                        wt.status === 'merged'
                          ? 'text-[#15803D] dark:text-[#4ADE80]'
                          : 'text-[#5C5C57] dark:text-[#A6A69E]'
                      }`}
                    >
                      {wt.status.replace(/_/g, ' ')}
                    </span>
                  </div>
                  <div className="font-mono text-[12px] text-[#8A8A82]">
                    Owned files: {wt.ownedFiles.join(', ') || 'None'}
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <button
                    type="button"
                    onClick={() => onStartThreadInWorktree(wt.branch, `Continue work in ${wt.branch}`)}
                    className="px-3 py-1.5 rounded-lg border border-[#E5E5E0] dark:border-[#3A3A36] text-[12.5px] text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
                  >
                    Open Thread
                  </button>
                  {wt.status !== 'merged' && (
                    <button
                      type="button"
                      onClick={() => onMergeWorktree(wt.branch)}
                      className="px-3 py-1.5 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90"
                    >
                      Merge (--no-ff)
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        </section>
      </div>
    </div>
  );
}

/* ============================================================================
 * 2. SCHEDULED AUTOMATIONS & PR REVIEW QUEUE VIEW
 * ============================================================================ */

interface ScheduledAutomationsViewProps {
  automations: ScheduledAutomation[];
  threads: SessionThread[];
  project: ProjectWorkspace;
  onToggleAutomation: (id: string) => void;
  onRunAutomationNow: (automation: ScheduledAutomation) => void;
  onAddAutomation: (input: { name: string; cadence: string; prompt: string }) => void;
  onOpenThreadDiff: (threadId: string) => void;
  onMergeWorktree: (branch: string) => void;
}

export function ScheduledAutomationsView({
  automations,
  threads,
  project,
  onToggleAutomation,
  onRunAutomationNow,
  onAddAutomation,
  onOpenThreadDiff,
  onMergeWorktree,
}: ScheduledAutomationsViewProps) {
  const [showNewForm, setShowNewForm] = useState(false);
  const [name, setName] = useState('');
  const [cadence, setCadence] = useState('Daily · 08:30');
  const [prompt, setPrompt] = useState('');

  const reviewQueue = threads.filter(
    (t) => t.status === 'ready_for_review' || t.status === 'awaiting_approval'
  );

  return (
    <div
      data-testid="workbench-scheduled-view"
      className="flex-1 min-h-0 overflow-y-auto px-6 md:px-10 py-10"
    >
      <div className="max-w-4xl mx-auto space-y-10">
        <header className="flex flex-wrap items-end justify-between gap-4 border-b border-[#E5E5E0] dark:border-[#2F2F2C] pb-6">
          <div className="space-y-1">
            <h1 className="font-display text-[30px] font-normal tracking-tight text-[#161615] dark:text-[#F2F2EE]">
              Automations &amp; Review Queue
            </h1>
            <p className="text-[14px] text-[#5C5C57] dark:text-[#A6A69E]">
              Recurring background agent tasks in isolated Git worktrees, plus completed branches awaiting review.
            </p>
          </div>
          <button
            type="button"
            onClick={() => setShowNewForm((v) => !v)}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-[13px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90 whitespace-nowrap shrink-0"
          >
            <Plus className="w-4 h-4" aria-hidden="true" />
            New Automation
          </button>
        </header>

        {showNewForm && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (!name.trim() || !prompt.trim()) return;
              onAddAutomation({ name: name.trim(), cadence: cadence.trim() || 'Daily', prompt: prompt.trim() });
              setName('');
              setPrompt('');
              setShowNewForm(false);
            }}
            className="p-5 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] space-y-3"
          >
            <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Automation name (e.g., Security & Secret Sweep)"
                className="md:col-span-2 px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] text-[13px] text-[#161615] dark:text-[#F2F2EE]"
              />
              <input
                type="text"
                value={cadence}
                onChange={(e) => setCadence(e.target.value)}
                placeholder="Cadence (e.g., Daily · 08:30)"
                className="px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] text-[13px] text-[#161615] dark:text-[#F2F2EE]"
              />
            </div>
            <textarea
              rows={2}
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              placeholder="Describe what the background agent should check, fix, and test in its worktree..."
              className="w-full px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] text-[13px] text-[#161615] dark:text-[#F2F2EE] resize-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowNewForm(false)}
                className="px-3 py-1.5 text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E]"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={!name.trim() || !prompt.trim()}
                className="px-3.5 py-1.5 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] disabled:opacity-40"
              >
                Save Automation
              </button>
            </div>
          </form>
        )}

        {/* Ready-for-Review Queue */}
        <section className="space-y-3">
          <h2 className="text-[13px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
            Ready for Review ({reviewQueue.length})
          </h2>
          {reviewQueue.length === 0 ? (
            <div className="p-6 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] text-[13.5px] text-[#5C5C57] dark:text-[#A6A69E]">
              All worktree threads have been reviewed and merged.
            </div>
          ) : (
            <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220]">
              {reviewQueue.map((t) => {
                const wt = project.worktrees.find((w) => w.branch === t.worktreeBranch);
                return (
                  <div
                    key={t.id}
                    className="p-4 flex flex-wrap items-center justify-between gap-4"
                  >
                    <div className="space-y-0.5 min-w-0">
                      <div className="text-[14px] font-medium text-[#161615] dark:text-[#F2F2EE]">
                        {t.title}
                      </div>
                      <div className="flex flex-wrap items-center gap-2 text-[12px] text-[#5C5C57] dark:text-[#A6A69E]">
                        <span className="font-mono">{t.worktreeBranch}</span>
                        <span aria-hidden="true">·</span>
                        <span
                          className={
                            t.status === 'awaiting_approval'
                              ? 'text-[#B45309] dark:text-[#FBBF24]'
                              : 'text-[#15803D] dark:text-[#4ADE80]'
                          }
                        >
                          {t.status === 'awaiting_approval' ? 'Awaiting approval' : 'Ready for diff review'}
                        </span>
                        <span aria-hidden="true">·</span>
                        <span>{t.updatedAt}</span>
                      </div>
                    </div>
                    <div className="flex items-center gap-2 shrink-0">
                      <button
                        type="button"
                        onClick={() => onOpenThreadDiff(t.id)}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-[#E5E5E0] dark:border-[#3A3A36] text-[12.5px] font-medium text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
                      >
                        <GitCompareArrows className="w-3.5 h-3.5" aria-hidden="true" />
                        Inspect Diff
                      </button>
                      {wt && wt.status !== 'merged' && (
                        <button
                          type="button"
                          onClick={() => onMergeWorktree(wt.branch)}
                          className="px-3 py-1.5 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413]"
                        >
                          Merge
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>

        {/* Scheduled Tasks */}
        <section className="space-y-3">
          <h2 className="text-[13px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
            Scheduled Automations ({automations.length})
          </h2>
          <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220]">
            {automations.map((auto) => (
              <div
                key={auto.id}
                className="p-5 flex flex-wrap items-start justify-between gap-4"
              >
                <div className="space-y-1 max-w-xl">
                  <div className="flex items-center gap-2.5">
                    <Clock className="w-4 h-4 text-[#5C5C57] dark:text-[#A6A69E] shrink-0" aria-hidden="true" />
                    <span className="text-[14.5px] font-medium text-[#161615] dark:text-[#F2F2EE]">
                      {auto.name}
                    </span>
                  </div>
                  <p className="text-[13px] text-[#5C5C57] dark:text-[#A6A69E]">
                    {auto.description}
                  </p>
                  <div className="flex flex-wrap items-center gap-2 text-[12px] text-[#8A8A82]">
                    <span>{auto.cadence}</span>
                    <span aria-hidden="true">·</span>
                    <span>Isolated worktree</span>
                    <span aria-hidden="true">·</span>
                    <span>Last run: {auto.lastRunAt}</span>
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <button
                    type="button"
                    onClick={() => onToggleAutomation(auto.id)}
                    className={`px-3 py-1.5 rounded-lg border text-[12.5px] font-medium transition-colors ${
                      auto.enabled
                        ? 'border-[#E5E5E0] dark:border-[#3A3A36] text-[#15803D] dark:text-[#4ADE80]'
                        : 'border-[#E5E5E0] dark:border-[#3A3A36] text-[#8A8A82]'
                    }`}
                  >
                    {auto.enabled ? 'Enabled' : 'Paused'}
                  </button>
                  <button
                    type="button"
                    data-testid={`run-automation-${auto.id}`}
                    onClick={() => onRunAutomationNow(auto)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90"
                  >
                    <Play className="w-3 h-3" aria-hidden="true" />
                    Run Now
                  </button>
                </div>
              </div>
            ))}
          </div>
        </section>
      </div>
    </div>
  );
}

/* ============================================================================
 * 3. CUSTOMIZE HUB (AGENTS.md, HOOKS, MCP CONNECTORS, MODELS & PURE RUST v3)
 * ============================================================================ */

type CustomizeTab = 'memory' | 'hooks' | 'mcp' | 'models_rust';

interface CustomizeHubViewProps {
  config: WorkbenchCustomizeConfig;
  models: ModelProfile[];
  providerReadiness: ProviderReadiness;
  rustManifest: RustManifestPayload | null;
  onUpdateConfig: (next: WorkbenchCustomizeConfig) => void;
}

export function CustomizeHubView({
  config,
  models,
  providerReadiness,
  rustManifest,
  onUpdateConfig,
}: CustomizeHubViewProps) {
  const [tab, setTab] = useState<CustomizeTab>('memory');
  const [savedNotice, setSavedNotice] = useState(false);

  // New hook state
  const [hookEvent, setHookEvent] = useState<'PreToolUse' | 'PostToolUse' | 'Stop'>('PostToolUse');
  const [hookMatcher, setHookMatcher] = useState('');
  const [hookCmd, setHookCmd] = useState('');

  // New MCP server state
  const [mcpName, setMcpName] = useState('');
  const [mcpCmd, setMcpCmd] = useState('npx');
  const [mcpArgs, setMcpArgs] = useState('-y @modelcontextprotocol/server-filesystem .');

  // Rust source viewer
  const [showRustSource, setShowRustSource] = useState(false);
  const [selectedRustPath, setSelectedRustPath] = useState(
    'castforge-native/src/engine/autonomous_agent.rs'
  );
  const [copiedPath, setCopiedPath] = useState<string | null>(null);

  const selectedRustFile =
    rustManifest?.files.find((f) => f.path === selectedRustPath) ?? rustManifest?.files[0] ?? null;

  const tabs: Array<{ id: CustomizeTab; label: string; icon: typeof Sliders }> = [
    { id: 'memory', label: 'AGENTS.md Memory', icon: FileCode2 },
    { id: 'hooks', label: 'Lifecycle Hooks', icon: Shield },
    { id: 'mcp', label: 'MCP Connectors', icon: Plug },
    { id: 'models_rust', label: 'Models & Pure Rust v3', icon: Sliders },
  ];

  return (
    <div
      data-testid="workbench-customize-view"
      className="flex-1 min-h-0 overflow-y-auto px-6 md:px-10 py-10"
    >
      <div className="max-w-4xl mx-auto space-y-8">
        <header className="space-y-4 border-b border-[#E5E5E0] dark:border-[#2F2F2C] pb-5">
          <div className="space-y-1">
            <h1 className="font-display text-[30px] font-normal tracking-tight text-[#161615] dark:text-[#F2F2EE]">
              Customize
            </h1>
            <p className="text-[14px] text-[#5C5C57] dark:text-[#A6A69E]">
              Configure persistent repository memory, deterministic agent hooks, MCP servers, and multi-model routing.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {tabs.map((item) => {
              const Icon = item.icon;
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  data-testid={`customize-tab-${item.id}`}
                  onClick={() => setTab(item.id)}
                  className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-[13px] whitespace-nowrap shrink-0 transition-colors ${
                    active
                      ? 'bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] font-medium'
                      : 'text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#262624]'
                  }`}
                >
                  <Icon className="w-3.5 h-3.5" aria-hidden="true" />
                  {item.label}
                </button>
              );
            })}
          </div>
        </header>

        {/* 1. AGENTS.md / CLAUDE.md MEMORY */}
        {tab === 'memory' && (
          <section className="space-y-4">
            <div className="flex items-center justify-between">
              <div className="text-[13.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                Automatically injected into every session thread and worktree subagent.
              </div>
              <button
                type="button"
                onClick={() => {
                  setSavedNotice(true);
                  window.setTimeout(() => setSavedNotice(false), 1800);
                }}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413]"
              >
                {savedNotice ? (
                  <>
                    <Check className="w-3.5 h-3.5" />
                    Saved to Workspace
                  </>
                ) : (
                  'Save AGENTS.md'
                )}
              </button>
            </div>
            <textarea
              rows={14}
              value={config.agentsMd}
              onChange={(e) => onUpdateConfig({ ...config, agentsMd: e.target.value })}
              className="w-full p-4 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] font-mono text-[13px] leading-relaxed text-[#161615] dark:text-[#F2F2EE] focus:outline-none focus:border-[#2563EB]"
            />
          </section>
        )}

        {/* 2. DETERMINISTIC LIFECYCLE HOOKS */}
        {tab === 'hooks' && (
          <section className="space-y-6">
            <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220]">
              {config.hooks.map((hook) => (
                <div
                  key={hook.id}
                  className="p-4 flex flex-wrap items-start justify-between gap-4"
                >
                  <div className="space-y-1 min-w-0">
                    <div className="flex flex-wrap items-center gap-2 font-mono text-[12.5px]">
                      <span className="font-semibold text-[#161615] dark:text-[#F2F2EE]">
                        {hook.event}
                      </span>
                      <span aria-hidden="true" className="text-[#8A8A82]">·</span>
                      <span className="text-[#2563EB] dark:text-[#60A5FA]">{hook.matcher}</span>
                    </div>
                    <p className="text-[13px] text-[#5C5C57] dark:text-[#A6A69E]">
                      {hook.description}
                    </p>
                    <code className="block font-mono text-[12px] text-[#8A8A82]">
                      $ {hook.command}
                    </code>
                  </div>
                  <button
                    type="button"
                    disabled={hook.locked}
                    onClick={() =>
                      onUpdateConfig({
                        ...config,
                        hooks: config.hooks.map((h) =>
                          h.id === hook.id ? { ...h, enabled: !h.enabled } : h
                        ),
                      })
                    }
                    className={`px-3 py-1 rounded-lg border text-[12px] font-medium shrink-0 ${
                      hook.enabled
                        ? 'border-[#E5E5E0] dark:border-[#3A3A36] text-[#15803D] dark:text-[#4ADE80]'
                        : 'border-[#E5E5E0] dark:border-[#3A3A36] text-[#8A8A82]'
                    } disabled:opacity-60`}
                  >
                    {hook.locked ? 'Enforced' : hook.enabled ? 'Active' : 'Disabled'}
                  </button>
                </div>
              ))}
            </div>

            <form
              onSubmit={(e) => {
                e.preventDefault();
                if (!hookMatcher.trim() || !hookCmd.trim()) return;
                onUpdateConfig({
                  ...config,
                  hooks: [
                    ...config.hooks,
                    {
                      id: `hook-${Date.now()}`,
                      event: hookEvent,
                      matcher: hookMatcher.trim(),
                      command: hookCmd.trim(),
                      description: `Custom ${hookEvent} deterministic rule.`,
                      enabled: true,
                    },
                  ],
                });
                setHookMatcher('');
                setHookCmd('');
              }}
              className="p-4 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] grid grid-cols-1 md:grid-cols-12 gap-2.5"
            >
              <select
                value={hookEvent}
                onChange={(e) => setHookEvent(e.target.value as 'PreToolUse' | 'PostToolUse' | 'Stop')}
                className="md:col-span-3 px-2.5 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]"
              >
                <option value="PreToolUse">PreToolUse</option>
                <option value="PostToolUse">PostToolUse</option>
                <option value="Stop">Stop</option>
              </select>
              <input
                type="text"
                value={hookMatcher}
                onChange={(e) => setHookMatcher(e.target.value)}
                placeholder="Tool matcher (e.g., edit_file *.rs)"
                className="md:col-span-4 px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]"
              />
              <input
                type="text"
                value={hookCmd}
                onChange={(e) => setHookCmd(e.target.value)}
                placeholder="Command (e.g., cargo check)"
                className="md:col-span-3 px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]"
              />
              <button
                type="submit"
                disabled={!hookMatcher.trim() || !hookCmd.trim()}
                className="md:col-span-2 px-3 py-2 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] disabled:opacity-40"
              >
                Add Hook
              </button>
            </form>
          </section>
        )}

        {/* 3. MCP CONNECTORS (.mcp.json) */}
        {tab === 'mcp' && (
          <section className="space-y-6">
            <form
              onSubmit={(e) => {
                e.preventDefault();
                if (!mcpName.trim()) return;
                onUpdateConfig({
                  ...config,
                  mcpConnectors: [
                    ...config.mcpConnectors,
                    {
                      name: mcpName.trim(),
                      command: mcpCmd.trim() || 'npx',
                      args: mcpArgs.trim(),
                      enabled: true,
                      tools: [{ name: 'tools/list', description: 'Discovered on stdio JSON-RPC handshake' }],
                    },
                  ],
                });
                setMcpName('');
              }}
              className="p-4 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] grid grid-cols-1 md:grid-cols-12 gap-2.5"
            >
              <input
                type="text"
                value={mcpName}
                onChange={(e) => setMcpName(e.target.value)}
                placeholder="Server name (e.g., linear)"
                className="md:col-span-3 px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]"
              />
              <input
                type="text"
                value={mcpCmd}
                onChange={(e) => setMcpCmd(e.target.value)}
                placeholder="Command"
                className="md:col-span-2 px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]"
              />
              <input
                type="text"
                value={mcpArgs}
                onChange={(e) => setMcpArgs(e.target.value)}
                placeholder="Arguments"
                className="md:col-span-5 px-3 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] font-mono text-[12.5px] text-[#161615] dark:text-[#F2F2EE]"
              />
              <button
                type="submit"
                disabled={!mcpName.trim()}
                className="md:col-span-2 px-3 py-2 rounded-lg text-[12.5px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] disabled:opacity-40"
              >
                Add Server
              </button>
            </form>

            <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220]">
              {config.mcpConnectors.map((srv) => (
                <div key={srv.name} className="p-5 space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap items-center gap-2.5">
                      <span className="text-[14.5px] font-semibold text-[#161615] dark:text-[#F2F2EE]">
                        {srv.name}
                      </span>
                      <code className="font-mono text-[12px] text-[#5C5C57] dark:text-[#A6A69E]">
                        {srv.command} {srv.args}
                      </code>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        onUpdateConfig({
                          ...config,
                          mcpConnectors: config.mcpConnectors.map((s) =>
                            s.name === srv.name ? { ...s, enabled: !s.enabled } : s
                          ),
                        })
                      }
                      className={`px-3 py-1 rounded-lg border text-[12px] font-medium ${
                        srv.enabled
                          ? 'border-[#E5E5E0] dark:border-[#3A3A36] text-[#15803D] dark:text-[#4ADE80]'
                          : 'border-[#E5E5E0] dark:border-[#3A3A36] text-[#8A8A82]'
                      }`}
                    >
                      {srv.enabled ? `Connected · ${srv.tools.length} tools` : 'Disabled'}
                    </button>
                  </div>
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                    {srv.tools.map((t) => (
                      <div
                        key={t.name}
                        className="px-3 py-2 rounded-lg bg-[#F9F9F8] dark:bg-[#191918] text-[12px]"
                      >
                        <div className="font-mono text-[#161615] dark:text-[#F2F2EE]">{t.name}</div>
                        <div className="text-[#5C5C57] dark:text-[#A6A69E]">{t.description}</div>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          </section>
        )}

        {/* 4. MULTI-PROVIDER GATEWAY & PURE RUST v3 NATIVE DESKTOP */}
        {tab === 'models_rust' && (
          <section className="space-y-8">
            <div className="space-y-3">
              <h2 className="text-[13px] font-medium text-[#5C5C57] dark:text-[#A6A69E]">
                Multi-Model Routing ({models.length} Profiles · Zero Vendor Lock-In)
              </h2>
              <div className="divide-y divide-[#E5E5E0] dark:divide-[#2F2F2C] rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220]">
                {(
                  [
                    { key: 'gemini', label: 'Google Gemini', detail: 'Native functionDeclarations & web grounding' },
                    { key: 'anthropic', label: 'Anthropic Claude', detail: 'Prompt caching & deep architecture edits' },
                    { key: 'openai', label: 'OpenAI GPT-5 Codex', detail: 'Structured tool-calling & code review' },
                    { key: 'deepseek', label: 'DeepSeek Reasoner', detail: 'Compiler diagnostics & verification proofs' },
                    { key: 'qwen', label: 'Qwen Coder', detail: 'Multi-language refactoring & tests' },
                    { key: 'ollama', label: 'Local Ollama', detail: '100% offline local inference · $0.00 cost' },
                  ] as const
                ).map((p) => (
                  <div key={p.key} className="px-4 py-3 flex items-center justify-between gap-4">
                    <div>
                      <div className="text-[14px] font-medium text-[#161615] dark:text-[#F2F2EE]">
                        {p.label}
                      </div>
                      <div className="text-[12.5px] text-[#5C5C57] dark:text-[#A6A69E]">{p.detail}</div>
                    </div>
                    <span
                      className={`font-mono text-[12px] ${
                        providerReadiness[p.key]
                          ? 'text-[#15803D] dark:text-[#4ADE80]'
                          : 'text-[#8A8A82]'
                      }`}
                    >
                      {providerReadiness[p.key] ? 'Ready' : 'Standby'}
                    </span>
                  </div>
                ))}
              </div>
            </div>

            {/* Pure Rust v3 Desktop & CLI Binary Package */}
            <div className="p-6 rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] space-y-4">
              <div className="flex flex-wrap items-start justify-between gap-4">
                <div className="space-y-1 max-w-xl">
                  <h3 className="text-[16px] font-semibold text-[#161615] dark:text-[#F2F2EE]">
                    Pure Rust v3 Native Windows Desktop &amp; CLI
                  </h3>
                  <p className="text-[13.5px] text-[#5C5C57] dark:text-[#A6A69E]">
                    Zero Electron, zero Node.js, zero GC pauses. Dual compiled native binaries (
                    <code className="font-mono text-[12px]">castforge-native.exe</code> +{' '}
                    <code className="font-mono text-[12px]">castforge.exe</code>) with Windows ConPTY,
                    DPAPI vault, 50k-file BM25 indexing, and native stdio MCP client.
                  </p>
                  <div className="font-mono text-[12px] text-[#8A8A82] tabular-nums">
                    {rustManifest
                      ? `${rustManifest.moduleCount} Rust source files · ${rustManifest.totalLines.toLocaleString()} lines · x86_64-pc-windows-msvc`
                      : '29 Rust source files · x86_64-pc-windows-msvc'}
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <button
                    type="button"
                    onClick={() => setShowRustSource((v) => !v)}
                    className="px-3.5 py-2 rounded-lg border border-[#E5E5E0] dark:border-[#3A3A36] text-[13px] font-medium text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
                  >
                    {showRustSource ? 'Hide Source' : 'Inspect Rust Source'}
                  </button>
                  <a
                    href="/api/rust-native/download.zip"
                    download="Castforge-v3-PureRust-Desktop-CLI.zip"
                    data-testid="customize-download-rust-zip"
                    className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-[13px] font-medium bg-[#18181B] dark:bg-[#F2F2EE] text-white dark:text-[#141413] hover:opacity-90"
                  >
                    <Download className="w-4 h-4" aria-hidden="true" />
                    Download .zip
                  </a>
                </div>
              </div>

              {showRustSource && rustManifest && (
                <div className="grid grid-cols-1 md:grid-cols-12 rounded-lg border border-[#E5E5E0] dark:border-[#2F2F2C] overflow-hidden h-[420px]">
                  <div className="md:col-span-4 border-r border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#F9F9F8] dark:bg-[#191918] overflow-y-auto p-2 space-y-0.5">
                    {rustManifest.files.map((rf) => (
                      <button
                        key={rf.path}
                        type="button"
                        onClick={() => setSelectedRustPath(rf.path)}
                        className={`w-full text-left px-2.5 py-1.5 rounded-md font-mono text-[11.5px] flex items-center justify-between gap-2 ${
                          selectedRustFile?.path === rf.path
                            ? 'bg-[#FFFFFF] dark:bg-[#262624] text-[#161615] dark:text-[#F2F2EE] font-medium'
                            : 'text-[#5C5C57] dark:text-[#A6A69E] hover:bg-[#EFEFED] dark:hover:bg-[#222220]'
                        }`}
                      >
                        <span className="truncate">{rf.label}</span>
                        <span className="text-[#8A8A82] tabular-nums shrink-0">{rf.lines}L</span>
                      </button>
                    ))}
                  </div>
                  <div className="md:col-span-8 flex flex-col min-h-0 bg-[#FFFFFF] dark:bg-[#1E1E1C]">
                    {selectedRustFile && (
                      <>
                        <div className="px-3.5 py-2 border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex items-center justify-between gap-2">
                          <span className="font-mono text-[12px] text-[#5C5C57] dark:text-[#A6A69E] truncate">
                            {selectedRustFile.path}
                          </span>
                          <button
                            type="button"
                            onClick={() => {
                              navigator.clipboard?.writeText(selectedRustFile.content).catch(() => {});
                              setCopiedPath(selectedRustFile.path);
                              window.setTimeout(() => setCopiedPath(null), 1500);
                            }}
                            className="inline-flex items-center gap-1 text-[12px] text-[#5C5C57] dark:text-[#A6A69E] hover:text-[#161615] dark:hover:text-white shrink-0"
                          >
                            {copiedPath === selectedRustFile.path ? (
                              <>
                                <Check className="w-3.5 h-3.5 text-[#15803D]" />
                                Copied
                              </>
                            ) : (
                              <>
                                <Copy className="w-3.5 h-3.5" />
                                Copy
                              </>
                            )}
                          </button>
                        </div>
                        <pre className="flex-1 overflow-auto p-3.5 font-mono text-[11.5px] leading-relaxed text-[#161615] dark:text-[#E5E5E0]">
                          {selectedRustFile.content}
                        </pre>
                      </>
                    )}
                  </div>
                </div>
              )}
            </div>
          </section>
        )}
      </div>
    </div>
  );
}

/* ============================================================================
 * 4. GLOBAL SEARCH & QUICK COMMAND MODAL (Ctrl+K)
 * ============================================================================ */

interface WorkbenchSearchModalProps {
  open: boolean;
  theme: WorkbenchTheme;
  threads: SessionThread[];
  project: ProjectWorkspace;
  rustManifest: RustManifestPayload | null;
  onClose: () => void;
  onSelectThread: (threadId: string) => void;
  onOpenFileInDrawer: (path: string) => void;
  onNewSession: () => void;
  onToggleTheme: () => void;
  onCreateCheckpoint: () => void;
  onSwitchToCodeIde: () => void;
}

export function WorkbenchSearchModal({
  open,
  theme,
  threads,
  project,
  rustManifest,
  onClose,
  onSelectThread,
  onOpenFileInDrawer,
  onNewSession,
  onToggleTheme,
  onCreateCheckpoint,
  onSwitchToCodeIde,
}: WorkbenchSearchModalProps) {
  const [query, setQuery] = useState('');

  const hits = useMemo(
    () => rankWorkbenchSearch(query, threads, project, rustManifest?.files ?? []),
    [query, threads, project, rustManifest]
  );

  if (!open) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Search sessions, files, and commands"
      data-testid="workbench-search-modal"
      className="fixed inset-0 z-50 bg-black/40 backdrop-blur-[2px] flex items-start justify-center pt-[12vh] px-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-full max-w-xl rounded-xl border border-[#E5E5E0] dark:border-[#2F2F2C] bg-[#FFFFFF] dark:bg-[#222220] shadow-2xl overflow-hidden">
        <div className="px-4 py-3 border-b border-[#E5E5E0] dark:border-[#2F2F2C] flex items-center gap-3">
          <Search className="w-4 h-4 text-[#8A8A82] shrink-0" aria-hidden="true" />
          <input
            type="text"
            autoFocus
            data-testid="workbench-search-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search threads, files, symbols, or Pure Rust v3 modules..."
            className="flex-1 bg-transparent text-[14px] text-[#161615] dark:text-[#F2F2EE] placeholder-[#8A8A82] focus:outline-none"
          />
          <button
            type="button"
            onClick={onClose}
            aria-label="Close search"
            className="p-1 text-[#8A8A82] hover:text-[#161615] dark:hover:text-white"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <div className="max-h-[420px] overflow-y-auto p-2 space-y-3">
          {/* Quick Actions */}
          <div className="px-2 pt-1 space-y-1">
            <div className="text-[11px] font-medium text-[#8A8A82] px-2 pb-0.5">Quick Actions</div>
            <div className="grid grid-cols-2 gap-1">
              <button
                type="button"
                onClick={() => {
                  onNewSession();
                  onClose();
                }}
                className="flex items-center gap-2 px-2.5 py-2 rounded-lg text-[13px] text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
              >
                <Plus className="w-3.5 h-3.5 text-[#5C5C57]" />
                New Session
              </button>
              <button
                type="button"
                onClick={() => {
                  onToggleTheme();
                  onClose();
                }}
                className="flex items-center gap-2 px-2.5 py-2 rounded-lg text-[13px] text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
              >
                {theme === 'light' ? (
                  <Moon className="w-3.5 h-3.5 text-[#5C5C57]" />
                ) : (
                  <Sun className="w-3.5 h-3.5 text-[#A6A69E]" />
                )}
                Switch to {theme === 'light' ? 'Dark' : 'Light'} Mode
              </button>
              <button
                type="button"
                onClick={() => {
                  onCreateCheckpoint();
                  onClose();
                }}
                className="flex items-center gap-2 px-2.5 py-2 rounded-lg text-[13px] text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
              >
                <Check className="w-3.5 h-3.5 text-[#5C5C57]" />
                Save Checkpoint
              </button>
              <button
                type="button"
                onClick={() => {
                  onSwitchToCodeIde();
                  onClose();
                }}
                className="flex items-center gap-2 px-2.5 py-2 rounded-lg text-[13px] text-[#161615] dark:text-[#F2F2EE] hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28]"
              >
                <Code2 className="w-3.5 h-3.5 text-[#5C5C57]" />
                Open Full Code IDE
              </button>
            </div>
          </div>

          {/* Ranked BM25 Search Results */}
          <div className="px-2 space-y-0.5">
            <div className="text-[11px] font-medium text-[#8A8A82] px-2 pb-1">
              {query.trim() ? `Matches (${hits.length})` : 'Recent Threads & Files'}
            </div>
            {hits.map((hit) => (
              <button
                key={hit.id}
                type="button"
                onClick={() => {
                  if (hit.kind === 'thread') {
                    onSelectThread(hit.targetId);
                  } else if (hit.kind === 'file') {
                    onOpenFileInDrawer(hit.targetId);
                  }
                  onClose();
                }}
                className="w-full text-left px-2.5 py-2 rounded-lg hover:bg-[#F2F2F0] dark:hover:bg-[#2B2B28] flex items-center justify-between gap-3"
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  {hit.kind === 'thread' ? (
                    <MessageSquare className="w-3.5 h-3.5 text-[#5C5C57] shrink-0" />
                  ) : (
                    <FileCode2 className="w-3.5 h-3.5 text-[#5C5C57] shrink-0" />
                  )}
                  <div className="min-w-0">
                    <div className="text-[13px] font-medium text-[#161615] dark:text-[#F2F2EE] truncate">
                      {hit.title}
                    </div>
                    <div className="text-[11.5px] text-[#8A8A82] truncate">{hit.subtitle}</div>
                  </div>
                </div>
                <span className="font-mono text-[11px] text-[#8A8A82] shrink-0">
                  {hit.kind === 'thread' ? 'Thread' : hit.kind === 'rust_module' ? 'Rust v3' : 'File'}
                </span>
              </button>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}
