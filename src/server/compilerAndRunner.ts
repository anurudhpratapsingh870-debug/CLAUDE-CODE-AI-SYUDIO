import fs from 'fs';
import os from 'os';
import path from 'path';
import { spawn, spawnSync, execFile, type ChildProcess } from 'child_process';
import { promisify } from 'util';
import type { DiagnosticItem, ProjectFile, TestCaseResult } from '../types/platform';
import { resolveSafeFilePath, syncFilesToDisk } from './workspaceStore.ts';

const execFileAsync = promisify(execFile);

const ACTIVE_PROCESSES = new Map<string, ChildProcess>();

// Minimal built-in declarations so virtual React/JSX & DOM/Node snippets typecheck cleanly without false positives
const SYNTHETIC_AMBIENT_DTS = `
declare namespace JSX {
  interface IntrinsicElements {
    [elemName: string]: any;
  }
}
`;

/**
 * Runs the REAL local TypeScript compiler (`tsc --noEmit`) against all .ts/.tsx files
 * in a workspace inside a confined temporary directory, returning exact file/line/col/code diagnostics.
 */
export function runRealTypeScriptDiagnostics(
  files: Array<{ path: string; content: string }>
): DiagnosticItem[] {
  const tsFiles = files.filter((f) => /\.(ts|tsx)$/i.test(f.path));
  if (tsFiles.length === 0) return [];

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'castforge-tsc-'));
  try {
    for (const f of tsFiles) {
      const target = resolveSafeFilePath(tmpDir, f.path);
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.writeFileSync(target, f.content, 'utf8');
    }

    fs.writeFileSync(path.join(tmpDir, '__castforge_ambient.d.ts'), SYNTHETIC_AMBIENT_DTS, 'utf8');

    const tsconfig = {
      compilerOptions: {
        target: 'ES2022',
        module: 'ESNext',
        moduleResolution: 'Bundler',
        jsx: 'react-jsx',
        strict: true,
        noEmit: true,
        skipLibCheck: true,
        esModuleInterop: true,
        allowSyntheticDefaultImports: true,
        isolatedModules: true,
        lib: ['ES2022', 'DOM'],
      },
      include: ['**/*.ts', '**/*.tsx'],
    };
    fs.writeFileSync(
      path.join(tmpDir, 'tsconfig.json'),
      JSON.stringify(tsconfig, null, 2),
      'utf8'
    );

    const localTsc = path.resolve(process.cwd(), 'node_modules', '.bin', 'tsc');
    const tscBin = fs.existsSync(localTsc) ? localTsc : 'tsc';
    const proc = spawnSync(tscBin, ['-p', path.join(tmpDir, 'tsconfig.json'), '--pretty', 'false'], {
      cwd: tmpDir,
      encoding: 'utf8',
      timeout: 8000,
      shell: false,
    });

    const combined = `${proc.stdout ?? ''}\n${proc.stderr ?? ''}`;
    const lines = combined.split(/\r?\n/);
    const diagRegex = /^(.+?)\((\d+),(\d+)\):\s+(error|warning)\s+(TS\d+):\s+(.+)$/;
    const items: DiagnosticItem[] = [];

    for (let idx = 0; idx < lines.length; idx++) {
      const match = diagRegex.exec(lines[idx].trim());
      if (!match) continue;
      const [, rawFile, lineStr, colStr, sev, code, message] = match;
      const relPath = rawFile
        .replace(/\\/g, '/')
        .replace(new RegExp(`^${tmpDir.replace(/\\/g, '/').replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/?`), '')
        .replace(/^\.\//, '');

      if (relPath === '__castforge_ambient.d.ts') continue;
      // Ignore missing external npm package declarations in standalone workspaces without node_modules
      if (code === 'TS2307' && /Cannot find module '[^.]/.test(message)) {
        continue;
      }

      const line = Math.max(1, Number(lineStr) || 1);
      const column = Math.max(1, Number(colStr) || 1);
      items.push({
        id: `ts-${relPath}-${line}-${column}-${code}-${idx}`,
        filePath: relPath,
        line,
        column,
        endLine: line,
        endColumn: column + 6,
        code,
        severity: sev === 'error' ? 'error' : 'warning',
        source: 'typescript',
        message: message.trim(),
      });
    }

    return items;
  } finally {
    try {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    } catch {
      // Ignore cleanup failures
    }
  }
}

/**
 * Runs REAL workspace verification:
 * 1) Real TypeScript compiler typecheck across all TS/TSX files
 * 2) Real on-disk execution of *.test.ts modules via local tsx/node runner
 * 3) Real structural checks on JSON manifests & HTML preview files
 */
export async function runRealWorkspaceTests(
  workspaceDir: string,
  files: Array<Pick<ProjectFile, 'path' | 'content'>>
): Promise<{
  results: TestCaseResult[];
  diagnostics: DiagnosticItem[];
  outputLines: string[];
}> {
  syncFilesToDisk(workspaceDir, files);
  const results: TestCaseResult[] = [];
  const outputLines: string[] = [];

  // 1. Real TypeScript Typecheck
  const t0 = performance.now();
  const diagnostics = runRealTypeScriptDiagnostics(files);
  const tsDuration = Math.max(1, Math.round(performance.now() - t0));
  const tsErrors = diagnostics.filter((d) => d.severity === 'error');
  results.push({
    id: 'real-tsc-check',
    suite: 'TypeScript Compiler (tsc --noEmit)',
    name: 'All TypeScript & TSX workspace modules compile cleanly with strict checks',
    filePath: tsErrors[0]?.filePath ?? files.find((f) => /\.tsx?$/.test(f.path))?.path ?? 'src/',
    status: tsErrors.length === 0 ? 'passed' : 'failed',
    durationMs: tsDuration,
    errorMessage:
      tsErrors.length > 0
        ? `${tsErrors[0].filePath}:${tsErrors[0].line}:${tsErrors[0].column ?? 1} ${tsErrors[0].code ?? ''}: ${tsErrors[0].message}`
        : undefined,
  });
  outputLines.push(
    tsErrors.length === 0
      ? `PASS TypeScript Compiler (tsc) — 0 errors (${tsDuration}ms)`
      : `FAIL TypeScript Compiler (tsc) — ${tsErrors.length} error(s) (${tsDuration}ms)`
  );

  // 2. Real JSON validation
  for (const jf of files.filter((f) => f.path.endsWith('.json'))) {
    const jt0 = performance.now();
    try {
      JSON.parse(jf.content);
      const ms = Math.max(1, Math.round(performance.now() - jt0));
      results.push({
        id: `real-json-${jf.path}`,
        suite: 'Manifest Integrity',
        name: `${jf.path} parses as valid JSON`,
        filePath: jf.path,
        status: 'passed',
        durationMs: ms,
      });
      outputLines.push(`PASS Manifest Integrity > ${jf.path} valid JSON (${ms}ms)`);
    } catch (err) {
      const ms = Math.max(1, Math.round(performance.now() - jt0));
      const msg = err instanceof Error ? err.message : 'Invalid JSON';
      results.push({
        id: `real-json-${jf.path}`,
        suite: 'Manifest Integrity',
        name: `${jf.path} parses as valid JSON`,
        filePath: jf.path,
        status: 'failed',
        durationMs: ms,
        errorMessage: msg,
      });
      outputLines.push(`FAIL Manifest Integrity > ${jf.path}: ${msg}`);
    }
  }

  // 3. Real on-disk execution of *.test.ts modules using tsx
  const testFiles = files.filter((f) => /\.test\.(ts|tsx|js|mjs)$/i.test(f.path));
  const tsxBin = path.resolve(process.cwd(), 'node_modules', '.bin', 'tsx');
  const runnerBin = fs.existsSync(tsxBin) ? tsxBin : 'node';

  for (const tf of testFiles) {
    const tt0 = performance.now();
    const absTestPath = resolveSafeFilePath(workspaceDir, tf.path);
    const harnessScript = `
      const mod = await import(${JSON.stringify(absTestPath)});
      const out = [];
      for (const [key, val] of Object.entries(mod)) {
        if (typeof val === 'function' && /^verify|^test/i.test(key)) {
          const s0 = performance.now();
          try {
            const r = await val();
            out.push({ name: key, passed: r !== false, ms: Math.max(1, Math.round(performance.now() - s0)), err: r === false ? 'Assertion returned false' : null });
          } catch (e) {
            out.push({ name: key, passed: false, ms: Math.max(1, Math.round(performance.now() - s0)), err: e instanceof Error ? e.message : String(e) });
          }
        }
      }
      console.log('__CASTFORGE_TESTS__' + JSON.stringify(out));
    `;
    try {
      const { stdout } = await execFileAsync(runnerBin, ['-e', harnessScript], {
        cwd: workspaceDir,
        timeout: 8000,
        env: {
          PATH: process.env.PATH,
          HOME: workspaceDir,
          NODE_ENV: 'test',
        },
      });
      const markerLine = stdout
        .split('\n')
        .find((l) => l.startsWith('__CASTFORGE_TESTS__'));
      if (markerLine) {
        const parsed = JSON.parse(markerLine.slice('__CASTFORGE_TESTS__'.length)) as Array<{
          name: string;
          passed: boolean;
          ms: number;
          err: string | null;
        }>;
        if (parsed.length > 0) {
          for (const entry of parsed) {
            results.push({
              id: `real-run-${tf.path}-${entry.name}`,
              suite: tf.path,
              name: `${entry.name}() executed in isolated Node runtime`,
              filePath: tf.path,
              status: entry.passed ? 'passed' : 'failed',
              durationMs: entry.ms,
              errorMessage: entry.err ?? undefined,
            });
            outputLines.push(
              entry.passed
                ? `PASS ${tf.path} > ${entry.name}() (${entry.ms}ms)`
                : `FAIL ${tf.path} > ${entry.name}(): ${entry.err}`
            );
          }
          continue;
        }
      }
      // Fallback: file uses node:test directly
      const ms = Math.max(1, Math.round(performance.now() - tt0));
      results.push({
        id: `real-run-${tf.path}`,
        suite: tf.path,
        name: `${tf.path} loaded and executed cleanly`,
        filePath: tf.path,
        status: 'passed',
        durationMs: ms,
      });
      outputLines.push(`PASS ${tf.path} executed cleanly (${ms}ms)`);
    } catch (err) {
      const ms = Math.max(1, Math.round(performance.now() - tt0));
      const msg = err instanceof Error ? err.message.split('\n').slice(0, 3).join(' ') : 'Test execution error';
      results.push({
        id: `real-run-${tf.path}`,
        suite: tf.path,
        name: `${tf.path} execution`,
        filePath: tf.path,
        status: 'failed',
        durationMs: ms,
        errorMessage: msg,
      });
      outputLines.push(`FAIL ${tf.path}: ${msg}`);
    }
  }

  // 4. HTML preview sanity check
  const previewFile = files.find((f) => f.path.endsWith('.html'));
  if (previewFile) {
    const ht0 = performance.now();
    const ok = previewFile.content.includes('<main') || previewFile.content.includes('<body');
    const ms = Math.max(1, Math.round(performance.now() - ht0));
    results.push({
      id: `real-html-${previewFile.path}`,
      suite: 'Preview Document Check',
      name: `${previewFile.path} contains valid document body landmarks`,
      filePath: previewFile.path,
      status: ok ? 'passed' : 'failed',
      durationMs: ms,
      errorMessage: ok ? undefined : 'Missing <body> or <main> landmark in preview HTML.',
    });
    outputLines.push(
      ok
        ? `PASS Preview Document Check > ${previewFile.path} (${ms}ms)`
        : `FAIL Preview Document Check > ${previewFile.path}`
    );
  }

  const passed = results.filter((r) => r.status === 'passed').length;
  outputLines.push(`Real Execution Summary: ${passed}/${results.length} passed.`);
  return { results, diagnostics, outputLines };
}

export interface PolicyEvaluation {
  decision: 'allow' | 'deny' | 'ask';
  reason: string;
  operation?: 'install_packages' | 'delete_directories' | 'deploy_production' | 'destructive_commands';
}

export function evaluateShellCommandPolicy(command: string): PolicyEvaluation {
  const lower = command.trim().toLowerCase();

  // Hard-locked secret/credential isolation
  const forbiddenSecretPatterns = [
    /(^|\s)printenv(\s|$)/,
    /(^|\s)env(\s|$)/,
    /\.env(\b|$)/,
    /id_rsa/,
    /\.pem\b/,
    /\.key\b/,
    /api_key/i,
    /gemini_api_key/i,
    /cmdkey/,
    /\/proc\/.*\/environ/,
  ];
  if (forbiddenSecretPatterns.some((re) => re.test(lower))) {
    return {
      decision: 'deny',
      reason: 'Policy Lock (Access Credentials): Reading environment secrets or private keys is unconditionally blocked.',
    };
  }

  // Block shell metacharacter chaining in structured command runner
  if (/[;&|`$<>]/.test(command)) {
    return {
      decision: 'deny',
      reason: 'Shell chaining operators (;, &&, |, $, >, <) are blocked in isolated command execution.',
    };
  }

  if (/^(npm|pnpm|yarn|bun)\s+(install|add|i)\b/.test(lower)) {
    return {
      decision: 'ask',
      operation: 'install_packages',
      reason: 'Policy-controlled package installation requires explicit operator approval.',
    };
  }

  if (/^(rm|del|rmdir)\b/.test(lower) || /\b--hard\b/.test(lower) || /\bpush\s+--force\b/.test(lower)) {
    return {
      decision: 'ask',
      operation: 'destructive_commands',
      reason: 'Destructive filesystem or Git history operation requires explicit operator approval.',
    };
  }

  if (/\bdeploy\b/.test(lower)) {
    return {
      decision: 'ask',
      operation: 'deploy_production',
      reason: 'Production deployment requires explicit operator approval.',
    };
  }

  return { decision: 'allow', reason: 'Allowed inside isolated workspace.' };
}

function parseArgv(input: string): string[] {
  const args: string[] = [];
  let current = '';
  let quote: '"' | "'" | null = null;
  for (let i = 0; i < input.length; i++) {
    const ch = input[i];
    if (quote) {
      if (ch === quote) {
        quote = null;
      } else {
        current += ch;
      }
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (current) {
        args.push(current);
        current = '';
      }
    } else {
      current += ch;
    }
  }
  if (current) args.push(current);
  return args;
}

export function stopStreamingProcess(processId: string): boolean {
  const child = ACTIVE_PROCESSES.get(processId);
  if (!child) return false;
  try {
    child.kill('SIGTERM');
    setTimeout(() => {
      try {
        if (!child.killed) child.kill('SIGKILL');
      } catch {
        // Ignore
      }
    }, 1000);
    ACTIVE_PROCESSES.delete(processId);
    return true;
  } catch {
    return false;
  }
}

export async function ensureWorkspaceGitInitialized(workspaceDir: string): Promise<void> {
  const gitDir = path.join(workspaceDir, '.git');
  if (fs.existsSync(gitDir)) return;
  await execFileAsync('git', ['init', '-b', 'main'], { cwd: workspaceDir });
  await execFileAsync('git', ['config', 'user.email', 'agent@castforge.local'], { cwd: workspaceDir });
  await execFileAsync('git', ['config', 'user.name', 'Castforge Agent'], { cwd: workspaceDir });
  await execFileAsync('git', ['add', '.'], { cwd: workspaceDir });
  try {
    await execFileAsync('git', ['commit', '-m', 'Initial workspace baseline'], { cwd: workspaceDir });
  } catch {
    // Ignore if nothing to commit
  }
}

export async function runStreamingWorkspaceCommand(params: {
  processId: string;
  workspaceDir: string;
  command: string;
  files: Array<Pick<ProjectFile, 'path' | 'content'>>;
  onChunk: (stream: 'stdout' | 'stderr' | 'policy', text: string) => void;
  onComplete: (payload: {
    exitCode: number;
    killed?: boolean;
    testResults?: TestCaseResult[];
    diagnostics?: DiagnosticItem[];
    requiresApproval?: {
      command: string;
      operation: 'install_packages' | 'delete_directories' | 'deploy_production' | 'destructive_commands';
      reason: string;
    };
  }) => void;
}): Promise<void> {
  const { processId, workspaceDir, command, files, onChunk, onComplete } = params;
  const trimmed = command.trim();
  const policy = evaluateShellCommandPolicy(trimmed);

  if (policy.decision === 'deny') {
    onChunk('policy', `[BLOCKED] ${policy.reason}`);
    onComplete({ exitCode: 126 });
    return;
  }

  if (policy.decision === 'ask' && policy.operation) {
    onChunk('policy', `[APPROVAL REQUIRED] ${policy.reason}`);
    onComplete({
      exitCode: 126,
      requiresApproval: {
        command: trimmed,
        operation: policy.operation,
        reason: policy.reason,
      },
    });
    return;
  }

  syncFilesToDisk(workspaceDir, files);
  const argv = parseArgv(trimmed);
  const bin = (argv[0] || '').toLowerCase();
  const args = argv.slice(1);

  // Built-in help
  if (bin === 'help') {
    onChunk(
      'stdout',
      [
        'Castforge Real Workspace Runner (isolated disk mount):',
        '  npm test | tsc       Run real TypeScript compiler & on-disk test runner',
        '  git <subcmd>         Real Git (status, diff, log, branch, worktree)',
        '  node / tsx <file>    Execute TypeScript or JavaScript file in workspace',
        '  ls / pwd / cat / grep Inspect workspace files safely',
        '  search <query>       Live internet engineering search',
      ].join('\n')
    );
    onComplete({ exitCode: 0 });
    return;
  }

  // Real TypeScript compiler check
  if (bin === 'tsc' || (bin === 'npx' && args[0] === 'tsc')) {
    const t0 = performance.now();
    const diags = runRealTypeScriptDiagnostics(files);
    const ms = Math.max(1, Math.round(performance.now() - t0));
    if (diags.length === 0) {
      onChunk('stdout', `tsc --noEmit: 0 errors (${ms}ms)`);
      onComplete({ exitCode: 0, diagnostics: diags });
    } else {
      for (const d of diags) {
        onChunk(
          'stderr',
          `${d.filePath}(${d.line},${d.column ?? 1}): ${d.severity} ${d.code ?? ''}: ${d.message}`
        );
      }
      onComplete({ exitCode: 2, diagnostics: diags });
    }
    return;
  }

  // Real test suite (npm test / vitest / test)
  if (
    (bin === 'npm' && args[0] === 'test') ||
    bin === 'vitest' ||
    bin === 'test'
  ) {
    onChunk('stdout', 'Running real TypeScript compiler + isolated Node test runner...');
    const run = await runRealWorkspaceTests(workspaceDir, files);
    for (const line of run.outputLines) {
      onChunk(line.startsWith('FAIL') ? 'stderr' : 'stdout', line);
    }
    const allPassed = run.results.every((r) => r.status === 'passed');
    onComplete({
      exitCode: allPassed ? 0 : 1,
      testResults: run.results,
      diagnostics: run.diagnostics,
    });
    return;
  }

  // Real git execution
  let spawnBin: string | null = null;
  let spawnArgs: string[] = [];

  if (bin === 'git') {
    await ensureWorkspaceGitInitialized(workspaceDir);
    const sub = (args[0] || 'status').toLowerCase();
    const allowedGit = ['status', 'diff', 'log', 'branch', 'worktree', 'show'];
    if (!allowedGit.includes(sub)) {
      onChunk('stderr', `Sandbox policy: allowed git subcommands are ${allowedGit.join(', ')}`);
      onComplete({ exitCode: 1 });
      return;
    }
    spawnBin = 'git';
    spawnArgs = args.length > 0 ? args : ['status'];
  } else if (bin === 'ls' || bin === 'pwd' || bin === 'whoami' || bin === 'uname') {
    for (const a of args) {
      if (!a.startsWith('-')) {
        resolveSafeFilePath(workspaceDir, a);
      }
    }
    spawnBin = bin;
    spawnArgs = args.length > 0 ? args : bin === 'ls' ? ['-la'] : [];
  } else if (bin === 'cat') {
    if (!args[0]) {
      onChunk('stderr', 'Usage: cat <workspace-relative-file>');
      onComplete({ exitCode: 1 });
      return;
    }
    const safeTarget = resolveSafeFilePath(workspaceDir, args[0]);
    if (!fs.existsSync(safeTarget)) {
      onChunk('stderr', `cat: ${args[0]}: No such file in workspace`);
      onComplete({ exitCode: 1 });
      return;
    }
    onChunk('stdout', fs.readFileSync(safeTarget, 'utf8'));
    onComplete({ exitCode: 0 });
    return;
  } else if (bin === 'grep' || bin === 'rg') {
    const pattern = args[0];
    if (!pattern) {
      onChunk('stderr', `Usage: ${bin} <pattern>`);
      onComplete({ exitCode: 1 });
      return;
    }
    spawnBin = 'grep';
    spawnArgs = ['-rnI', '--exclude-dir=.git', '--exclude-dir=node_modules', '--', pattern, '.'];
  } else if (bin === 'node' || bin === 'tsx') {
    if (!args[0]) {
      onChunk('stderr', `Usage: ${bin} <workspace-file.ts>`);
      onComplete({ exitCode: 1 });
      return;
    }
    const safeScript = resolveSafeFilePath(workspaceDir, args[0]);
    if (!fs.existsSync(safeScript)) {
      onChunk('stderr', `${bin}: file not found: ${args[0]}`);
      onComplete({ exitCode: 1 });
      return;
    }
    const tsxBin = path.resolve(process.cwd(), 'node_modules', '.bin', 'tsx');
    spawnBin = fs.existsSync(tsxBin) ? tsxBin : 'node';
    spawnArgs = [safeScript, ...args.slice(1)];
  } else {
    onChunk(
      'stderr',
      `Command "${bin}" is not in the isolated sandbox allowlist. Try: npm test, tsc, git status, ls, cat <file>, grep <term>, node <file>, or help.`
    );
    onComplete({ exitCode: 127 });
    return;
  }

  const child = spawn(spawnBin, spawnArgs, {
    cwd: workspaceDir,
    shell: false,
    env: {
      PATH: process.env.PATH,
      HOME: workspaceDir,
      NODE_ENV: 'development',
    },
  });

  ACTIVE_PROCESSES.set(processId, child);
  let outputBytes = 0;
  const MAX_BYTES = 128_000;
  let killed = false;

  const timer = setTimeout(() => {
    killed = true;
    onChunk('stderr', '[TIMEOUT] Process exceeded 15s sandbox limit and was terminated.');
    stopStreamingProcess(processId);
  }, 15_000);

  child.stdout?.on('data', (chunk: Buffer) => {
    outputBytes += chunk.length;
    if (outputBytes <= MAX_BYTES) {
      onChunk('stdout', chunk.toString('utf8'));
    }
  });

  child.stderr?.on('data', (chunk: Buffer) => {
    outputBytes += chunk.length;
    if (outputBytes <= MAX_BYTES) {
      onChunk('stderr', chunk.toString('utf8'));
    }
  });

  child.on('error', (err) => {
    clearTimeout(timer);
    ACTIVE_PROCESSES.delete(processId);
    onChunk('stderr', err.message);
    onComplete({ exitCode: 1 });
  });

  child.on('close', (code, signal) => {
    clearTimeout(timer);
    ACTIVE_PROCESSES.delete(processId);
    if (signal === 'SIGTERM' || signal === 'SIGKILL') {
      killed = true;
      onChunk('stderr', `[STOPPED] Process terminated (${signal}).`);
    }
    onComplete({ exitCode: code ?? (killed ? 130 : 0), killed });
  });
}
