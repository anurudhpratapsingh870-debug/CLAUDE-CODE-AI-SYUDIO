/**
 * @license
 * SPDX-License-Identifier: Apache-2.0
 */

import { useEffect, useMemo, useRef, useState } from 'react';
import type {
  AgentRole,
  AgentTask,
  AgentTraceStep,
  ApprovalRequest,
  AuditEvent,
  CheckpointRecord,
  DiagnosticItem,
  GitWorktree,
  MemoryEntry,
  MemoryTier,
  ModelProfile,
  OperationType,
  PolicyAction,
  ProjectFile,
  ProjectWorkspace,
  ProviderReadiness,
  RoutingRule,
  SandboxConfig,
  SecurityPolicyRule,
  TerminalEntry,
  TestCaseResult,
  ViewSection,
  WebSearchResult,
} from './types/platform';
import {
  DEFAULT_AUDIT_EVENTS,
  DEFAULT_MEMORY_ENTRIES,
  DEFAULT_SANDBOX_CONFIG,
  DEFAULT_SECURITY_POLICIES,
  SEED_PROJECTS,
} from './data/seedProjects';
import {
  DEFAULT_MODELS,
  DEFAULT_ROUTING_RULES,
  selectModelForTask,
} from './engine/modelRouter';
import {
  evaluateOperationPolicy,
  getReadyTasks,
} from './engine/orchestrator';
import { runStaticDiagnostics } from './engine/codeIntelligence';
import { executeSandboxCommand, runProjectTestSuite } from './engine/sandboxRuntime';
import {
  DEFAULT_NATIVE_BRIDGE_URL,
  probeNativeRustBridge,
  resolveRuntimeRoute,
  type NativeBridgeStatus,
} from './engine/runtimeBridge';
import { WindowsTitleBar } from './components/WindowsTitleBar';
import { ActivityBar, type ExplorerSidebarTab } from './components/ActivityBar';
import { CommandPalette } from './components/CommandPalette';
import { WindowsNativeStudioModal } from './components/WindowsNativeStudioModal';
import { ProjectsWelcomeView } from './components/ProjectsWelcomeView';
import {
  CodingWorkspaceView,
  type AutonomousRunSummary,
} from './components/CodingWorkspaceView';
import type { InlineEditProposal } from './components/InlineEditBar';
import { AgentCanvasView } from './components/AgentCanvasView';
import { ModelGatewayView } from './components/ModelGatewayView';
import { SecurityGovernanceView } from './components/SecurityGovernanceView';
import { CastforgeWorkbench } from './components/CastforgeWorkbench';
import type { WorkbenchTheme } from './types/workbench';

function nowTimeStamp(): string {
  return new Date().toLocaleTimeString('en-US', {
    hour12: false,
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

function inferLanguage(path: string): ProjectFile['language'] {
  if (path.endsWith('.tsx')) return 'tsx';
  if (path.endsWith('.css')) return 'css';
  if (path.endsWith('.json')) return 'json';
  if (path.endsWith('.html')) return 'html';
  if (path.endsWith('.md')) return 'markdown';
  return 'typescript';
}

function loadStored<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

export default function App() {
  // Default to the redesigned Castforge Claude Code + Codex Workbench (Light Alabaster + Warm Charcoal Dark),
  // with a 1-click toggle to the full Monaco Code IDE workspace.
  const [shellMode, setShellMode] = useState<'v3_mission_control' | 'code_ide'>('v3_mission_control');
  const [workbenchTheme, setWorkbenchTheme] = useState<WorkbenchTheme>(() =>
    loadStored<WorkbenchTheme>('castforge_workbench_theme_v1', 'light')
  );
  const [activeView, setActiveView] = useState<ViewSection>('workspace');

  useEffect(() => {
    const root = document.documentElement;
    if (workbenchTheme === 'dark' || shellMode === 'code_ide') {
      root.classList.add('dark');
    } else {
      root.classList.remove('dark');
    }
    try {
      window.localStorage.setItem('castforge_workbench_theme_v1', JSON.stringify(workbenchTheme));
    } catch {}
  }, [workbenchTheme, shellMode]);
  const [sidebarTab, setSidebarTab] = useState<ExplorerSidebarTab>('files');
  const [showSidebar, setShowSidebar] = useState(true);
  const [showBottomPanel, setShowBottomPanel] = useState(true);
  const [showRightPanel, setShowRightPanel] = useState(true);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [nativeStudioOpen, setNativeStudioOpen] = useState(false);
  const [bridgeStatus, setBridgeStatus] = useState<NativeBridgeStatus>({
    mode: 'cloud_web',
    endpoint: DEFAULT_NATIVE_BRIDGE_URL,
    connected: false,
  });
  const [bridgePairingToken, setBridgePairingToken] = useState('');
  const [isProbingBridge, setIsProbingBridge] = useState(false);
  const [editorTabRequest, setEditorTabRequest] = useState<{
    mode: 'code' | 'diff' | 'preview';
    nonce: number;
  } | null>(null);

  const [projects, setProjects] = useState<ProjectWorkspace[]>(SEED_PROJECTS);
  const [activeProjectId, setActiveProjectId] = useState<string>(SEED_PROJECTS[0].id);

  const activeProject = useMemo(
    () => projects.find((p) => p.id === activeProjectId) ?? projects[0],
    [projects, activeProjectId]
  );

  const [openTabs, setOpenTabs] = useState<string[]>([
    SEED_PROJECTS[0].files[0].path,
    SEED_PROJECTS[0].files[1].path,
  ]);
  const [activeFilePath, setActiveFilePath] = useState<string>(
    SEED_PROJECTS[0].files[0].path
  );

  const [models, setModels] = useState<ModelProfile[]>(DEFAULT_MODELS);
  const [routingRules, setRoutingRules] = useState<RoutingRule[]>(() =>
    loadStored('castforge_routing_rules', DEFAULT_ROUTING_RULES)
  );
  const [automaticRouting, setAutomaticRouting] = useState(true);
  const [preferEconomy, setPreferEconomy] = useState(false);
  const [geminiLiveConfigured, setGeminiLiveConfigured] = useState(false);
  const [providerReadiness, setProviderReadiness] = useState<ProviderReadiness | undefined>(
    undefined
  );

  const [policies, setPolicies] = useState<SecurityPolicyRule[]>(() =>
    loadStored('castforge_security_policies', DEFAULT_SECURITY_POLICIES)
  );
  const [sandboxConfig, setSandboxConfig] = useState<SandboxConfig>(DEFAULT_SANDBOX_CONFIG);
  const [memoryEntries, setMemoryEntries] = useState<MemoryEntry[]>(() =>
    loadStored('castforge_memory_entries', DEFAULT_MEMORY_ENTRIES)
  );

  const [auditEvents, setAuditEvents] = useState<AuditEvent[]>(DEFAULT_AUDIT_EVENTS);
  const [terminalEntries, setTerminalEntries] = useState<TerminalEntry[]>([
    {
      id: 'term-welcome',
      type: 'stdout',
      text: 'Castforge v2 real disk terminal ready. Run "npm test", "npx tsc --noEmit", "git status", or "ls".',
      timestamp: nowTimeStamp(),
    },
  ]);
  const [activeTerminalProcessId, setActiveTerminalProcessId] = useState<string | null>(null);

  const [testResults, setTestResults] = useState<TestCaseResult[]>(() =>
    runProjectTestSuite(SEED_PROJECTS[0].files)
  );
  const [tsDiagnostics, setTsDiagnostics] = useState<DiagnosticItem[]>([]);

  const [isRunningMission, setIsRunningMission] = useState(false);
  const [isRunningFileAgent, setIsRunningFileAgent] = useState(false);
  const [missionError, setMissionError] = useState<string | null>(null);
  const [missionFocusSignal, setMissionFocusSignal] = useState(0);
  const [inlineEditSignal, setInlineEditSignal] = useState(0);
  const [autonomousRuns, setAutonomousRuns] = useState<AutonomousRunSummary[]>([]);
  const [agentTraceSteps, setAgentTraceSteps] = useState<AgentTraceStep[]>([]);

  const [webSearchHistory, setWebSearchHistory] = useState<WebSearchResult[]>([]);
  const [isSearchingWeb, setIsSearchingWeb] = useState(false);
  const [webSearchError, setWebSearchError] = useState<string | null>(null);

  const stateHydratedRef = useRef(false);
  const projectsRef = useRef(projects);
  projectsRef.current = projects;

  const staticDiagnostics = useMemo(
    () => runStaticDiagnostics(activeProject.files),
    [activeProject.files]
  );

  // Merge real TypeScript compiler diagnostics with static security findings
  const diagnostics = useMemo(() => {
    const merged = [...tsDiagnostics, ...staticDiagnostics];
    const seen = new Set<string>();
    return merged.filter((d) => {
      const key = `${d.filePath}:${d.line}:${d.message}`;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
  }, [tsDiagnostics, staticDiagnostics]);

  const modifiedCount = useMemo(
    () => activeProject.files.filter((f) => f.content !== f.originalContent).length,
    [activeProject.files]
  );

  const pendingApprovalsCount = useMemo(
    () => activeProject.approvals.filter((a) => a.status === 'pending').length,
    [activeProject.approvals]
  );

  // Persist current workspace state cleanly to server disk (.castforge-data/state.json)
  const flushStateToServer = (nextProjects: ProjectWorkspace[], nextActiveId: string) => {
    fetch('/api/state', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        activeProjectId: nextActiveId,
        projects: nextProjects,
      }),
    }).catch(() => {
      // Non-fatal background disk persistence
    });
  };

  // Full VS Code Keyboard Shortcuts: Ctrl+P / Ctrl+Shift+P Palette, Ctrl+K Inline AI, Ctrl+B Sidebar, Ctrl+J / Ctrl+` Terminal, Ctrl+S Save
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (!mod) return;
      const key = e.key.toLowerCase();

      if (key === 'p') {
        e.preventDefault();
        setCommandPaletteOpen((open) => !open);
      } else if (key === 'k') {
        e.preventDefault();
        if (activeView === 'workspace') {
          setInlineEditSignal((s) => s + 1);
        } else {
          setCommandPaletteOpen((open) => !open);
        }
      } else if (key === 'b') {
        e.preventDefault();
        setShowSidebar((v) => !v);
      } else if (key === 'j' || e.key === '`') {
        e.preventDefault();
        setShowBottomPanel((v) => !v);
      } else if (key === 's') {
        e.preventDefault();
        flushStateToServer(projectsRef.current, activeProjectId);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [activeView, activeProjectId]);

  // Hydrate persisted workspaces from server disk on initial mount
  useEffect(() => {
    fetch('/api/state')
      .then((res) => (res.ok ? res.json() : null))
      .then((data) => {
        if ((data?.hydrated || data?.persisted) && Array.isArray(data.projects) && data.projects.length > 0) {
          const loaded = data.projects as ProjectWorkspace[];
          setProjects(loaded);
          const targetId =
            typeof data.activeProjectId === 'string' &&
            loaded.some((p) => p.id === data.activeProjectId)
              ? data.activeProjectId
              : loaded[0].id;
          setActiveProjectId(targetId);
          const target = loaded.find((p) => p.id === targetId) ?? loaded[0];
          if (target.files.length > 0) {
            setOpenTabs(target.files.slice(0, 2).map((f) => f.path));
            setActiveFilePath(target.files[0].path);
          }
        }
      })
      .catch(() => {
        // Fallback smoothly to seed workspaces
      })
      .finally(() => {
        stateHydratedRef.current = true;
      });
  }, []);

  // Debounced server disk persistence whenever projects or activeProjectId change
  useEffect(() => {
    if (!stateHydratedRef.current) return;
    const timer = window.setTimeout(() => {
      flushStateToServer(projects, activeProjectId);
    }, 550);
    return () => window.clearTimeout(timer);
  }, [projects, activeProjectId]);

  useEffect(() => {
    fetch('/api/health')
      .then((res) => (res.ok ? res.json() : null))
      .then((data) => {
        if (data && typeof data.geminiConfigured === 'boolean') {
          setGeminiLiveConfigured(data.geminiConfigured);
        }
        if (data?.providers) {
          setProviderReadiness(data.providers as ProviderReadiness);
        }
      })
      .catch(() => {
        setGeminiLiveConfigured(false);
      });
  }, []);

  // Automatically sync active workspace files to disk + run real TypeScript compiler diagnostics
  useEffect(() => {
    const target = resolveRuntimeRoute(bridgeStatus, bridgePairingToken, 'sync');
    fetch(target.url, {
      method: 'POST',
      headers: target.headers,
      body: JSON.stringify({
        slug: activeProject.slug,
        files: activeProject.files.map((f) => ({ path: f.path, content: f.content })),
      }),
    }).catch(() => {
      // Non-fatal if background sync fails
    });

    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      fetch('/api/diagnostics', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        signal: controller.signal,
        body: JSON.stringify({
          slug: activeProject.slug,
          files: activeProject.files.map((f) => ({ path: f.path, content: f.content })),
        }),
      })
        .then((res) => (res.ok ? res.json() : null))
        .then((data) => {
          if (data && Array.isArray(data.diagnostics)) {
            setTsDiagnostics(data.diagnostics as DiagnosticItem[]);
          }
        })
        .catch(() => {
          // Ignore aborted or transient diagnostic fetches
        });
    }, 320);

    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [activeProject.id, activeProject.slug, activeProject.files, bridgeStatus, bridgePairingToken]);

  useEffect(() => {
    try {
      window.localStorage.setItem('castforge_routing_rules', JSON.stringify(routingRules));
    } catch {
      // Ignore storage quota errors
    }
  }, [routingRules]);

  useEffect(() => {
    try {
      window.localStorage.setItem('castforge_security_policies', JSON.stringify(policies));
    } catch {
      // Ignore storage quota errors
    }
  }, [policies]);

  useEffect(() => {
    try {
      window.localStorage.setItem('castforge_memory_entries', JSON.stringify(memoryEntries));
    } catch {
      // Ignore storage quota errors
    }
  }, [memoryEntries]);

  const appendAudit = (
    actor: string,
    action: string,
    target: string,
    outcome: AuditEvent['outcome'],
    details: string
  ) => {
    setAuditEvents((prev) => [
      {
        id: `aud-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        timestamp: nowTimeStamp(),
        actor,
        action,
        target,
        outcome,
        details,
      },
      ...prev,
    ]);
  };

  const updateActiveProject = (updater: (project: ProjectWorkspace) => ProjectWorkspace) => {
    setProjects((prev) =>
      prev.map((p) => (p.id === activeProject.id ? updater(p) : p))
    );
  };

  const handleSelectProject = (projectId: string, openWorkspace = false) => {
    const target = projects.find((p) => p.id === projectId);
    if (!target) return;
    setActiveProjectId(projectId);
    const firstFile = target.files[0]?.path ?? '';
    setOpenTabs(target.files.slice(0, 2).map((f) => f.path));
    setActiveFilePath(firstFile);
    setTestResults(runProjectTestSuite(target.files));
    setMissionError(null);
    if (openWorkspace) {
      setActiveView('workspace');
    }
  };

  const handleCreateProject = (input: {
    name: string;
    description: string;
    targetEnvironment: 'local' | 'cloud';
    template: 'ecommerce' | 'service' | 'pipeline';
  }) => {
    const slug =
      input.name
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-|-$/g, '') || 'new-workspace';

    const starterFiles: ProjectFile[] =
      input.template === 'pipeline'
        ? [
            {
              path: 'src/pipeline.ts',
              language: 'typescript',
              content: `export interface PipelineEvent {\n  source: string;\n  metric: string;\n  value: number;\n  timestamp: number;\n}\n\nexport function processEvent(ev: PipelineEvent) {\n  return { ...ev, severity: ev.value > 90 ? 'critical' : 'nominal' };\n}\n`,
              originalContent: `export interface PipelineEvent {\n  source: string;\n  metric: string;\n  value: number;\n  timestamp: number;\n}\n\nexport function processEvent(ev: PipelineEvent) {\n  return { ...ev, severity: ev.value > 90 ? 'critical' : 'nominal' };\n}\n`,
            },
            {
              path: 'public/preview.html',
              language: 'html',
              content: `<!doctype html><html><body style="background:#0f1218;color:#e6e9ef;font-family:sans-serif;padding:24px;"><main><h1>${input.name}</h1><p>${input.description}</p></main></body></html>`,
              originalContent: `<!doctype html><html><body style="background:#0f1218;color:#e6e9ef;font-family:sans-serif;padding:24px;"><main><h1>${input.name}</h1><p>${input.description}</p></main></body></html>`,
            },
          ]
        : [
            {
              path: 'src/service.ts',
              language: 'typescript',
              content: `export interface ServiceStatus {\n  name: string;\n  healthy: boolean;\n}\n\nexport function getStatus(): ServiceStatus {\n  return { name: '${slug}', healthy: true };\n}\n`,
              originalContent: `export interface ServiceStatus {\n  name: string;\n  healthy: boolean;\n}\n\nexport function getStatus(): ServiceStatus {\n  return { name: '${slug}', healthy: true };\n}\n`,
            },
            {
              path: 'public/preview.html',
              language: 'html',
              content: `<!doctype html><html><body style="background:#0f1218;color:#e6e9ef;font-family:sans-serif;padding:24px;"><main><h1>${input.name}</h1><p>${input.description}</p></main></body></html>`,
              originalContent: `<!doctype html><html><body style="background:#0f1218;color:#e6e9ef;font-family:sans-serif;padding:24px;"><main><h1>${input.name}</h1><p>${input.description}</p></main></body></html>`,
            },
          ];

    const newProject: ProjectWorkspace = {
      id: `proj-${Date.now()}`,
      name: input.name,
      slug,
      description: input.description,
      stack:
        input.template === 'ecommerce'
          ? ['TypeScript', 'React', 'Playwright']
          : input.template === 'pipeline'
          ? ['TypeScript', 'Node.js', 'OpenTelemetry']
          : ['TypeScript', 'Express', 'PostgreSQL'],
      targetEnvironment: input.targetEnvironment,
      defaultBranch: 'main',
      lastUpdated: 'Just now',
      files: starterFiles,
      worktrees: [],
      tasks: [],
      approvals: [],
    };

    setProjects((prev) => [newProject, ...prev]);
    setActiveProjectId(newProject.id);
    setOpenTabs([starterFiles[0].path]);
    setActiveFilePath(starterFiles[0].path);
    setTestResults(runProjectTestSuite(starterFiles));
    appendAudit('Operator', 'CREATE_WORKSPACE', slug, 'completed', `Initialized ${input.name}.`);
    setActiveView('workspace');
  };

  const handleOpenFile = (path: string) => {
    setActiveFilePath(path);
    setOpenTabs((prev) => (prev.includes(path) ? prev : [...prev, path]));
  };

  const handleCloseTab = (path: string) => {
    setOpenTabs((prev) => {
      const next = prev.filter((t) => t !== path);
      if (activeFilePath === path && next.length > 0) {
        setActiveFilePath(next[next.length - 1]);
      }
      return next;
    });
  };

  const handleUpdateFileContent = (path: string, content: string) => {
    updateActiveProject((proj) => ({
      ...proj,
      lastUpdated: 'Just now',
      files: proj.files.map((f) => (f.path === path ? { ...f, content } : f)),
    }));
  };

  const handleRevertFile = (path: string) => {
    updateActiveProject((proj) => ({
      ...proj,
      files: proj.files.map((f) =>
        f.path === path ? { ...f, content: f.originalContent } : f
      ),
    }));
    appendAudit('Operator', 'REVERT_FILE', path, 'completed', `Reverted ${path} to base commit.`);
  };

  const handleApplyHunkDecision = (
    filePath: string,
    nextOriginal: string,
    nextContent: string,
    label: string
  ) => {
    updateActiveProject((proj) => ({
      ...proj,
      lastUpdated: 'Just now',
      files: proj.files.map((f) =>
        f.path === filePath
          ? { ...f, originalContent: nextOriginal, content: nextContent }
          : f
      ),
    }));
    appendAudit('Operator', 'DIFF_HUNK', filePath, 'completed', label);
  };

  const handleAcceptFileAll = (filePath: string) => {
    updateActiveProject((proj) => ({
      ...proj,
      lastUpdated: 'Just now',
      files: proj.files.map((f) =>
        f.path === filePath ? { ...f, originalContent: f.content } : f
      ),
    }));
    appendAudit('Operator', 'ACCEPT_ALL_HUNKS', filePath, 'completed', `Accepted all changes in ${filePath}.`);
  };

  const handleCreateCheckpoint = (
    label?: string,
    trigger: CheckpointRecord['trigger'] = 'manual',
    filesOverride?: ProjectFile[]
  ) => {
    const sourceFiles = filesOverride ?? activeProject.files;
    const snap: CheckpointRecord = {
      id: `cp-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      label: label ?? `Manual snapshot (${nowTimeStamp()})`,
      trigger,
      createdAt: nowTimeStamp(),
      changedFiles: sourceFiles
        .filter((f) => f.content !== f.originalContent)
        .map((f) => f.path),
      files: sourceFiles.map((f) => ({
        path: f.path,
        language: f.language,
        content: f.content,
        originalContent: f.originalContent,
      })),
    };
    updateActiveProject((proj) => ({
      ...proj,
      checkpoints: [snap, ...(proj.checkpoints ?? [])].slice(0, 25),
    }));
    appendAudit('Checkpoint Engine', 'CREATE_CHECKPOINT', activeProject.slug, 'completed', snap.label);
  };

  const handleRestoreCheckpoint = (checkpointId: string) => {
    const cp = (activeProject.checkpoints ?? []).find((c) => c.id === checkpointId);
    if (!cp) return;
    updateActiveProject((proj) => ({
      ...proj,
      lastUpdated: 'Just now',
      files: cp.files.map((f) => ({ ...f })),
    }));
    if (cp.files.length > 0 && !cp.files.some((f) => f.path === activeFilePath)) {
      setActiveFilePath(cp.files[0].path);
      setOpenTabs(cp.files.slice(0, 2).map((f) => f.path));
    }
    setTerminalEntries((prev) => [
      ...prev,
      {
        id: `term-cp-${Date.now()}`,
        type: 'stdout',
        text: `[CHECKPOINT RESTORED] Rolled back workspace to "${cp.label}" (${cp.files.length} files).`,
        timestamp: nowTimeStamp(),
      },
    ]);
    appendAudit('Checkpoint Engine', 'RESTORE_CHECKPOINT', activeProject.slug, 'completed', `Restored "${cp.label}".`);
  };

  const handleImportGitRepo = async (
    repoUrl: string
  ): Promise<{ ok: boolean; error?: string }> => {
    try {
      const response = await fetch('/api/workspace/import-git', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ repoUrl }),
      });
      const payload = await response.json();
      const imported = (payload?.workspace ?? payload?.project) as ProjectWorkspace | undefined;
      if (!response.ok || !imported) {
        return { ok: false, error: payload?.error ?? 'Git clone failed.' };
      }
      setProjects((prev) => [imported, ...prev]);
      setActiveProjectId(imported.id);
      setOpenTabs(imported.files.slice(0, 2).map((f) => f.path));
      setActiveFilePath(imported.files[0]?.path ?? '');
      setActiveView('workspace');
      appendAudit(
        'Git Importer',
        'IMPORT_GIT_REPO',
        imported.slug,
        'completed',
        `Cloned ${repoUrl} (${imported.files.length} files).`
      );
      return { ok: true };
    } catch (err) {
      return {
        ok: false,
        error: err instanceof Error ? err.message : 'Network error cloning Git repository.',
      };
    }
  };

  const handleCreateFile = (path: string) => {
    const lang = inferLanguage(path);
    const starter =
      lang === 'json'
        ? '{\n  "created": true\n}\n'
        : lang === 'html'
        ? '<!doctype html>\n<html><body><main><h1>New Preview</h1></main></body></html>\n'
        : `// ${path}\nexport function placeholder() {\n  return true;\n}\n`;
    const newFile: ProjectFile = {
      path,
      language: lang,
      content: starter,
      originalContent: '',
    };
    updateActiveProject((proj) => ({
      ...proj,
      files: [...proj.files, newFile],
    }));
    handleOpenFile(path);
    appendAudit('Operator', 'CREATE_FILE', path, 'allowed', `Created ${path} in workspace.`);
  };

  const handleDeleteFile = (path: string) => {
    const check = evaluateOperationPolicy('destructive_commands', policies);
    if (check.decision === 'deny') {
      appendAudit('Security Policy Engine', 'DELETE_FILE', path, 'blocked', check.reason);
      return;
    }
    updateActiveProject((proj) => {
      const remaining = proj.files.filter((f) => f.path !== path);
      return { ...proj, files: remaining };
    });
    handleCloseTab(path);
    appendAudit('Operator', 'DELETE_FILE', path, 'completed', `Removed ${path} from workspace.`);
  };

  const handleMergeWorktree = (branch: string) => {
    updateActiveProject((proj) => ({
      ...proj,
      worktrees: proj.worktrees.map((wt) =>
        wt.branch === branch ? { ...wt, status: 'merged' } : wt
      ),
      files: proj.files.map((f) =>
        f.worktreeBranch === branch ? { ...f, originalContent: f.content } : f
      ),
    }));
    appendAudit(
      'Integration Agent',
      'MERGE_WORKTREE',
      branch,
      'completed',
      `Merged verified worktree ${branch} into ${activeProject.defaultBranch}.`
    );
  };

  const handleRunAllTests = async () => {
    const clientResults = runProjectTestSuite(activeProject.files);
    setTestResults(clientResults);

    try {
      const response = await fetch('/api/tests/run', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          slug: activeProject.slug,
          files: activeProject.files.map((f) => ({ path: f.path, content: f.content })),
        }),
      });
      const payload = await response.json();
      if (response.ok && Array.isArray(payload?.results) && payload.results.length > 0) {
        const serverResults = payload.results as TestCaseResult[];
        const combined = [...serverResults, ...clientResults];
        setTestResults(combined);
        const passed = combined.filter((r) => r.status === 'passed').length;
        appendAudit(
          'Testing Agent',
          'RUN_TEST_SUITE',
          activeProject.slug,
          passed === combined.length ? 'completed' : 'failed',
          `${passed}/${combined.length} real compiler + sandbox test checks passed.`
        );
        return;
      }
    } catch {
      // Fallback to client test suite already set above
    }

    const passed = clientResults.filter((r) => r.status === 'passed').length;
    appendAudit(
      'Testing Agent',
      'RUN_TEST_SUITE',
      activeProject.slug,
      passed === clientResults.length ? 'completed' : 'failed',
      `${passed}/${clientResults.length} assertions passed in isolated sandbox.`
    );
  };

  const handleStopTerminalProcess = async () => {
    if (!activeTerminalProcessId) return;
    const pid = activeTerminalProcessId;
    setActiveTerminalProcessId(null);
    try {
      await fetch('/api/terminal/stop', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ processId: pid }),
      });
      setTerminalEntries((prev) => [
        ...prev,
        {
          id: `term-stop-${Date.now()}`,
          type: 'policy',
          text: `[TERMINAL] Process ${pid} stopped by operator (SIGTERM).`,
          timestamp: nowTimeStamp(),
        },
      ]);
    } catch {
      // Non-fatal
    }
  };

  const handleRunTerminalCommand = async (command: string) => {
    const ts = nowTimeStamp();
    const trimmed = command.trim();
    if (!trimmed) return;

    if (trimmed === 'clear') {
      setTerminalEntries([]);
      return;
    }

    // Evaluate client-side policy / built-in help / search / approval gates first
    const res = executeSandboxCommand(trimmed, {
      files: activeProject.files,
      worktrees: activeProject.worktrees,
      policies,
      activeBranch: activeProject.defaultBranch,
    });

    if (res.clearTerminal) {
      setTerminalEntries([]);
      return;
    }

    // Handle blocked or approval-gated commands immediately
    if (res.policyBlocked || res.requiresApproval) {
      const blockedEntries: TerminalEntry[] = [
        { id: `term-cmd-${Date.now()}`, type: 'command', text: `$ ${trimmed}`, timestamp: ts },
        ...res.output.map((line, i) => ({
          id: `term-pol-${Date.now()}-${i}`,
          type: 'policy' as const,
          text: line,
          timestamp: ts,
        })),
      ];
      setTerminalEntries((prev) => [...prev, ...blockedEntries].slice(-160));

      if (res.requiresApproval) {
        const approvalReq: ApprovalRequest = {
          id: `apr-${Date.now()}`,
          taskId: activeProject.tasks[0]?.id ?? 'shell-exec',
          agentName: 'Sandbox Shell',
          operation: res.requiresApproval.operation,
          commandOrAction: res.requiresApproval.command,
          riskLevel:
            res.requiresApproval.operation === 'deploy_production' ||
            res.requiresApproval.operation === 'delete_directories'
              ? 'high'
              : 'medium',
          reason: res.requiresApproval.reason,
          status: 'pending',
          requestedAt: ts,
        };
        updateActiveProject((proj) => ({
          ...proj,
          approvals: [approvalReq, ...proj.approvals],
        }));
        appendAudit(
          'Security Policy Engine',
          'APPROVAL_GATE',
          trimmed,
          'blocked',
          res.requiresApproval.reason
        );
      } else {
        appendAudit(
          'Security Policy Engine',
          'DENY_COMMAND',
          trimmed,
          'blocked',
          res.output[0] ?? 'Blocked by security policy.'
        );
      }
      return;
    }

    // Built-in help or search commands stay instant
    if (trimmed === 'help' || trimmed.startsWith('search ')) {
      setTerminalEntries((prev) =>
        [
          ...prev,
          { id: `term-cmd-${Date.now()}`, type: 'command' as const, text: `$ ${trimmed}`, timestamp: ts },
          ...res.output.map((line, i) => ({
            id: `term-out-${Date.now()}-${i}`,
            type: res.isError ? ('stderr' as const) : ('stdout' as const),
            text: line,
            timestamp: ts,
          })),
        ].slice(-160)
      );
      if (res.backendForward) {
        handleRunWebSearch(trimmed.replace(/^search\s+/, ''));
      }
      return;
    }

    // Stream real on-disk command execution via SSE (/api/terminal/stream)
    setTerminalEntries((prev) =>
      [
        ...prev,
        { id: `term-cmd-${Date.now()}`, type: 'command' as const, text: `$ ${trimmed}`, timestamp: ts },
      ].slice(-160)
    );

    if (trimmed === 'npm test') {
      handleRunAllTests();
    }

    try {
      const response = await fetch('/api/terminal/stream', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          slug: activeProject.slug,
          command: trimmed,
          files: activeProject.files.map((f) => ({ path: f.path, content: f.content })),
        }),
      });

      if (!response.ok || !response.body) {
        const fallback = await response.json().catch(() => null);
        setTerminalEntries((prev) => [
          ...prev,
          {
            id: `term-err-${Date.now()}`,
            type: 'stderr',
            text: fallback?.error ?? 'Failed to start streaming terminal command.',
            timestamp: nowTimeStamp(),
          },
        ]);
        return;
      }

      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';

      while (true) {
        const { value, done } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        const events = buffer.split('\n\n');
        buffer = events.pop() ?? '';

        for (const raw of events) {
          const lines = raw.split('\n');
          const eventLine = lines.find((l) => l.startsWith('event:'));
          const dataLine = lines.find((l) => l.startsWith('data:'));
          if (!eventLine || !dataLine) continue;
          const eventName = eventLine.replace('event:', '').trim();
          const data = JSON.parse(dataLine.replace('data:', '').trim());

          if (eventName === 'started' && data?.processId) {
            setActiveTerminalProcessId(String(data.processId));
          } else if (eventName === 'chunk' && typeof data?.text === 'string') {
            const chunkLines = data.text.replace(/\r/g, '').split('\n').filter(Boolean);
            if (chunkLines.length > 0) {
              setTerminalEntries((prev) =>
                [
                  ...prev,
                  ...chunkLines.map((line: string, idx: number) => ({
                    id: `term-sse-${Date.now()}-${idx}-${Math.random().toString(36).slice(2, 5)}`,
                    type:
                      data.stream === 'stderr' ? ('stderr' as const) : ('stdout' as const),
                    text: line,
                    timestamp: nowTimeStamp(),
                  })),
                ].slice(-200)
              );
            }
          } else if (eventName === 'done') {
            setActiveTerminalProcessId(null);
            if (Array.isArray(data?.updatedFiles) && data.updatedFiles.length > 0) {
              const map = new Map<string, string>(
                data.updatedFiles.map((u: { path: string; content: string }) => [u.path, u.content])
              );
              updateActiveProject((proj) => ({
                ...proj,
                files: proj.files.map((f) =>
                  map.has(f.path) ? { ...f, content: map.get(f.path)! } : f
                ),
              }));
            }
          }
        }
      }
      setActiveTerminalProcessId(null);
    } catch (err) {
      setActiveTerminalProcessId(null);
      setTerminalEntries((prev) => [
        ...prev,
        {
          id: `term-be-err-${Date.now()}`,
          type: 'stderr',
          text: err instanceof Error ? err.message : 'Streaming terminal error.',
          timestamp: nowTimeStamp(),
        },
      ]);
    }
  };

  const handleApproveRequest = (approvalId: string) => {
    const req = activeProject.approvals.find((a) => a.id === approvalId);
    if (!req) return;

    updateActiveProject((proj) => ({
      ...proj,
      approvals: proj.approvals.map((a) =>
        a.id === approvalId ? { ...a, status: 'approved' } : a
      ),
      tasks: proj.tasks.map((t) =>
        t.id === req.taskId || t.approvalRequestId === approvalId
          ? {
              ...t,
              status: 'completed',
              progress: 100,
              summary: `Approved "${req.commandOrAction}" and completed worktree checks.`,
              logs: [...t.logs, `Operator approved "${req.commandOrAction}" at ${nowTimeStamp()}.`],
            }
          : t
      ),
    }));

    setTerminalEntries((prev) => [
      ...prev,
      {
        id: `term-apr-${Date.now()}`,
        type: 'stdout',
        text: `[APPROVED] Executed gated operation: ${req.commandOrAction}`,
        timestamp: nowTimeStamp(),
      },
    ]);

    appendAudit(
      'Operator',
      'APPROVE_GATE',
      req.commandOrAction,
      'approved',
      `Approved ${req.agentName} request and resumed task execution.`
    );
  };

  const handleRejectRequest = (approvalId: string) => {
    const req = activeProject.approvals.find((a) => a.id === approvalId);
    if (!req) return;

    updateActiveProject((proj) => ({
      ...proj,
      approvals: proj.approvals.map((a) =>
        a.id === approvalId ? { ...a, status: 'rejected' } : a
      ),
      tasks: proj.tasks.map((t) =>
        t.id === req.taskId || t.approvalRequestId === approvalId
          ? {
              ...t,
              status: 'failed',
              summary: `Rejected "${req.commandOrAction}" by operator policy decision.`,
              logs: [...t.logs, `Operator rejected "${req.commandOrAction}" at ${nowTimeStamp()}.`],
            }
          : t
      ),
    }));

    appendAudit(
      'Operator',
      'REJECT_GATE',
      req.commandOrAction,
      'rejected',
      `Rejected ${req.agentName} request.`
    );
  };

  const handleStepOrchestrator = () => {
    const ready = getReadyTasks(activeProject.tasks);
    if (ready.length === 0) return;

    const readyIds = new Set(ready.map((t) => t.id));
    let ranTests = false;
    let ranMerge = false;

    updateActiveProject((proj) => {
      const nextTasks = proj.tasks.map((task) => {
        if (!readyIds.has(task.id)) return task;

        if (task.role === 'tester') {
          ranTests = true;
          const results = runProjectTestSuite(proj.files);
          const passed = results.filter((r) => r.status === 'passed').length;
          const ok = passed === results.length;
          return {
            ...task,
            status: ok ? ('completed' as const) : ('failed' as const),
            progress: 100,
            summary: `Executed isolated suite: ${passed}/${results.length} assertions passed.`,
            logs: [
              ...task.logs,
              `Isolated Playwright & unit runner finished (${passed}/${results.length} passed).`,
            ],
          };
        }

        if (task.role === 'security') {
          const diags = runStaticDiagnostics(proj.files);
          const blocking = diags.filter((d) => d.severity === 'error').length;
          return {
            ...task,
            status: blocking === 0 ? ('completed' as const) : ('failed' as const),
            progress: 100,
            summary:
              blocking === 0
                ? 'Static scan clean: zero credential leaks or unsafe sinks.'
                : `Blocked merge: ${blocking} critical diagnostic error(s) found.`,
            logs: [
              ...task.logs,
              `Static security audit complete (${diags.length} total findings, ${blocking} blocking).`,
            ],
          };
        }

        if (task.role === 'integrator') {
          ranMerge = true;
          return {
            ...task,
            status: 'completed' as const,
            progress: 100,
            summary: 'All isolated worktrees verified and fast-forwarded into main.',
            logs: [
              ...task.logs,
              'Verification gate passed. Merged worktrees cleanly onto main.',
            ],
          };
        }

        return {
          ...task,
          status: 'completed' as const,
          progress: 100,
          summary: `Completed scoped work in ${task.worktreeBranch}.`,
          logs: [...task.logs, `Finished execution cleanly at ${nowTimeStamp()}.`],
        };
      });

      const nextWorktrees = ranMerge
        ? proj.worktrees.map((wt) => ({ ...wt, status: 'merged' as const }))
        : proj.worktrees;

      return {
        ...proj,
        tasks: nextTasks,
        worktrees: nextWorktrees,
      };
    });

    if (ranTests) {
      setTestResults(runProjectTestSuite(activeProject.files));
    }

    appendAudit(
      'Main Orchestrator',
      'ADVANCE_DAG',
      ready.map((t) => t.agentName).join(', '),
      'completed',
      `Executed ${ready.length} ready specialist agent task(s).`
    );
  };

  const handleRetryTask = (taskId: string) => {
    updateActiveProject((proj) => ({
      ...proj,
      tasks: proj.tasks.map((t) =>
        t.id === taskId
          ? {
              ...t,
              status: 'pending',
              progress: 0,
              retries: t.retries + 1,
              summary: 'Re-queued for retry execution.',
              logs: [...t.logs, `Retry #${t.retries + 1} scheduled at ${nowTimeStamp()}.`],
            }
          : t
      ),
    }));
  };

  const handleRunWebSearch = async (query: string, urlToInspect?: string) => {
    setWebSearchError(null);
    setIsSearchingWeb(true);
    try {
      const target = resolveRuntimeRoute(bridgeStatus, bridgePairingToken, 'search');
      const response = await fetch(target.url, {
        method: 'POST',
        headers: target.headers,
        body: JSON.stringify({ query, urlToInspect, url_to_inspect: urlToInspect }),
      });
      const payload = await response.json();
      if (!response.ok) {
        setWebSearchError(payload?.error ?? 'Web search failed.');
        return;
      }
      const item: WebSearchResult = {
        query: payload.query ?? query,
        source: payload.source ?? 'live_web_index',
        summary: payload.summary ?? '',
        citations: Array.isArray(payload.citations) ? payload.citations : [],
        searchedAt: payload.searchedAt ?? nowTimeStamp(),
      };
      setWebSearchHistory((prev) => [item, ...prev]);
      appendAudit(
        'Research Agent',
        'WEB_SEARCH',
        query,
        'completed',
        `Retrieved ${item.citations.length} live Internet citation(s) (${item.source}).`
      );
    } catch (err) {
      setWebSearchError(err instanceof Error ? err.message : 'Failed to reach web search route.');
    } finally {
      setIsSearchingWeb(false);
    }
  };

  // MULTI-TURN SELF-HEALING AUTONOMOUS AGENT (SSE STREAMING TOOL CALLS + AUTO CHECKPOINT)
  const handleRunAutonomousMission = async (
    brief: string,
    enableWebSearch: boolean,
    planFirst = false
  ) => {
    setMissionError(null);
    setIsRunningMission(true);
    setAgentTraceSteps([]);

    // Automatically save pre-mission workspace checkpoint for instant 1-click rollback
    handleCreateCheckpoint(`Before mission: ${brief.slice(0, 36)}`, 'pre-mission');

    setTerminalEntries((prev) => [
      ...prev,
      {
        id: `term-auto-start-${Date.now()}`,
        type: 'command',
        text: `$ castforge agent --react --self-heal ${enableWebSearch ? '--web ' : ''}${planFirst ? '--plan-first ' : ''}"${brief.slice(0, 72)}"`,
        timestamp: nowTimeStamp(),
      },
    ]);

    try {
      const response = await fetch('/api/mission/stream', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          slug: activeProject.slug,
          projectName: activeProject.name,
          brief,
          enableWebSearch,
          planFirst,
          files: activeProject.files.map((f) => ({
            path: f.path,
            language: f.language,
            content: f.content,
          })),
        }),
      });

      if (!response.ok || !response.body) {
        const errPayload = await response.json().catch(() => null);
        const msg = errPayload?.error ?? 'Autonomous agent stream failed.';
        setMissionError(msg);
        appendAudit('Autonomous Engine', 'MISSION_FAILED', activeProject.slug, 'failed', msg);
        return;
      }

      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      let finalPayload: any = null;

      while (true) {
        const { value, done } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        const events = buffer.split('\n\n');
        buffer = events.pop() ?? '';

        for (const raw of events) {
          const lines = raw.split('\n');
          const eventLine = lines.find((l) => l.startsWith('event:'));
          const dataLine = lines.find((l) => l.startsWith('data:'));
          if (!eventLine || !dataLine) continue;
          const eventName = eventLine.replace('event:', '').trim();
          const data = JSON.parse(dataLine.replace('data:', '').trim());

          if (eventName === 'trace') {
            setAgentTraceSteps((prev) => [...prev, data as AgentTraceStep]);
          } else if (eventName === 'result') {
            finalPayload = data;
          } else if (eventName === 'error') {
            setMissionError(String(data?.error ?? 'Autonomous agent failed.'));
          }
        }
      }

      if (!finalPayload) return;

      const editedFiles: Array<{
        path: string;
        language?: string;
        content: string;
        changeNote: string;
        agentName: string;
      }> = Array.isArray(finalPayload.editedFiles) ? finalPayload.editedFiles : [];

      let nextProjectFiles: ProjectFile[] = [...activeProject.files];
      for (const edit of editedFiles) {
        if (!edit.path || typeof edit.content !== 'string') continue;
        const cleanPath = edit.path.replace(/^\/+/, '');
        const existingIdx = nextProjectFiles.findIndex((f) => f.path === cleanPath);
        if (existingIdx >= 0) {
          nextProjectFiles[existingIdx] = {
            ...nextProjectFiles[existingIdx],
            content: edit.content,
            ownerAgentId: edit.agentName || 'Autonomous ReAct Agent',
          };
        } else {
          nextProjectFiles.push({
            path: cleanPath,
            language: inferLanguage(cleanPath),
            content: edit.content,
            originalContent: '',
            ownerAgentId: edit.agentName || 'Autonomous ReAct Agent',
          });
        }
      }

      const builtTask: AgentTask = {
        id: `auto-task-${Date.now()}`,
        title: brief.slice(0, 72),
        description: String(finalPayload.architectureSummary ?? brief),
        role: 'coder',
        agentName: 'Autonomous ReAct Agent',
        category: 'large_implementation',
        status: 'completed',
        dependsOn: [],
        ownedFiles: editedFiles.map((e) => e.path.replace(/^\/+/, '')),
        worktreeBranch: `wt/agent-${Date.now().toString().slice(-4)}`,
        assignedModelId: selectModelForTask('large_implementation', routingRules, models, {
          automaticRouting,
          preferEconomy,
        }).model.id,
        progress: 100,
        retries: Math.max(0, Number(finalPayload.repairAttempts ?? 0)),
        summary: String(finalPayload.architectureSummary ?? 'Completed autonomous tool-calling edits.'),
        logs: Array.isArray(finalPayload.verificationNotes)
          ? finalPayload.verificationNotes.map(String)
          : [],
      };

      const nextWorktree: GitWorktree = {
        branch: builtTask.worktreeBranch,
        agentId: builtTask.id,
        agentName: builtTask.agentName,
        baseBranch: activeProject.defaultBranch,
        ownedFiles: builtTask.ownedFiles,
        status: 'ready_to_merge',
        commits: Math.max(1, editedFiles.length),
      };

      updateActiveProject((proj) => ({
        ...proj,
        lastUpdated: 'Just now',
        files: nextProjectFiles,
        tasks: [builtTask, ...proj.tasks].slice(0, 12),
        worktrees:
          editedFiles.length > 0 ? [nextWorktree, ...proj.worktrees].slice(0, 8) : proj.worktrees,
      }));

      if (Array.isArray(finalPayload.diagnostics)) {
        setTsDiagnostics(finalPayload.diagnostics as DiagnosticItem[]);
      }

      const freshTests = [
        ...(Array.isArray(finalPayload.testResults) ? (finalPayload.testResults as TestCaseResult[]) : []),
        ...runProjectTestSuite(nextProjectFiles),
      ];
      setTestResults(freshTests);
      const passedCount = freshTests.filter((t) => t.status === 'passed').length;

      if (editedFiles.length > 0) {
        const primaryEdited = editedFiles[0].path.replace(/^\/+/, '');
        handleOpenFile(primaryEdited);
      }

      const runRecord: AutonomousRunSummary = {
        id: `run-${Date.now()}`,
        brief,
        timestamp: nowTimeStamp(),
        modelUsed: finalPayload.modelUsed ?? 'gemini-4-hydrogen',
        architectureSummary: String(finalPayload.architectureSummary ?? ''),
        editedFiles: editedFiles.map((e) => ({
          path: e.path.replace(/^\/+/, ''),
          changeNote: e.changeNote,
          agentName: e.agentName,
        })),
        verificationNotes: Array.isArray(finalPayload.verificationNotes)
          ? finalPayload.verificationNotes
          : [],
        webCitationsCount: 0,
      };
      setAutonomousRuns((prev) => [runRecord, ...prev]);

      setTerminalEntries((prev) => [
        ...prev,
        {
          id: `term-auto-done-${Date.now()}`,
          type: 'stdout',
          text: `[AGENT COMPLETE] Updated ${editedFiles.length} file(s) via ${runRecord.modelUsed}. Verified tests: ${passedCount}/${freshTests.length} passed.`,
          timestamp: nowTimeStamp(),
        },
      ]);

      appendAudit(
        `Autonomous Agent (${runRecord.modelUsed})`,
        'AUTONOMOUS_MISSION',
        activeProject.slug,
        'completed',
        `Updated ${editedFiles.length} file(s), ${passedCount}/${freshTests.length} tests passed.`
      );
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Network error during autonomous mission.';
      setMissionError(msg);
      appendAudit('Autonomous Engine', 'AUTONOMOUS_MISSION', activeProject.slug, 'failed', msg);
    } finally {
      setIsRunningMission(false);
    }
  };

  // FLOATING CTRL+K INLINE AI CODE EDIT
  const handleRunInlineEdit = async (input: {
    filePath: string;
    startLine: number;
    endLine: number;
    selectedText: string;
    instruction: string;
    preferredModel: string;
  }): Promise<{ ok: boolean; proposal?: InlineEditProposal; error?: string }> => {
    const file = activeProject.files.find((f) => f.path === input.filePath);
    if (!file) return { ok: false, error: 'Active file not found.' };

    try {
      const response = await fetch('/api/inline-edit', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          slug: activeProject.slug,
          filePath: file.path,
          fileContent: file.content,
          selectedText: input.selectedText,
          startLine: input.startLine,
          endLine: input.endLine,
          instruction: input.instruction,
          preferredModel: input.preferredModel,
          files: activeProject.files.map((f) => ({ path: f.path, content: f.content })),
        }),
      });
      const payload = await response.json();
      if (!response.ok || !payload?.updatedContent) {
        return { ok: false, error: payload?.error ?? 'Inline edit generation failed.' };
      }
      return {
        ok: true,
        proposal: {
          updatedContent: String(payload.updatedContent),
          summary: String(payload.summary ?? 'Inline edit ready.'),
          modelUsed: String(payload.modelUsed ?? input.preferredModel),
          providerUsed: String(payload.providerUsed ?? 'gemini'),
          diagnostics: Array.isArray(payload.diagnostics) ? payload.diagnostics : [],
        },
      };
    } catch (err) {
      return {
        ok: false,
        error: err instanceof Error ? err.message : 'Failed to reach inline edit API.',
      };
    }
  };

  const handleAcceptInlineEdit = (filePath: string, updatedContent: string, summary: string) => {
    handleCreateCheckpoint(`Before Ctrl+K edit: ${filePath}`, 'pre-inline-edit');
    handleUpdateFileContent(filePath, updatedContent);
    appendAudit('Inline AI (Ctrl+K)', 'INLINE_EDIT', filePath, 'completed', summary);
  };

  const handleRunAgentOnActiveFile = async (instruction: string) => {
    const file = activeProject.files.find((f) => f.path === activeFilePath);
    if (!file) return;

    setMissionError(null);
    setIsRunningFileAgent(true);
    try {
      const response = await fetch('/api/agent/execute', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          slug: activeProject.slug,
          brief: instruction,
          taskTitle: `Autonomous edit on ${file.path}`,
          taskDescription: instruction,
          role: 'coder',
          filePath: file.path,
          fileContent: file.content,
          fastMode: preferEconomy,
        }),
      });
      const payload = await response.json();
      if (!response.ok) {
        const msg = payload?.error ?? 'Agent file edit failed.';
        setMissionError(msg);
        appendAudit('Coding Agent', 'EDIT_FILE', file.path, 'failed', msg);
        return;
      }

      const updated = payload?.result?.updatedContent;
      if (typeof updated === 'string' && updated.trim().length > 0) {
        handleUpdateFileContent(file.path, updated);
        const notes = Array.isArray(payload?.result?.verificationNotes)
          ? payload.result.verificationNotes.join(' ')
          : '';
        appendAudit(
          `Coding Agent (${payload.modelUsed})`,
          'EDIT_FILE',
          file.path,
          'completed',
          `${payload.result.summary ?? 'Updated file.'} ${notes}`.trim()
        );
        setTestResults(
          runProjectTestSuite(
            activeProject.files.map((f) => (f.path === file.path ? { ...f, content: updated } : f))
          )
        );
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Failed contacting coding agent.';
      setMissionError(msg);
    } finally {
      setIsRunningFileAgent(false);
    }
  };

  const handleConnectNativeBridge = async (endpoint: string, token: string) => {
    setIsProbingBridge(true);
    try {
      const result = await probeNativeRustBridge(endpoint, token);
      setBridgeStatus(result);
      if (result.connected) {
        setBridgePairingToken(token.trim());
        appendAudit(
          'Runtime Bridge',
          'PAIR_NATIVE_RUST',
          result.endpoint,
          'completed',
          `Paired with Castforge Native Rust (${result.os ?? 'windows'}/${result.arch ?? 'x86_64'}).`
        );
      } else {
        setBridgePairingToken('');
      }
    } finally {
      setIsProbingBridge(false);
    }
  };

  const handleDisconnectNativeBridge = () => {
    setBridgePairingToken('');
    setBridgeStatus({
      mode: 'cloud_web',
      endpoint: DEFAULT_NATIVE_BRIDGE_URL,
      connected: false,
    });
    appendAudit(
      'Runtime Bridge',
      'DISCONNECT_NATIVE_RUST',
      '127.0.0.1:4190',
      'completed',
      'Switched runtime transport back to Cloud Web Backend.'
    );
  };

  const handleSelectWorkspaceTab = (tab: ExplorerSidebarTab) => {
    if (activeView === 'workspace' && showSidebar && sidebarTab === tab) {
      setShowSidebar(false);
    } else {
      setActiveView('workspace');
      setSidebarTab(tab);
      setShowSidebar(true);
    }
  };

  if (shellMode === 'v3_mission_control') {
    return (
      <>
        <CastforgeWorkbench
          theme={workbenchTheme}
          projects={projects}
          activeProject={activeProject}
          models={models}
          providerReadiness={
            providerReadiness ?? {
              gemini: geminiLiveConfigured,
              anthropic: false,
              openai: false,
              deepseek: false,
              qwen: false,
              ollama: false,
            }
          }
          diagnostics={diagnostics}
          testResults={testResults}
          terminalEntries={terminalEntries}
          activeTerminalProcessId={activeTerminalProcessId}
          agentTraceSteps={agentTraceSteps}
          checkpoints={activeProject.checkpoints ?? []}
          auditEvents={auditEvents}
          isRunningMission={isRunningMission}
          missionError={missionError}
          onToggleTheme={() => setWorkbenchTheme((prev) => (prev === 'light' ? 'dark' : 'light'))}
          onSelectProject={(projectId) => handleSelectProject(projectId, false)}
          onRunAutonomousMission={handleRunAutonomousMission}
          onApproveRequest={handleApproveRequest}
          onRejectRequest={handleRejectRequest}
          onMergeWorktree={handleMergeWorktree}
          onRunTerminalCommand={handleRunTerminalCommand}
          onStopTerminalProcess={handleStopTerminalProcess}
          onRunAllTests={handleRunAllTests}
          onApplyHunkDecision={handleApplyHunkDecision}
          onAcceptFileAll={handleAcceptFileAll}
          onRevertFile={handleRevertFile}
          onCreateCheckpoint={(lbl) => handleCreateCheckpoint(lbl, 'manual')}
          onRestoreCheckpoint={handleRestoreCheckpoint}
          onImportGitRepo={handleImportGitRepo}
          onSwitchToFullIde={() => setShellMode('code_ide')}
        />
        <WindowsNativeStudioModal
          open={nativeStudioOpen}
          bridgeStatus={bridgeStatus}
          pairingToken={bridgePairingToken}
          isProbingBridge={isProbingBridge}
          onClose={() => setNativeStudioOpen(false)}
          onConnectBridge={handleConnectNativeBridge}
          onDisconnectBridge={handleDisconnectNativeBridge}
        />
      </>
    );
  }

  return (
    <div className="h-screen w-screen overflow-hidden flex flex-col bg-[#0B0E14] text-[#E6E9EF]">
      {/* Windows 11 Desktop Title Bar & Menu Bar */}
      <WindowsTitleBar
        projectName={activeProject.name}
        activeBranch={activeProject.defaultBranch}
        activeView={activeView}
        showSidebar={showSidebar}
        showBottomPanel={showBottomPanel}
        showRightPanel={showRightPanel}
        bridgeConnected={bridgeStatus.connected}
        onToggleSidebar={() => setShowSidebar((v) => !v)}
        onToggleBottomPanel={() => setShowBottomPanel((v) => !v)}
        onToggleRightPanel={() => setShowRightPanel((v) => !v)}
        onOpenCommandPalette={() => setCommandPaletteOpen(true)}
        onOpenTauriModal={() => setNativeStudioOpen(true)}
        onSelectView={setActiveView}
        onTriggerNewFile={() => {
          setSidebarTab('files');
          setShowSidebar(true);
        }}
        onRunAllTests={handleRunAllTests}
        onNewMission={() => {
          setActiveView('workspace');
          setShowRightPanel(true);
          setMissionFocusSignal((s) => s + 1);
        }}
        onStepOrchestrator={handleStepOrchestrator}
        onSwitchToMissionControl={() => setShellMode('v3_mission_control')}
      />

      {/* IDE Frame: Far-Left Activity Bar + Active Main View */}
      <div className="flex-1 min-h-0 flex overflow-hidden">
        <ActivityBar
          activeView={activeView}
          sidebarTab={sidebarTab}
          showSidebar={showSidebar}
          modifiedCount={modifiedCount}
          pendingApprovalsCount={pendingApprovalsCount}
          onSelectWorkspaceTab={handleSelectWorkspaceTab}
          onSelectView={setActiveView}
          onOpenTauriModal={() => setNativeStudioOpen(true)}
        />

        <div className="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden">
          {activeView === 'workspace' && (
            <CodingWorkspaceView
              project={activeProject}
              activeFilePath={activeFilePath}
              openTabs={openTabs}
              models={models}
              routingRules={routingRules}
              automaticRouting={automaticRouting}
              sandboxConfig={sandboxConfig}
              terminalEntries={terminalEntries}
              testResults={testResults}
              diagnostics={diagnostics}
              auditEvents={auditEvents}
              webSearchHistory={webSearchHistory}
              autonomousRuns={autonomousRuns}
              agentTraceSteps={agentTraceSteps}
              activeTerminalProcessId={activeTerminalProcessId}
              inlineEditSignal={inlineEditSignal}
              isSearchingWeb={isSearchingWeb}
              webSearchError={webSearchError}
              isRunningMission={isRunningMission}
              isRunningFileAgent={isRunningFileAgent}
              missionError={missionError}
              missionFocusSignal={missionFocusSignal}
              sidebarTab={sidebarTab}
              showSidebar={showSidebar}
              showBottomPanel={showBottomPanel}
              showRightPanel={showRightPanel}
              editorTabRequest={editorTabRequest}
              onChangeSidebarTab={setSidebarTab}
              onOpenFile={handleOpenFile}
              onCloseTab={handleCloseTab}
              onUpdateFileContent={handleUpdateFileContent}
              onRevertFile={handleRevertFile}
              onApplyHunkDecision={handleApplyHunkDecision}
              onAcceptFileAll={handleAcceptFileAll}
              onCreateFile={handleCreateFile}
              onDeleteFile={handleDeleteFile}
              onMergeWorktree={handleMergeWorktree}
              onToggleSandboxRuntime={() =>
                setSandboxConfig((prev) => ({
                  ...prev,
                  runtime: prev.runtime === 'cloud_microvm' ? 'local_docker' : 'cloud_microvm',
                }))
              }
              onRunTerminalCommand={handleRunTerminalCommand}
              onStopTerminalProcess={handleStopTerminalProcess}
              onSaveWorkspaceNow={() => flushStateToServer(projects, activeProjectId)}
              onRunAllTests={handleRunAllTests}
              onApproveRequest={handleApproveRequest}
              onRejectRequest={handleRejectRequest}
              onStepOrchestrator={handleStepOrchestrator}
              bridgeConnected={bridgeStatus.connected}
              onRunAutonomousMission={handleRunAutonomousMission}
              onRunAgentOnActiveFile={handleRunAgentOnActiveFile}
              onRunInlineEdit={handleRunInlineEdit}
              onAcceptInlineEdit={handleAcceptInlineEdit}
              onCreateManualCheckpoint={(lbl) => handleCreateCheckpoint(lbl, 'manual')}
              onRestoreCheckpoint={handleRestoreCheckpoint}
              onRunWebSearch={handleRunWebSearch}
              onOpenAgentCanvas={() => setActiveView('agents')}
              onOpenTauriModal={() => setNativeStudioOpen(true)}
            />
          )}

          {activeView === 'agents' && (
            <AgentCanvasView
              project={activeProject}
              models={models}
              testResults={testResults}
              diagnostics={diagnostics}
              isRunningMission={isRunningMission}
              missionError={missionError}
              onApproveRequest={handleApproveRequest}
              onRejectRequest={handleRejectRequest}
              onStepOrchestrator={handleStepOrchestrator}
              onRetryTask={handleRetryTask}
              onMergeWorktree={handleMergeWorktree}
              onOpenFileInIde={(fp) => {
                handleOpenFile(fp);
                setActiveView('workspace');
              }}
              onRunAutonomousMission={handleRunAutonomousMission}
            />
          )}

          {activeView === 'projects' && (
            <ProjectsWelcomeView
              projects={projects}
              activeProjectId={activeProject.id}
              onOpenProject={(id) => handleSelectProject(id, true)}
              onCreateProject={handleCreateProject}
              onImportGitRepo={handleImportGitRepo}
            />
          )}

          {activeView === 'models' && (
            <ModelGatewayView
              models={models}
              routingRules={routingRules}
              automaticRouting={automaticRouting}
              preferEconomy={preferEconomy}
              geminiLiveConfigured={geminiLiveConfigured}
              providerReadiness={providerReadiness}
              onToggleAutomaticRouting={setAutomaticRouting}
              onTogglePreferEconomy={setPreferEconomy}
              onOverrideRule={(category, modelId) =>
                setRoutingRules((prev) =>
                  prev.map((r) => (r.category === category ? { ...r, overrideModelId: modelId } : r))
                )
              }
              onResetOverrides={() =>
                setRoutingRules((prev) => prev.map((r) => ({ ...r, overrideModelId: null })))
              }
              onToggleModelAvailability={(modelId) =>
                setModels((prev) =>
                  prev.map((m) => (m.id === modelId ? { ...m, available: !m.available } : m))
                )
              }
            />
          )}

          {activeView === 'security' && (
            <SecurityGovernanceView
              policies={policies}
              sandboxConfig={sandboxConfig}
              memoryEntries={memoryEntries}
              onUpdatePolicy={(operation: OperationType, action: PolicyAction) => {
                setPolicies((prev) =>
                  prev.map((p) => (p.operation === operation && !p.locked ? { ...p, action } : p))
                );
                appendAudit(
                  'Operator',
                  'UPDATE_POLICY',
                  operation,
                  'completed',
                  `Changed ${operation} policy to ${action}.`
                );
              }}
              onUpdateSandbox={(patch) => setSandboxConfig((prev) => ({ ...prev, ...patch }))}
              onAddMemory={(entry: {
                tier: MemoryTier;
                title: string;
                category: string;
                content: string;
              }) => {
                setMemoryEntries((prev) => [
                  {
                    id: `mem-${Date.now()}`,
                    tier: entry.tier,
                    title: entry.title,
                    category: entry.category,
                    content: entry.content,
                    version: 1,
                    updatedAt: 'Just now',
                  },
                  ...prev,
                ]);
                appendAudit(
                  'Operator',
                  'SAVE_MEMORY',
                  `${entry.tier}:${entry.title}`,
                  'completed',
                  'Saved versioned memory rule.'
                );
              }}
              onDeleteMemory={(id) =>
                setMemoryEntries((prev) => prev.filter((m) => m.id !== id))
              }
            />
          )}
        </div>
      </div>

      {/* Global Keyboard Command Palette (Ctrl+P) */}
      <CommandPalette
        open={commandPaletteOpen}
        files={activeProject.files}
        onClose={() => setCommandPaletteOpen(false)}
        onOpenFile={handleOpenFile}
        onSelectView={setActiveView}
        onRunAllTests={handleRunAllTests}
        onOpenTauriModal={() => setNativeStudioOpen(true)}
        onRunAutonomousPreset={(prompt) => {
          setShowRightPanel(true);
          handleRunAutonomousMission(prompt, true);
        }}
        onOpenDiffTab={() => setEditorTabRequest({ mode: 'diff', nonce: Date.now() })}
        onOpenPreviewTab={() => setEditorTabRequest({ mode: 'preview', nonce: Date.now() })}
        onOpenInlineEdit={() => setInlineEditSignal((s) => s + 1)}
        onCreateCheckpoint={() => handleCreateCheckpoint()}
      />

      {/* Pure Rust Windows 11 Native Studio & Auto Bridge Modal */}
      <WindowsNativeStudioModal
        open={nativeStudioOpen}
        bridgeStatus={bridgeStatus}
        pairingToken={bridgePairingToken}
        isProbingBridge={isProbingBridge}
        onClose={() => setNativeStudioOpen(false)}
        onConnectBridge={handleConnectNativeBridge}
        onDisconnectBridge={handleDisconnectNativeBridge}
      />
    </div>
  );
}
