import type {
  AgentTask,
  DiagnosticItem,
  ModelProfile,
  OperationType,
  PolicyAction,
  ProjectFile,
  RoutingRule,
  SecurityPolicyRule,
  TestCaseResult,
} from '../types/platform';
import { selectModelForTask } from './modelRouter';

export interface FileOwnershipConflict {
  filePath: string;
  taskIds: string[];
  agentNames: string[];
}

export function detectFileOwnershipConflicts(tasks: AgentTask[]): FileOwnershipConflict[] {
  const ownership = new Map<string, Array<{ id: string; agentName: string }>>();

  for (const task of tasks) {
    // Only parallel / active / pending coding tasks hold exclusive write locks
    if (task.role !== 'coder' || task.status === 'completed') continue;
    for (const filePath of task.ownedFiles) {
      const holders = ownership.get(filePath) ?? [];
      holders.push({ id: task.id, agentName: task.agentName });
      ownership.set(filePath, holders);
    }
  }

  const conflicts: FileOwnershipConflict[] = [];
  for (const [filePath, holders] of ownership.entries()) {
    if (holders.length > 1) {
      conflicts.push({
        filePath,
        taskIds: holders.map((h) => h.id),
        agentNames: holders.map((h) => h.agentName),
      });
    }
  }

  return conflicts;
}

export function getReadyTasks(tasks: AgentTask[]): AgentTask[] {
  const statusById = new Map(tasks.map((t) => [t.id, t.status]));
  return tasks.filter((task) => {
    if (task.status !== 'pending') return false;
    return task.dependsOn.every((depId) => statusById.get(depId) === 'completed');
  });
}

export type PolicyDecision = 'allow' | 'ask' | 'deny';

export function evaluateOperationPolicy(
  operation: OperationType,
  policies: SecurityPolicyRule[]
): { decision: PolicyDecision; ruleAction: PolicyAction; reason: string } {
  // Absolute invariant: credentials are never exposed to models regardless of UI state
  if (operation === 'access_credentials') {
    return {
      decision: 'deny',
      ruleAction: 'never_expose',
      reason: 'Credentials are isolated in the host secret store and never exposed to agent models.',
    };
  }

  const rule = policies.find((p) => p.operation === operation);
  if (!rule) {
    return {
      decision: 'ask',
      ruleAction: 'ask',
      reason: 'No explicit allow rule matched; requiring operator confirmation.',
    };
  }

  switch (rule.action) {
    case 'allow':
    case 'allow_workspace':
      return {
        decision: 'allow',
        ruleAction: rule.action,
        reason: `Permitted automatically under policy (${rule.label}).`,
      };
    case 'never_expose':
      return {
        decision: 'deny',
        ruleAction: rule.action,
        reason: `Operation denied by security policy (${rule.label}).`,
      };
    case 'restricted':
      return {
        decision: 'deny',
        ruleAction: rule.action,
        reason: `Blocked by sandbox network isolation (${rule.label}).`,
      };
    case 'policy_controlled':
    case 'ask':
    case 'explicit_approval':
    default:
      return {
        decision: 'ask',
        ruleAction: rule.action,
        reason: `Execution paused: ${rule.label} requires explicit operator approval.`,
      };
  }
}

export interface VerificationGateReport {
  verified: boolean;
  checks: Array<{
    id: string;
    label: string;
    passed: boolean;
    detail: string;
  }>;
}

export function computeVerificationGate(
  tasks: AgentTask[],
  testResults: TestCaseResult[],
  diagnostics: DiagnosticItem[]
): VerificationGateReport {
  const conflicts = detectFileOwnershipConflicts(tasks);
  const failedTasks = tasks.filter((t) => t.status === 'failed');
  const pendingApproval = tasks.filter((t) => t.status === 'awaiting_approval');
  const incompleteTasks = tasks.filter((t) => t.status !== 'completed');
  const failedTests = testResults.filter((t) => t.status === 'failed');
  const securityErrors = diagnostics.filter(
    (d) => d.severity === 'error' && (d.source === 'security' || d.source === 'syntax')
  );

  const checks = [
    {
      id: 'ownership',
      label: 'File Ownership Isolation',
      passed: conflicts.length === 0,
      detail:
        conflicts.length === 0
          ? 'Zero overlapping write locks across parallel worktrees'
          : `${conflicts.length} file lock conflict(s) detected`,
    },
    {
      id: 'tasks',
      label: 'Task Graph Completion',
      passed: tasks.length > 0 && incompleteTasks.length === 0 && failedTasks.length === 0,
      detail:
        tasks.length === 0
          ? 'No active mission tasks scheduled'
          : `${tasks.filter((t) => t.status === 'completed').length}/${tasks.length} tasks completed`,
    },
    {
      id: 'tests',
      label: 'Isolated Test Suite',
      passed: testResults.length > 0 && failedTests.length === 0,
      detail:
        testResults.length === 0
          ? 'Run test suite to verify changes'
          : `${testResults.length - failedTests.length}/${testResults.length} assertions passed`,
    },
    {
      id: 'security',
      label: 'Security & Syntax Inspection',
      passed: securityErrors.length === 0,
      detail:
        securityErrors.length === 0
          ? 'No critical security or syntax findings'
          : `${securityErrors.length} blocking error(s) found`,
    },
    {
      id: 'approvals',
      label: 'Governance Approval Gate',
      passed: pendingApproval.length === 0,
      detail:
        pendingApproval.length === 0
          ? 'All gated operations approved'
          : `${pendingApproval.length} operation(s) awaiting human approval`,
    },
  ];

  return {
    verified: checks.every((c) => c.passed),
    checks,
  };
}

export function buildMissionTaskGraph(
  brief: string,
  files: ProjectFile[],
  routingRules: RoutingRule[],
  models: ModelProfile[],
  automaticRouting = true
): AgentTask[] {
  const codeFiles = files.filter(
    (f) =>
      (f.language === 'typescript' || f.language === 'tsx' || f.language === 'html') &&
      !f.path.includes('.test.')
  );
  const testFiles = files.filter((f) => f.path.includes('.test.'));

  const primaryImplFiles = codeFiles.slice(0, Math.max(1, Math.ceil(codeFiles.length / 2))).map((f) => f.path);
  const secondaryImplFiles = codeFiles
    .slice(Math.max(1, Math.ceil(codeFiles.length / 2)))
    .map((f) => f.path);

  const pick = (category: AgentTask['category']) =>
    selectModelForTask(category, routingRules, models, { automaticRouting }).model.id;

  const shortBrief = brief.trim().slice(0, 72);

  return [
    {
      id: 'task-research',
      title: 'Inspect repository & dependency graph',
      description: `Index AST symbols, entry points, and existing modules relevant to: "${shortBrief}".`,
      role: 'research',
      agentName: 'Research Agent',
      category: 'repo_understanding',
      status: 'pending',
      dependsOn: [],
      ownedFiles: [],
      worktreeBranch: 'main',
      assignedModelId: pick('repo_understanding'),
      progress: 0,
      retries: 0,
      logs: [],
    },
    {
      id: 'task-architect',
      title: 'Design modular plan & file ownership',
      description: 'Partition implementation into non-overlapping Git worktrees and define test contracts.',
      role: 'architect',
      agentName: 'Architect Agent',
      category: 'complex_architecture',
      status: 'pending',
      dependsOn: ['task-research'],
      ownedFiles: [],
      worktreeBranch: 'main',
      assignedModelId: pick('complex_architecture'),
      progress: 0,
      retries: 0,
      logs: [],
    },
    {
      id: 'task-coder-core',
      title: 'Implement core logic updates',
      description: `Apply scoped engineering changes for "${shortBrief}" inside an isolated worktree.`,
      role: 'coder',
      agentName: 'Coding Agent A',
      category: 'large_implementation',
      status: 'pending',
      dependsOn: ['task-architect'],
      ownedFiles: primaryImplFiles,
      worktreeBranch: 'wt/core-impl',
      assignedModelId: pick('large_implementation'),
      progress: 0,
      retries: 0,
      logs: [],
    },
    {
      id: 'task-coder-ui',
      title: 'Update interface & integration layer',
      description: 'Wire UI state, preview surface, and supporting modules without conflicting with Core Agent files.',
      role: 'coder',
      agentName: 'Coding Agent B',
      category: 'simple_edit',
      status: 'pending',
      dependsOn: ['task-architect'],
      ownedFiles: secondaryImplFiles.length > 0 ? secondaryImplFiles : ['README.md'],
      worktreeBranch: 'wt/ui-layer',
      assignedModelId: pick('simple_edit'),
      progress: 0,
      retries: 0,
      logs: [],
    },
    {
      id: 'task-tester',
      title: 'Run isolated unit & Playwright QA suite',
      description: 'Execute test suite in isolated sandbox contexts and validate regressions.',
      role: 'tester',
      agentName: 'Testing Agent',
      category: 'debugging',
      status: 'pending',
      dependsOn: ['task-coder-core', 'task-coder-ui'],
      ownedFiles: testFiles.map((f) => f.path),
      worktreeBranch: 'wt/qa-verify',
      assignedModelId: pick('debugging'),
      progress: 0,
      retries: 0,
      logs: [],
    },
    {
      id: 'task-security',
      title: 'Static security & policy audit',
      description: 'Scan diffs for credential exposure, unsafe sinks, and supply-chain dependency risks.',
      role: 'security',
      agentName: 'Security Agent',
      category: 'security_analysis',
      status: 'pending',
      dependsOn: ['task-coder-core', 'task-coder-ui'],
      ownedFiles: [],
      worktreeBranch: 'wt/security-audit',
      assignedModelId: pick('security_analysis'),
      progress: 0,
      retries: 0,
      logs: [],
    },
    {
      id: 'task-integrator',
      title: 'Merge worktrees & pass verification gate',
      description: 'Rebase verified branches onto main after explicit approval and deliver final snapshot.',
      role: 'integrator',
      agentName: 'Integration Agent',
      category: 'code_review',
      status: 'pending',
      dependsOn: ['task-tester', 'task-security'],
      ownedFiles: [],
      worktreeBranch: 'main',
      assignedModelId: pick('code_review'),
      progress: 0,
      retries: 0,
      logs: [],
    },
  ];
}
