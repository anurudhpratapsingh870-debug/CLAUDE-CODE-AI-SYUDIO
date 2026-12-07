import { useState } from 'react';
import { ArrowRight, Download, FolderGit2, Loader2, Plus, TerminalSquare } from 'lucide-react';
import type { ProjectWorkspace } from '../types/platform';

interface ProjectsWelcomeViewProps {
  projects: ProjectWorkspace[];
  activeProjectId: string;
  onOpenProject: (projectId: string) => void;
  onCreateProject: (input: {
    name: string;
    description: string;
    targetEnvironment: 'local' | 'cloud';
    template: 'ecommerce' | 'service' | 'pipeline';
  }) => void;
  onImportGitRepo: (repoUrl: string) => Promise<{ ok: boolean; error?: string }>;
}

const CAPABILITIES = [
  {
    index: '01',
    title: 'Intelligence Layer',
    summary:
      'Runs the real TypeScript compiler API, AST symbol indexer, and workspace grep before any agent writes a line of code.',
  },
  {
    index: '02',
    title: 'Agent Workforce',
    summary:
      'Multi-turn tool-calling ReAct agents inspect files, edit code, typecheck, and self-heal on real compiler or test failures.',
  },
  {
    index: '03',
    title: 'Execution Infrastructure',
    summary:
      'Real disk workspaces, live streaming terminal with Stop Process, Git repo cloning, and on-disk Node/TSX test execution.',
  },
  {
    index: '04',
    title: 'Orchestration System',
    summary:
      'Dependency-ordered task graphs, workspace checkpoint rollbacks, per-hunk diff review, and multi-provider model routing.',
  },
  {
    index: '05',
    title: 'Verification & Governance',
    summary:
      'Explicit policy gates, immutable credential isolation, static security scanning, and full audit trails prior to merge.',
  },
];

export function ProjectsWelcomeView({
  projects,
  activeProjectId,
  onOpenProject,
  onCreateProject,
  onImportGitRepo,
}: ProjectsWelcomeViewProps) {
  const [showCreateForm, setShowCreateForm] = useState(false);
  const [showImportForm, setShowImportForm] = useState(false);
  const [repoUrl, setRepoUrl] = useState('');
  const [isImporting, setIsImporting] = useState(false);
  const [importError, setImportError] = useState('');

  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [targetEnvironment, setTargetEnvironment] = useState<'local' | 'cloud'>('cloud');
  const [template, setTemplate] = useState<'ecommerce' | 'service' | 'pipeline'>('service');
  const [formError, setFormError] = useState('');

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (name.trim().length < 2) {
      setFormError('Enter a project name with at least 2 characters.');
      return;
    }
    if (description.trim().length < 8) {
      setFormError('Provide a short engineering description (at least 8 characters).');
      return;
    }
    setFormError('');
    onCreateProject({
      name: name.trim(),
      description: description.trim(),
      targetEnvironment,
      template,
    });
    setName('');
    setDescription('');
    setShowCreateForm(false);
  };

  const handleImportSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleaned = repoUrl.trim();
    if (!cleaned.startsWith('https://')) {
      setImportError('Enter a public HTTPS Git repository URL (e.g. https://github.com/org/repo).');
      return;
    }
    setImportError('');
    setIsImporting(true);
    try {
      const res = await onImportGitRepo(cleaned);
      if (!res.ok) {
        setImportError(res.error ?? 'Failed to clone repository.');
      } else {
        setRepoUrl('');
        setShowImportForm(false);
      }
    } finally {
      setIsImporting(false);
    }
  };

  return (
    <main className="flex-1 overflow-y-auto bg-[#0C0E12]">
      <div className="max-w-[1200px] mx-auto px-8 py-10">
        {/* Hero / Welcome Header */}
        <div className="flex flex-col md:flex-row md:items-end justify-between gap-6 pb-8 border-b border-[#242A36]">
          <div className="max-w-2xl">
            <p className="text-[13px] font-medium text-[#60A5FA] mb-2">
              Autonomous Software Engineering Workspace
            </p>
            <h1 className="font-display text-3xl md:text-4xl font-semibold tracking-tight text-white leading-tight">
              Convert complex engineering briefs into verified software
            </h1>
            <p className="mt-3 text-[15px] text-[#9AA3B2] leading-relaxed">
              Select a repository or import a public Git repo to edit on real disk, run autonomous
              self-healing agents, and verify every hunk with TypeScript compiler checks and tests.
            </p>
          </div>
          <div className="flex items-center gap-2.5 shrink-0 flex-wrap">
            <button
              type="button"
              data-testid="toggle-import-git-btn"
              onClick={() => {
                setShowImportForm((v) => !v);
                setShowCreateForm(false);
              }}
              className="inline-flex items-center gap-2 px-3.5 py-2 text-[13px] font-medium text-[#E6E9EF] bg-[#151921] hover:bg-[#1B202B] border border-[#2A3242] rounded-md transition-colors whitespace-nowrap shrink-0"
            >
              <Download className="w-4 h-4 text-[#60A5FA]" aria-hidden="true" />
              {showImportForm ? 'Close Import' : 'Import Git Repo'}
            </button>
            <button
              type="button"
              onClick={() => {
                setShowCreateForm((v) => !v);
                setShowImportForm(false);
              }}
              className="inline-flex items-center gap-2 px-3.5 py-2 text-[13px] font-medium text-[#E6E9EF] bg-[#151921] hover:bg-[#1B202B] border border-[#2A3242] rounded-md transition-colors whitespace-nowrap shrink-0"
            >
              <Plus className="w-4 h-4" aria-hidden="true" />
              {showCreateForm ? 'Close Form' : 'New Workspace'}
            </button>
            <button
              type="button"
              onClick={() => onOpenProject(activeProjectId)}
              className="inline-flex items-center gap-2 px-4 py-2 text-[13px] font-medium text-white bg-[#3B82F6] hover:bg-[#2563EB] rounded-md transition-colors whitespace-nowrap shrink-0"
            >
              Open Active IDE
              <ArrowRight className="w-4 h-4" aria-hidden="true" />
            </button>
          </div>
        </div>

        {/* Inline Import Public Git Repo Form */}
        {showImportForm && (
          <section
            aria-label="Import public Git repository"
            data-testid="import-git-section"
            className="mt-8 p-6 bg-[#11141A] border border-[#242A36] rounded-lg space-y-4"
          >
            <div>
              <h2 className="font-display text-base font-semibold text-white">
                Import Public Git Repository (Real Shallow Clone)
              </h2>
              <p className="text-[12.5px] text-[#8C95A6] mt-1">
                Clones a public HTTPS Git repository onto server workspace disk (`git clone --depth 1`) and opens it directly in Monaco IDE.
              </p>
            </div>
            <form onSubmit={handleImportSubmit} className="flex flex-col sm:flex-row gap-3" noValidate>
              <label htmlFor="git-repo-url" className="sr-only">
                Public HTTPS Git Repository URL
              </label>
              <input
                id="git-repo-url"
                type="url"
                value={repoUrl}
                onChange={(e) => setRepoUrl(e.target.value)}
                placeholder="https://github.com/owner/repository"
                className="flex-1 px-3 py-2 text-[13px] font-mono bg-[#0C0E12] border border-[#2A3242] rounded-md text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
              />
              <button
                type="submit"
                disabled={isImporting}
                className="inline-flex items-center justify-center gap-2 px-4 py-2 text-[13px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-50 rounded-md transition-colors whitespace-nowrap shrink-0"
              >
                {isImporting ? (
                  <Loader2 className="w-4 h-4 animate-spin" aria-hidden="true" />
                ) : (
                  <Download className="w-4 h-4" aria-hidden="true" />
                )}
                {isImporting ? 'Cloning...' : 'Clone Repository'}
              </button>
            </form>
            {importError && (
              <p role="alert" className="text-[13px] text-[#EF4444]">
                {importError}
              </p>
            )}
          </section>
        )}

        {/* Inline New Workspace Form */}
        {showCreateForm && (
          <section
            aria-label="Create new project workspace"
            className="mt-8 p-6 bg-[#11141A] border border-[#242A36] rounded-lg"
          >
            <h2 className="font-display text-base font-semibold text-white mb-4">
              Initialize Autonomous Workspace
            </h2>
            <form onSubmit={handleSubmit} className="grid grid-cols-1 md:grid-cols-2 gap-5" noValidate>
              <div>
                <label htmlFor="project-name" className="block text-[13px] font-medium text-[#C8CFD9] mb-1.5">
                  Project Name
                </label>
                <input
                  id="project-name"
                  type="text"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="e.g. Billing Webhook Worker"
                  className="w-full px-3 py-2 text-[13px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
                />
              </div>
              <div className="grid grid-cols-2 gap-4">
                <div>
                  <label htmlFor="project-env" className="block text-[13px] font-medium text-[#C8CFD9] mb-1.5">
                    Execution Target
                  </label>
                  <select
                    id="project-env"
                    value={targetEnvironment}
                    onChange={(e) => setTargetEnvironment(e.target.value as 'local' | 'cloud')}
                    className="w-full px-3 py-2 text-[13px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white focus:outline-none focus:border-[#3B82F6]"
                  >
                    <option value="cloud">Cloud Sandbox (MicroVM)</option>
                    <option value="local">Local Desktop (Docker)</option>
                  </select>
                </div>
                <div>
                  <label htmlFor="project-template" className="block text-[13px] font-medium text-[#C8CFD9] mb-1.5">
                    Starter Blueprint
                  </label>
                  <select
                    id="project-template"
                    value={template}
                    onChange={(e) =>
                      setTemplate(e.target.value as 'ecommerce' | 'service' | 'pipeline')
                    }
                    className="w-full px-3 py-2 text-[13px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white focus:outline-none focus:border-[#3B82F6]"
                  >
                    <option value="service">TypeScript API Service</option>
                    <option value="ecommerce">Web Commerce Storefront</option>
                    <option value="pipeline">Telemetry Data Pipeline</option>
                  </select>
                </div>
              </div>
              <div className="md:col-span-2">
                <label htmlFor="project-desc" className="block text-[13px] font-medium text-[#C8CFD9] mb-1.5">
                  Engineering Scope
                </label>
                <input
                  id="project-desc"
                  type="text"
                  value={description}
                  onChange={(e) => setDescription(e.target.value)}
                  placeholder="Describe the repository responsibilities, runtime, and primary verification targets"
                  className="w-full px-3 py-2 text-[13px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
                />
              </div>

              {formError && (
                <p role="alert" className="md:col-span-2 text-[13px] text-[#EF4444]">
                  {formError}
                </p>
              )}

              <div className="md:col-span-2 flex items-center justify-end gap-3">
                <button
                  type="button"
                  onClick={() => {
                    setShowCreateForm(false);
                    setFormError('');
                  }}
                  className="px-3.5 py-2 text-[13px] font-medium text-[#9AA3B2] hover:text-white transition-colors"
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  className="px-4 py-2 text-[13px] font-medium text-white bg-[#3B82F6] hover:bg-[#2563EB] rounded-md transition-colors"
                >
                  Create Workspace
                </button>
              </div>
            </form>
          </section>
        )}

        {/* Recent Workspaces Table / Grid */}
        <section aria-labelledby="recent-projects-heading" className="mt-10">
          <div className="flex items-center justify-between mb-4">
            <h2 id="recent-projects-heading" className="font-display text-base font-semibold text-white">
              Repositories & Sandboxes
            </h2>
            <span className="text-[13px] text-[#8C95A6] font-mono tabular-nums">
              {projects.length} workspaces available
            </span>
          </div>

          <div className="border border-[#242A36] rounded-lg divide-y divide-[#242A36] bg-[#11141A]">
            {projects.map((project) => {
              const activeTasks = project.tasks.filter((t) => t.status !== 'completed').length;
              const pendingApprovals = project.approvals.filter((a) => a.status === 'pending').length;
              const isSelected = project.id === activeProjectId;

              return (
                <div
                  key={project.id}
                  className="p-5 flex flex-col md:flex-row md:items-center justify-between gap-4 hover:bg-[#151921] transition-colors"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-3 flex-wrap">
                      <FolderGit2 className="w-4 h-4 text-[#60A5FA] shrink-0" aria-hidden="true" />
                      <h3 className="font-display text-[15px] font-semibold text-white">
                        {project.name}
                      </h3>
                      <span className="text-[12px] font-mono text-[#8C95A6]">
                        {project.slug} · {project.defaultBranch}
                      </span>
                      {isSelected && (
                        <span className="text-[12px] font-medium text-[#60A5FA]">
                          Current
                        </span>
                      )}
                      {pendingApprovals > 0 && (
                        <span className="text-[12px] font-mono text-[#F59E0B]">
                          · {pendingApprovals} awaiting approval
                        </span>
                      )}
                    </div>
                    <p className="mt-1.5 text-[13px] text-[#9AA3B2] max-w-2xl">
                      {project.description}
                    </p>
                    <div className="mt-2.5 flex items-center gap-2 text-[12px] text-[#8C95A6] flex-wrap font-mono tabular-nums">
                      <span>{project.stack.join(' / ')}</span>
                      <span aria-hidden="true">·</span>
                      <span>
                        {project.targetEnvironment === 'cloud' ? 'Cloud MicroVM' : 'Local Docker'}
                      </span>
                      <span aria-hidden="true">·</span>
                      <span>{project.files.length} files</span>
                      <span aria-hidden="true">·</span>
                      <span>{project.worktrees.length} worktrees</span>
                      {activeTasks > 0 && (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="text-[#E6E9EF]">{activeTasks} active tasks</span>
                        </>
                      )}
                    </div>
                  </div>

                  <div className="flex items-center gap-4 shrink-0">
                    <span className="text-[12px] text-[#6B7485] font-mono tabular-nums whitespace-nowrap">
                      {project.lastUpdated}
                    </span>
                    <button
                      type="button"
                      aria-label={`Open ${project.name} workspace`}
                      onClick={() => onOpenProject(project.id)}
                      className="inline-flex items-center gap-2 px-3.5 py-2 text-[13px] font-medium text-white bg-[#1B202B] hover:bg-[#3B82F6] border border-[#2A3242] hover:border-[#3B82F6] rounded-md transition-colors whitespace-nowrap shrink-0"
                    >
                      <TerminalSquare className="w-3.5 h-3.5" aria-hidden="true" />
                      Open Workspace
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </section>

        {/* Five Platform Capabilities */}
        <section aria-labelledby="architecture-heading" className="mt-12 pt-8 border-t border-[#242A36]">
          <h2 id="architecture-heading" className="font-display text-base font-semibold text-white mb-6">
            Platform Architecture
          </h2>
          <div className="grid grid-cols-1 md:grid-cols-5 gap-6">
            {CAPABILITIES.map((cap) => (
              <div key={cap.index} className="space-y-2">
                <p className="font-mono text-[12px] text-[#60A5FA] tabular-nums">{cap.index}</p>
                <h3 className="font-display text-[14px] font-semibold text-white">{cap.title}</h3>
                <p className="text-[13px] text-[#8C95A6] leading-relaxed">{cap.summary}</p>
              </div>
            ))}
          </div>
        </section>
      </div>
    </main>
  );
}
