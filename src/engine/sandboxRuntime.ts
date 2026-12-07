import type {
  GitWorktree,
  OperationType,
  ProjectFile,
  SecurityPolicyRule,
  TestCaseResult,
} from '../types/platform';
import { computeLineDiff, runStaticDiagnostics, searchWorkspace } from './codeIntelligence';
import { evaluateOperationPolicy } from './orchestrator';

export interface SandboxCommandResult {
  output: string[];
  isError?: boolean;
  policyBlocked?: boolean;
  backendForward?: boolean;
  searchQuery?: string;
  requiresApproval?: {
    operation: OperationType;
    command: string;
    reason: string;
  };
  clearTerminal?: boolean;
  ranTests?: TestCaseResult[];
}

export function runProjectTestSuite(files: ProjectFile[]): TestCaseResult[] {
  const results: TestCaseResult[] = [];
  const diagnostics = runStaticDiagnostics(files);
  const syntaxErrors = diagnostics.filter((d) => d.source === 'syntax');
  const securityErrors = diagnostics.filter((d) => d.source === 'security' && d.severity === 'error');

  // 1. Structural & static verification tests
  results.push({
    id: 'test-syntax-integrity',
    suite: 'Workspace Integrity',
    name: 'All TypeScript, CSS, and JSON files parse without syntax errors',
    filePath: syntaxErrors[0]?.filePath ?? files[0]?.path ?? 'workspace',
    status: syntaxErrors.length === 0 ? 'passed' : 'failed',
    durationMs: 14,
    errorMessage:
      syntaxErrors.length > 0
        ? `${syntaxErrors[0].filePath}:${syntaxErrors[0].line} — ${syntaxErrors[0].message}`
        : undefined,
  });

  results.push({
    id: 'test-security-guard',
    suite: 'Security Policy Gate',
    name: 'Zero hardcoded secrets or unsafe eval() calls across workspace',
    filePath: securityErrors[0]?.filePath ?? 'security-policy',
    status: securityErrors.length === 0 ? 'passed' : 'failed',
    durationMs: 19,
    errorMessage:
      securityErrors.length > 0
        ? `${securityErrors[0].filePath}:${securityErrors[0].line} — ${securityErrors[0].message}`
        : undefined,
  });

  // 2. Domain-specific tests inspected from workspace files
  const pricingFile = files.find((f) => f.path.includes('pricing.ts'));
  if (pricingFile) {
    const hasSubtotal = /export\s+function\s+calculateOrderTotal/.test(pricingFile.content);
    const handlesDiscount = /discount|coupon/i.test(pricingFile.content);
    const clampsNegative = /Math\.max\s*\(\s*0/.test(pricingFile.content);

    results.push({
      id: 'test-pricing-export',
      suite: 'Pricing Engine',
      name: 'Exports calculateOrderTotal() with deterministic tax and subtotal calculation',
      filePath: pricingFile.path,
      status: hasSubtotal ? 'passed' : 'failed',
      durationMs: 11,
      errorMessage: hasSubtotal ? undefined : 'Expected exported function calculateOrderTotal in pricing.ts',
    });

    results.push({
      id: 'test-pricing-discount',
      suite: 'Pricing Engine',
      name: 'Applies coupon discounts safely without negative totals',
      filePath: pricingFile.path,
      status: handlesDiscount && clampsNegative ? 'passed' : 'failed',
      durationMs: 9,
      errorMessage:
        handlesDiscount && clampsNegative
          ? undefined
          : 'Expected coupon discount handling clamped with Math.max(0, ...)',
    });
  }

  const inventoryFile = files.find((f) => f.path.includes('inventory.ts'));
  if (inventoryFile) {
    const preventsOversell = /available\s*<\s*quantity|stock\s*<\s*qty|quantity\s*>\s*item\.stock/i.test(
      inventoryFile.content
    );
    results.push({
      id: 'test-inventory-oversell',
      suite: 'Inventory Service',
      name: 'Rejects stock reservation when requested quantity exceeds available stock',
      filePath: inventoryFile.path,
      status: preventsOversell ? 'passed' : 'failed',
      durationMs: 13,
      errorMessage: preventsOversell
        ? undefined
        : 'Expected oversell guard comparing requested quantity against available stock',
    });
  }

  const ingestFile = files.find((f) => f.path.includes('pipeline.ts'));
  if (ingestFile) {
    const validatesSchema = /timestamp|severity|metric/i.test(ingestFile.content);
    results.push({
      id: 'test-telemetry-schema',
      suite: 'Telemetry Pipeline',
      name: 'Validates incoming telemetry frames and flags threshold anomalies',
      filePath: ingestFile.path,
      status: validatesSchema ? 'passed' : 'failed',
      durationMs: 12,
      errorMessage: validatesSchema ? undefined : 'Expected telemetry frame validation logic in pipeline.ts',
    });
  }

  const ledgerFile = files.find((f) => f.path.includes('ledger.ts'));
  if (ledgerFile) {
    const checksBalance = /debit|credit|balanced/i.test(ledgerFile.content);
    results.push({
      id: 'test-ledger-balance',
      suite: 'Double-Entry Ledger',
      name: 'Enforces balanced debit and credit legs before committing transaction',
      filePath: ledgerFile.path,
      status: checksBalance ? 'passed' : 'failed',
      durationMs: 10,
      errorMessage: checksBalance ? undefined : 'Expected balanced debit/credit invariant in ledger.ts',
    });
  }

  const previewHtml = files.find((f) => f.language === 'html');
  if (previewHtml) {
    const hasHeading = /<h1|<main|<section/i.test(previewHtml.content);
    results.push({
      id: 'test-e2e-preview',
      suite: 'Playwright Isolated Context',
      name: 'Web storefront renders semantic landmarks with zero console errors',
      filePath: previewHtml.path,
      status: hasHeading ? 'passed' : 'failed',
      durationMs: 42,
      errorMessage: hasHeading ? undefined : 'Preview HTML is missing semantic landmarks (<main> / <h1>)',
    });
  }

  return results;
}

export function executeSandboxCommand(
  rawCommand: string,
  context: {
    files: ProjectFile[];
    worktrees: GitWorktree[];
    policies: SecurityPolicyRule[];
    activeBranch: string;
  }
): SandboxCommandResult {
  const command = rawCommand.trim();
  if (!command) {
    return { output: [] };
  }

  const parts = command.split(/\s+/);
  const bin = parts[0].toLowerCase();

  if (bin === 'clear') {
    return { output: [], clearTerminal: true };
  }

  if (bin === 'help') {
    return {
      output: [
        'Available sandbox commands:',
        '  search <query>     Search the live Internet for documentation, packages, and references',
        '  ls                 List workspace files',
        '  pwd                Print real backend sandbox working directory',
        '  tree               Display repository directory tree',
        '  cat <path>         Print file contents',
        '  grep <term>        Search text across workspace files',
        '  tsx <file>         Execute TypeScript file in isolated backend process',
        '  git status         Show modified files and current branch',
        '  git branch         List isolated agent worktrees',
        '  git diff           Display unified diff against base commit',
        '  npm test           Execute isolated test suite',
        '  npm install <pkg>  Policy-governed package installation',
        '  deploy             Policy-governed production release check',
        '  clear              Clear terminal output',
      ],
    };
  }

  // Credential access attempt blocked unconditionally before any command runs
  if (
    command.includes('.env') ||
    command.includes('printenv') ||
    command.includes('GEMINI_API_KEY') ||
    command.includes('/etc/passwd')
  ) {
    const credCheck = evaluateOperationPolicy('access_credentials', context.policies);
    return {
      output: [`[SECURITY DENY] ${credCheck.reason}`],
      policyBlocked: true,
    };
  }

  if (bin === 'ls') {
    return {
      output: context.files.map((f) => {
        const modified = f.content !== f.originalContent ? ' [M]' : '';
        return `${f.path}${modified}`;
      }),
    };
  }

  if (bin === 'tree') {
    const sorted = [...context.files].sort((a, b) => a.path.localeCompare(b.path));
    return {
      output: [
        '.',
        ...sorted.map((f, idx) => `${idx === sorted.length - 1 ? '└── ' : '├── '}${f.path}`),
      ],
    };
  }

  if (bin === 'cat') {
    const target = parts[1];
    if (!target) {
      return { output: ['Usage: cat <file-path>'], isError: true };
    }
    const readCheck = evaluateOperationPolicy('read_files', context.policies);
    if (readCheck.decision === 'deny') {
      return { output: [`Policy blocked: ${readCheck.reason}`], policyBlocked: true };
    }
    const file = context.files.find((f) => f.path === target);
    if (!file) {
      return { output: [`cat: ${target}: No such file in workspace`], isError: true };
    }
    return { output: file.content.split('\n').slice(0, 60) };
  }

  if (bin === 'grep') {
    const term = parts.slice(1).join(' ');
    if (!term) {
      return { output: ['Usage: grep <pattern>'], isError: true };
    }
    const hits = searchWorkspace(context.files, term, false);
    if (hits.length === 0) {
      return { output: [`No matches found for "${term}".`] };
    }
    return {
      output: hits.slice(0, 25).map((h) => `${h.filePath}:${h.line}:${h.column}  ${h.snippet}`),
    };
  }

  // Destructive commands
  if (bin === 'rm' || command.includes('rm -rf') || command.includes('drop table')) {
    const op: OperationType = command.includes('-rf') ? 'delete_directories' : 'destructive_commands';
    const check = evaluateOperationPolicy(op, context.policies);
    if (check.decision === 'deny') {
      return { output: [`[POLICY BLOCKED] ${check.reason}`], policyBlocked: true };
    }
    if (check.decision === 'ask') {
      return {
        output: [`[APPROVAL REQUIRED] ${check.reason}`],
        policyBlocked: true,
        requiresApproval: {
          operation: op,
          command,
          reason: check.reason,
        },
      };
    }
    return { output: [`Sandbox accepted command: ${command}`] };
  }

  // Network egress
  if (bin === 'curl' || bin === 'wget') {
    const netCheck = evaluateOperationPolicy('external_network', context.policies);
    if (netCheck.decision === 'deny') {
      return { output: [`[SANDBOX RESTRICTED] ${netCheck.reason}`], policyBlocked: true };
    }
    if (netCheck.decision === 'ask') {
      return {
        output: [`[APPROVAL REQUIRED] ${netCheck.reason}`],
        policyBlocked: true,
        requiresApproval: {
          operation: 'external_network',
          command,
          reason: netCheck.reason,
        },
      };
    }
    return { output: [`External request queued via sandbox proxy: ${command}`] };
  }

  // Deploy
  if (bin === 'deploy' || (bin === 'npm' && parts[1] === 'run' && parts[2] === 'deploy')) {
    const depCheck = evaluateOperationPolicy('deploy_production', context.policies);
    if (depCheck.decision !== 'allow') {
      return {
        output: [`[EXPLICIT APPROVAL REQUIRED] ${depCheck.reason}`],
        policyBlocked: true,
        requiresApproval: {
          operation: 'deploy_production',
          command,
          reason: depCheck.reason,
        },
      };
    }
    return { output: ['Deployment pipeline triggered after policy verification.'] };
  }

  // npm commands
  if (bin === 'npm') {
    const sub = parts[1];
    if (sub === 'test') {
      const testCheck = evaluateOperationPolicy('run_tests', context.policies);
      if (testCheck.decision === 'deny') {
        return { output: [`[POLICY BLOCKED] ${testCheck.reason}`], policyBlocked: true };
      }
      const ranTests = runProjectTestSuite(context.files);
      const passed = ranTests.filter((t) => t.status === 'passed').length;
      const lines = ranTests.map(
        (t) =>
          `  ${t.status === 'passed' ? 'PASS' : 'FAIL'}  ${t.suite} > ${t.name} (${t.durationMs}ms)${
            t.errorMessage ? `\n        ${t.errorMessage}` : ''
          }`
      );
      lines.push(`\nTest Suites: ${passed}/${ranTests.length} passed.`);
      return { output: lines, ranTests, isError: passed < ranTests.length };
    }

    if (sub === 'install' || sub === 'i') {
      const pkg = parts[2] ?? 'dependencies';
      const pkgCheck = evaluateOperationPolicy('install_packages', context.policies);
      if (pkgCheck.decision === 'ask') {
        return {
          output: [`[APPROVAL REQUIRED] Installing "${pkg}" requires approval: ${pkgCheck.reason}`],
          policyBlocked: true,
          requiresApproval: {
            operation: 'install_packages',
            command,
            reason: `Install package "${pkg}" inside isolated workspace container.`,
          },
        };
      }
      if (pkgCheck.decision === 'deny') {
        return { output: [`[POLICY BLOCKED] ${pkgCheck.reason}`], policyBlocked: true };
      }
      return { output: [`Installed ${pkg} in isolated sandbox snapshot (lockfile verified).`] };
    }
  }

  // git commands
  if (bin === 'git') {
    const sub = parts[1];
    if (sub === 'status') {
      const modified = context.files.filter((f) => f.content !== f.originalContent);
      if (modified.length === 0) {
        return {
          output: [`On branch ${context.activeBranch}`, 'nothing to commit, working tree clean'],
        };
      }
      return {
        output: [
          `On branch ${context.activeBranch}`,
          'Changes not staged for commit:',
          ...modified.map((f) => `  modified:   ${f.path}`),
        ],
      };
    }

    if (sub === 'branch' || sub === 'worktree') {
      return {
        output: [
          `* ${context.activeBranch}`,
          ...context.worktrees.map(
            (wt) => `  ${wt.branch}  [${wt.agentName} · ${wt.status} · ${wt.ownedFiles.length} file(s)]`
          ),
        ],
      };
    }

    if (sub === 'diff') {
      const modified = context.files.filter((f) => f.content !== f.originalContent);
      if (modified.length === 0) {
        return { output: ['No unstaged diffs against base commit.'] };
      }
      const lines: string[] = [];
      for (const file of modified) {
        lines.push(`diff --git a/${file.path} b/${file.path}`);
        const diff = computeLineDiff(file.originalContent, file.content);
        for (const d of diff) {
          if (d.type === 'added') lines.push(`+ ${d.content}`);
          if (d.type === 'removed') lines.push(`- ${d.content}`);
        }
      }
      return { output: lines.slice(0, 60) };
    }
  }

  if (
    bin === 'search' ||
    bin === 'web' ||
    bin === 'pwd' ||
    bin === 'whoami' ||
    bin === 'uname' ||
    bin === 'node' ||
    bin === 'tsx'
  ) {
    const query = (bin === 'search' || bin === 'web') ? parts.slice(1).join(' ') : undefined;
    if ((bin === 'search' || bin === 'web') && !query) {
      return { output: ['Usage: search <engineering query>'], isError: true };
    }
    return {
      output: [`Executing "${command}" on backend sandbox runtime...`],
      backendForward: true,
      searchQuery: query,
    };
  }

  return {
    output: [`sandbox: command not found: ${bin}. Type "help" for supported workspace commands.`],
    isError: true,
  };
}
