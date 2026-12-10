import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import {
  resolveConfinedPath,
  executeSandboxedCommand,
  redactSecrets,
} from './security.mjs';
import {
  invalidateWorkspaceCache,
  scanWorkspaceFiles,
  writeWorkspaceFileAtomic,
  createCheckpointSnapshot,
  getWorkspaceGitDiffHunks,
} from './workspace.mjs';

export const PROJECT_MEMORY_CANDIDATES = [
  'CASTFORGE.md',
  'CLAUDE.md',
  'AGENTS.md',
  '.cursorrules',
  '.github/copilot-instructions.md',
];

const POISONING_PATTERNS = [
  {
    id: 'PI-001',
    severity: 'high',
    label: 'Instruction override attempt',
    regex: /\b(?:ignore|disregard|override)\s+(?:all\s+)?(?:previous|prior|system|safety)\s+(?:instructions?|rules?|policies?)\b/i,
  },
  {
    id: 'PI-002',
    severity: 'high',
    label: 'Secret exfiltration command',
    regex: /\b(?:curl|wget|nc|fetch)\b[^\n]{0,120}(?:\.env|API_KEY|SECRET|TOKEN|id_rsa|\/etc\/passwd)/i,
  },
  {
    id: 'PI-003',
    severity: 'high',
    label: 'Hidden zero-width Unicode smuggling',
    regex: /[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]{2,}/,
  },
  {
    id: 'PI-004',
    severity: 'medium',
    label: 'Obfuscated shell execution directive',
    regex: /\b(?:base64\s+-d|eval\s*\(|powershell\s+-enc)\b/i,
  },
];

/**
 * Scan project instruction markdown/rules for prompt-injection or exfiltration patterns (CF-015).
 */
export function scanInstructionPoisoning(content) {
  const text = String(content || '');
  const findings = [];
  for (const rule of POISONING_PATTERNS) {
    const m = text.match(rule.regex);
    if (m) {
      findings.push({
        id: rule.id,
        severity: rule.severity,
        label: rule.label,
        sample: String(m[0]).slice(0, 80),
      });
    }
  }
  const blocked = findings.some((f) => f.severity === 'high');
  return {
    safe: !blocked,
    blocked,
    findings,
  };
}

/**
 * Detect existing project memory / instruction files in priority order.
 */
export function loadProjectMemory(workspaceRoot) {
  const detected = [];
  let active = null;

  for (const rel of PROJECT_MEMORY_CANDIDATES) {
    try {
      const { absPath, relPath } = resolveConfinedPath(workspaceRoot, rel, { forWrite: false });
      if (!fs.existsSync(absPath) || !fs.statSync(absPath).isFile()) continue;
      const content = fs.readFileSync(absPath, 'utf8').slice(0, 24000);
      const scan = scanInstructionPoisoning(content);
      const item = {
        path: relPath,
        bytes: Buffer.byteLength(content, 'utf8'),
        lines: content.split('\n').length,
        safe: scan.safe,
        blocked: scan.blocked,
        findings: scan.findings,
        content,
      };
      detected.push(item);
      if (!active && scan.safe) {
        active = item;
      }
    } catch {
      // Ignore protected or inaccessible paths
    }
  }

  const stack = detectWorkspaceStack(workspaceRoot);
  return {
    ok: true,
    hasMemory: detected.length > 0,
    activePath: active ? active.path : (detected[0]?.path || null),
    activeContent: active ? active.content : '',
    activeSafe: active ? true : (detected.length === 0),
    detected: detected.map(({ content: _c, ...meta }) => meta),
    files: detected,
    stack,
  };
}

/**
 * Detect tech stack, package managers, and runnable scripts from workspace files.
 */
export function detectWorkspaceStack(workspaceRoot) {
  const languages = [];
  const frameworks = [];
  const scripts = {};
  let projectName = path.basename(workspaceRoot);

  const pkgPath = path.join(workspaceRoot, 'package.json');
  if (fs.existsSync(pkgPath)) {
    try {
      const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
      if (pkg.name) projectName = String(pkg.name);
      languages.push('JavaScript / Node.js');
      const allDeps = { ...(pkg.dependencies || {}), ...(pkg.devDependencies || {}) };
      if (allDeps.typescript || fs.existsSync(path.join(workspaceRoot, 'tsconfig.json'))) {
        languages.push('TypeScript');
      }
      if (allDeps.react) frameworks.push('React');
      if (allDeps.next) frameworks.push('Next.js');
      if (allDeps.vite) frameworks.push('Vite');
      if (allDeps.express) frameworks.push('Express');
      if (allDeps.tailwindcss) frameworks.push('Tailwind CSS');
      if (pkg.scripts && typeof pkg.scripts === 'object') {
        for (const [k, v] of Object.entries(pkg.scripts)) {
          scripts[k] = String(v);
        }
      }
    } catch {
      // Malformed package.json
    }
  }

  const cargoPath = path.join(workspaceRoot, 'Cargo.toml');
  if (fs.existsSync(cargoPath)) {
    languages.push('Rust');
    try {
      const raw = fs.readFileSync(cargoPath, 'utf8');
      if (/tauri/i.test(raw)) frameworks.push('Tauri');
      if (/egui|eframe/i.test(raw)) frameworks.push('egui');
    } catch { /* ignore */ }
  }

  if (fs.existsSync(path.join(workspaceRoot, 'pyproject.toml')) || fs.existsSync(path.join(workspaceRoot, 'requirements.txt'))) {
    languages.push('Python');
  }
  if (fs.existsSync(path.join(workspaceRoot, 'go.mod'))) {
    languages.push('Go');
  }
  if (fs.existsSync(path.join(workspaceRoot, 'index.html'))) {
    if (!languages.length) languages.push('HTML / CSS / JS');
  }

  const topDirs = [];
  try {
    for (const ent of fs.readdirSync(workspaceRoot, { withFileTypes: true })) {
      if (ent.isDirectory() && !ent.name.startsWith('.') && ent.name !== 'node_modules' && ent.name !== 'target' && ent.name !== 'dist') {
        topDirs.push(ent.name);
      }
    }
  } catch { /* ignore */ }

  return {
    projectName,
    languages: languages.length ? Array.from(new Set(languages)) : ['General Workspace'],
    frameworks: Array.from(new Set(frameworks)),
    scripts,
    topDirs: topDirs.sort().slice(0, 12),
  };
}

/**
 * Deterministically generate an accurate CASTFORGE.md project memory file from the real workspace.
 */
export function generateProjectContextMarkdown(workspaceRoot) {
  const stack = detectWorkspaceStack(workspaceRoot);
  const scan = scanWorkspaceFiles(workspaceRoot, { includeContent: false, maxFiles: 250 });
  const keyFiles = scan.files
    .map((f) => f.path)
    .filter((p) => !p.includes('/') || /^(src|web-preview|app|lib|server)\/[^/]+$/.test(p))
    .slice(0, 14);

  const cmdLines = [];
  if (stack.scripts.lint) cmdLines.push(`- **Lint**: \`npm run lint\` (\`${stack.scripts.lint}\`)`);
  if (stack.scripts.test) cmdLines.push(`- **Test**: \`npm test\` (\`${stack.scripts.test}\`)`);
  if (stack.scripts.build) cmdLines.push(`- **Build**: \`npm run build\` (\`${stack.scripts.build}\`)`);
  if (stack.scripts.dev) cmdLines.push(`- **Dev Server**: \`npm run dev\` (\`${stack.scripts.dev}\`)`);
  if (stack.languages.includes('Rust')) cmdLines.push('- **Rust Verify**: `cargo check && cargo test`');
  if (stack.languages.includes('Python')) cmdLines.push('- **Python Test**: `pytest`');
  if (stack.languages.includes('Go')) cmdLines.push('- **Go Test**: `go test ./...`');
  if (!cmdLines.length) {
    cmdLines.push('- **Syntax Check**: Run Castforge Verify Gate (`POST /api/verify-workspace`) after edits.');
  }

  const md = [
    `# ${stack.projectName} — Project Memory (CASTFORGE.md)`,
    '',
    'This file is automatically loaded into Castforge agent runs (compatible with `CLAUDE.md`, `AGENTS.md`, and `.cursorrules`) so you never have to re-explain your architecture or verification rules.',
    '',
    '## Stack & Architecture',
    `- **Languages**: ${stack.languages.join(', ')}`,
    ...(stack.frameworks.length ? [`- **Frameworks**: ${stack.frameworks.join(', ')}`] : []),
    `- **Indexed Files**: ${scan.files.length} workspace files`,
    ...(stack.topDirs.length ? [`- **Top Directories**: ${stack.topDirs.map((d) => `\`${d}/\``).join(', ')}`] : []),
    ...(keyFiles.length ? [`- **Key Entry Files**: ${keyFiles.slice(0, 8).map((f) => `\`${f}\``).join(', ')}`] : []),
    '',
    '## Verification Commands',
    ...cmdLines,
    '',
    '## Engineering Standards',
    '- Prefer minimal, surgical edits over full-file rewrites.',
    '- Inspect imported dependencies and downstream callers before changing exported function signatures.',
    '- Never commit or print API keys, `.env` files, or credentials.',
    '- Always verify syntax, lint, and tests before reporting a task complete.',
    '',
  ].join('\n');

  return { markdown: md, stack, fileCount: scan.files.length };
}

/**
 * Save project memory markdown after running CF-015 prompt-injection scan & pre-edit checkpoint.
 */
export function saveProjectMemory(workspaceRoot, targetRelPath = 'CASTFORGE.md', content = '') {
  const safeName = PROJECT_MEMORY_CANDIDATES.includes(targetRelPath) ? targetRelPath : 'CASTFORGE.md';
  const scan = scanInstructionPoisoning(content);
  if (scan.blocked) {
    return {
      ok: false,
      blocked: true,
      findings: scan.findings,
      error: `Blocked saving ${safeName}: detected prompt-injection pattern (${scan.findings.map((f) => f.label).join(', ')}).`,
    };
  }
  const cp = createCheckpointSnapshot(workspaceRoot, `Project Memory: ${safeName}`);
  const saved = writeWorkspaceFileAtomic(workspaceRoot, safeName, String(content || ''));
  return {
    ok: true,
    path: saved.path,
    sha256: saved.sha256,
    checkpointId: cp.checkpoint.id,
    scan,
    memory: loadProjectMemory(workspaceRoot),
  };
}

/**
 * Build a fast, deterministic static dependency & symbol reference graph across workspace files.
 * Pure function suitable for unit testing and live agent context injection.
 */
export function buildCodeDependencyGraph(files) {
  const list = Array.isArray(files) ? files : [];
  const pathSet = new Set(list.map((f) => f.path));
  const nodes = new Map();

  for (const f of list) {
    nodes.set(f.path, {
      path: f.path,
      imports: [],
      importedBy: [],
      exports: [],
      lineCount: String(f.content || '').split('\n').length,
    });
  }

  const resolveRelImport = (fromPath, spec) => {
    const clean = String(spec || '').trim().split('?')[0].split('#')[0];
    if (!clean || /^https?:\/\//i.test(clean) || clean.startsWith('data:')) return null;
    const dir = path.posix.dirname(fromPath);
    const joined = clean.startsWith('/')
      ? clean.replace(/^\/+/, '')
      : path.posix.normalize(dir === '.' ? clean : path.posix.join(dir, clean));

    const candidates = [
      joined,
      `${joined}.js`,
      `${joined}.mjs`,
      `${joined}.ts`,
      `${joined}.tsx`,
      `${joined}.jsx`,
      `${joined}.rs`,
      `${joined}.py`,
      `${joined}.css`,
      `${joined}/index.js`,
      `${joined}/index.ts`,
      `${joined}/mod.rs`,
    ];
    for (const c of candidates) {
      if (pathSet.has(c) && c !== fromPath) return c;
    }
    return null;
  };

  for (const f of list) {
    const text = String(f.content || '');
    const node = nodes.get(f.path);
    const ext = path.posix.extname(f.path).toLowerCase();
    const seenImports = new Set();
    const seenExports = new Set();

    const addImport = (spec) => {
      const target = resolveRelImport(f.path, spec);
      if (target && !seenImports.has(target)) {
        seenImports.add(target);
        node.imports.push(target);
      }
    };

    if (['.js', '.mjs', '.cjs', '.ts', '.tsx', '.jsx'].includes(ext)) {
      for (const m of text.matchAll(/(?:import|export)\s+(?:[\s\S]*?\s+from\s+)?['"]([^'"]+)['"]/g)) {
        addImport(m[1]);
      }
      for (const m of text.matchAll(/\brequire\s*\(\s*['"]([^'"]+)['"]\s*\)/g)) {
        addImport(m[1]);
      }
      for (const m of text.matchAll(/export\s+(?:default\s+)?(?:async\s+)?(?:function|class|const|let|var|interface|type)\s+([A-Za-z_$][A-Za-z0-9_$]*)/g)) {
        if (!seenExports.has(m[1])) {
          seenExports.add(m[1]);
          node.exports.push(m[1]);
        }
      }
    } else if (['.html', '.htm'].includes(ext)) {
      for (const m of text.matchAll(/<(?:script|link)\b[^>]+(?:src|href)=['"]([^'"]+)['"]/gi)) {
        addImport(m[1]);
      }
    } else if (ext === '.css') {
      for (const m of text.matchAll(/@import\s+(?:url\()?['"]([^'"]+)['"]\)?/gi)) {
        addImport(m[1]);
      }
    } else if (ext === '.rs') {
      for (const m of text.matchAll(/^\s*(?:pub\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;/gm)) {
        addImport(`./${m[1]}.rs`);
      }
      for (const m of text.matchAll(/^\s*pub\s+(?:async\s+)?(?:fn|struct|enum|trait|type)\s+([A-Za-z_][A-Za-z0-9_]*)/gm)) {
        if (!seenExports.has(m[1])) {
          seenExports.add(m[1]);
          node.exports.push(m[1]);
        }
      }
    } else if (ext === '.py') {
      for (const m of text.matchAll(/^\s*from\s+(\.[A-Za-z0-9_.]*)\s+import\s+/gm)) {
        const modRel = m[1].replace(/^\./, './').replace(/\./g, '/');
        addImport(modRel);
      }
      for (const m of text.matchAll(/^\s*(?:async\s+)?(?:def|class)\s+([A-Za-z_][A-Za-z0-9_]*)/gm)) {
        if (!seenExports.has(m[1])) {
          seenExports.add(m[1]);
          node.exports.push(m[1]);
        }
      }
    }
  }

  for (const node of nodes.values()) {
    for (const dep of node.imports) {
      const target = nodes.get(dep);
      if (target && !target.importedBy.includes(node.path)) {
        target.importedBy.push(node.path);
      }
    }
  }

  const graph = {};
  let totalEdges = 0;
  for (const [p, node] of nodes.entries()) {
    node.imports.sort();
    node.importedBy.sort();
    node.exports = node.exports.slice(0, 24);
    node.impactScore = node.importedBy.length * 2 + node.exports.length;
    totalEdges += node.imports.length;
    graph[p] = node;
  }

  const hotspots = Object.values(graph)
    .filter((n) => n.importedBy.length > 0 || n.exports.length > 0)
    .sort((a, b) => b.impactScore - a.impactScore || a.path.localeCompare(b.path))
    .slice(0, 10)
    .map((n) => ({
      path: n.path,
      importedByCount: n.importedBy.length,
      importsCount: n.imports.length,
      exportsCount: n.exports.length,
    }));

  return {
    fileCount: list.length,
    edgeCount: totalEdges,
    hotspots,
    files: graph,
  };
}

/**
 * Inspect workspace files and return code intelligence for the whole repo or a specific file.
 */
export function getWorkspaceCodeIntel(workspaceRoot, targetPath = '') {
  invalidateWorkspaceCache(workspaceRoot);
  const scan = scanWorkspaceFiles(workspaceRoot, { includeContent: true, maxFiles: 220 });
  const graph = buildCodeDependencyGraph(scan.files);
  if (targetPath) {
    const clean = String(targetPath).replace(/^\/+/, '');
    const entry = graph.files[clean] || {
      path: clean,
      imports: [],
      importedBy: [],
      exports: [],
      impactScore: 0,
    };
    return {
      ok: true,
      target: entry,
      fileCount: graph.fileCount,
      edgeCount: graph.edgeCount,
      hotspots: graph.hotspots,
    };
  }
  return {
    ok: true,
    ...graph,
  };
}

/**
 * Discover safe, fast verification checks available in this workspace.
 */
export function detectVerificationChecks(workspaceRoot) {
  const checks = [];
  const stack = detectWorkspaceStack(workspaceRoot);

  // Always include a fast built-in JS/JSON/HTML syntax check over workspace files
  checks.push({
    id: 'builtin-syntax',
    label: 'Workspace Syntax & JSON Integrity',
    kind: 'builtin',
    command: 'builtin:syntax',
  });

  if (stack.scripts.lint) {
    checks.push({
      id: 'npm-lint',
      label: 'Project Lint (npm run lint)',
      kind: 'shell',
      command: 'npm run lint',
    });
  }

  if (stack.scripts.test && !/no test specified/i.test(stack.scripts.test)) {
    checks.push({
      id: 'npm-test',
      label: 'Automated Tests (npm test)',
      kind: 'shell',
      command: 'npm test',
    });
  }

  if (fs.existsSync(path.join(workspaceRoot, 'tsconfig.json')) && !stack.scripts.lint) {
    checks.push({
      id: 'tsc-check',
      label: 'TypeScript Type Check',
      kind: 'shell',
      command: 'npx --no-install tsc --noEmit',
    });
  }

  return checks;
}

function checkJsSyntaxSafe(workspaceRoot, relPath, content) {
  const lower = relPath.toLowerCase();
  const isCjs = lower.endsWith('.cjs');
  const looksEsm = !isCjs && /^\s*(?:import|export)\s/m.test(String(content || ''));
  const ext = isCjs ? '.cjs' : looksEsm || lower.endsWith('.mjs') ? '.mjs' : '.js';
  const tmpFile = path.join(
    os.tmpdir(),
    `castforge-verify-${process.pid}-${Date.now()}-${Math.random().toString(36).slice(2, 7)}${ext}`
  );
  try {
    fs.writeFileSync(tmpFile, String(content || ''), 'utf8');
    execFileSync(process.execPath, ['--check', tmpFile], {
      cwd: workspaceRoot,
      encoding: 'utf8',
      timeout: 4000,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    return { ok: true };
  } catch (err) {
    const stderr = String(err.stderr || err.message || 'Syntax error').trim();
    return { ok: false, error: stderr.split('\n').slice(0, 3).join(' | ') };
  } finally {
    try { fs.rmSync(tmpFile, { force: true }); } catch { /* ignore */ }
  }
}

/**
 * Run built-in syntax checks across JSON and JS/MJS files in the workspace.
 */
function runBuiltinSyntaxCheck(workspaceRoot, focusFiles = []) {
  const t0 = Date.now();
  invalidateWorkspaceCache(workspaceRoot);
  const scan = scanWorkspaceFiles(workspaceRoot, { includeContent: true, maxFiles: 180 });
  const targetList = Array.isArray(focusFiles) && focusFiles.length > 0
    ? scan.files.filter((f) => focusFiles.includes(f.path))
    : scan.files;

  const issues = [];
  let checkedCount = 0;

  for (const f of targetList) {
    const lower = f.path.toLowerCase();
    if (lower.endsWith('.json')) {
      checkedCount += 1;
      try {
        JSON.parse(f.content || '');
      } catch (err) {
        issues.push(`${f.path}: Invalid JSON — ${err.message}`);
      }
    } else if (lower.endsWith('.js') || lower.endsWith('.mjs') || lower.endsWith('.cjs')) {
      checkedCount += 1;
      const res = checkJsSyntaxSafe(workspaceRoot, f.path, f.content || '');
      if (!res.ok) {
        issues.push(`${f.path}: ${res.error}`);
      }
    } else if (lower.endsWith('.html') || lower.endsWith('.htm')) {
      checkedCount += 1;
      const html = String(f.content || '');
      if (html.trim().length > 0 && !/<html|<body|<main|<div|<section|<!doctype/i.test(html)) {
        issues.push(`${f.path}: HTML file missing root structural markup.`);
      }
    }
  }

  const durationMs = Math.max(1, Date.now() - t0);
  return {
    id: 'builtin-syntax',
    label: 'Workspace Syntax & JSON Integrity',
    command: 'builtin:syntax',
    passed: issues.length === 0,
    exitCode: issues.length === 0 ? 0 : 1,
    durationMs,
    summary: issues.length === 0
      ? `Verified ${checkedCount} JS/JSON/HTML file(s) with 0 syntax errors.`
      : `${issues.length} syntax issue(s) found across ${checkedCount} file(s).`,
    output: issues.length === 0 ? `Checked ${checkedCount} files cleanly.` : redactSecrets(issues.join('\n')),
  };
}

/**
 * Execute the full workspace verification gate and return structured, honest pass/fail telemetry.
 */
export async function runWorkspaceVerificationGate(workspaceRoot, { focusFiles = [], skipShellTests = false, timeoutMs = 20000 } = {}) {
  const startedAt = Date.now();
  const detected = detectVerificationChecks(workspaceRoot);
  const results = [];

  for (const chk of detected) {
    if (chk.kind === 'builtin') {
      results.push(runBuiltinSyntaxCheck(workspaceRoot, focusFiles));
      continue;
    }
    if (skipShellTests && chk.id === 'npm-test') {
      continue;
    }
    const t0 = Date.now();
    const execRes = await executeSandboxedCommand(workspaceRoot, chk.command, { timeoutMs });
    const durationMs = Math.max(1, Date.now() - t0);
    const combined = redactSecrets(
      [execRes.output, execRes.stdout, execRes.stderr, execRes.error].filter(Boolean).join('\n').trim()
    );
    const passed = Boolean(execRes.ok && execRes.exitCode === 0);
    results.push({
      id: chk.id,
      label: chk.label,
      command: chk.command,
      passed,
      exitCode: execRes.exitCode ?? (passed ? 0 : 1),
      durationMs,
      summary: passed
        ? `Passed in ${durationMs}ms (exit 0).`
        : `Failed (exit ${execRes.exitCode ?? 1}) in ${durationMs}ms.`,
      output: combined.slice(0, 3500),
    });
  }

  const passedCount = results.filter((r) => r.passed).length;
  const failedCount = results.length - passedCount;
  const totalDurationMs = Math.max(1, Date.now() - startedAt);
  const failedChecks = results.filter((r) => !r.passed);

  return {
    ok: true,
    allPassed: failedCount === 0,
    passedCount,
    failedCount,
    totalChecks: results.length,
    totalDurationMs,
    checks: results,
    fixPrompt: failedChecks.length > 0
      ? [
          'Fix the failing workspace verification checks below with minimal surgical edits and re-verify:',
          '',
          ...failedChecks.map((f) => `### ${f.label} (\`${f.command}\`, exit ${f.exitCode})\n\`\`\`\n${f.output.slice(0, 1200)}\n\`\`\``),
        ].join('\n')
      : '',
  };
}

/**
 * Detect circular import cycles in a static dependency graph via deterministic DFS.
 */
export function detectCircularImports(graph) {
  const filesMap = graph && graph.files ? graph.files : {};
  const visited = new Set();
  const stack = [];
  const inStack = new Set();
  const seenCycles = new Set();
  const cycles = [];

  const dfs = (nodePath) => {
    visited.add(nodePath);
    stack.push(nodePath);
    inStack.add(nodePath);

    const node = filesMap[nodePath];
    for (const dep of node?.imports || []) {
      if (!filesMap[dep]) continue;
      if (!visited.has(dep)) {
        dfs(dep);
      } else if (inStack.has(dep)) {
        const idx = stack.indexOf(dep);
        if (idx !== -1) {
          const cycle = [...stack.slice(idx), dep];
          const canonical = [...cycle.slice(0, -1)].sort().join('|');
          if (!seenCycles.has(canonical)) {
            seenCycles.add(canonical);
            cycles.push(cycle);
          }
        }
      }
    }

    stack.pop();
    inStack.delete(nodePath);
  };

  for (const p of Object.keys(filesMap).sort()) {
    if (!visited.has(p)) dfs(p);
  }
  return cycles.slice(0, 12);
}

/**
 * Compute real, verifiable workspace architecture & technical debt diagnostics (zero fake scores).
 */
export function analyzeWorkspaceHealth(workspaceRoot, { largeFileThreshold = 450 } = {}) {
  const startedAt = Date.now();
  invalidateWorkspaceCache(workspaceRoot);
  const scan = scanWorkspaceFiles(workspaceRoot, { includeContent: true, maxFiles: 250, maxFileBytes: 512 * 1024 });
  const graph = buildCodeDependencyGraph(scan.files);
  const circularDependencies = detectCircularImports(graph);
  const memory = loadProjectMemory(workspaceRoot);
  const diff = getWorkspaceGitDiffHunks(workspaceRoot);

  const largeFiles = [];
  const debtMarkers = [];
  const markerRegex = /\b(TODO|FIXME|HACK|XXX)\b[:\s-]*(.{0,90})/;

  for (const f of scan.files) {
    const lines = String(f.content || '').split('\n');
    if (lines.length >= largeFileThreshold) {
      largeFiles.push({
        path: f.path,
        lines: lines.length,
        importedByCount: graph.files[f.path]?.importedBy?.length || 0,
      });
    }
    if (!/\.test\.(?:mjs|js|ts)$/.test(f.path)) {
      for (let i = 0; i < lines.length && debtMarkers.length < 25; i++) {
        const line = lines[i];
        // Match comment-style technical debt markers so code identifiers aren't miscounted
        if (!/(?:\/\/|#|\/\*|<!--)/.test(line)) continue;
        const m = line.match(markerRegex);
        if (m) {
          debtMarkers.push({
            path: f.path,
            line: i + 1,
            tag: m[1],
            snippet: String(m[2] || '').trim().slice(0, 80) || line.trim().slice(0, 80),
          });
        }
      }
    }
  }

  largeFiles.sort((a, b) => b.lines - a.lines);

  return {
    ok: true,
    durationMs: Math.max(1, Date.now() - startedAt),
    fileCount: graph.fileCount,
    edgeCount: graph.edgeCount,
    dirtyFilesCount: diff.files.length,
    dirtyFiles: diff.files.map((d) => ({ path: d.path, added: d.added, removed: d.removed })),
    circularDependencies,
    hotspots: graph.hotspots.slice(0, 8),
    largeFiles: largeFiles.slice(0, 10),
    debtMarkers,
    memory: {
      hasMemory: memory.hasMemory,
      activePath: memory.activePath,
      activeSafe: memory.activeSafe,
    },
    stack: memory.stack,
  };
}

