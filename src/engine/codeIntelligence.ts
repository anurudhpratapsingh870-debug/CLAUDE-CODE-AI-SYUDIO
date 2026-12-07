import type {
  DependencyEdge,
  DiagnosticItem,
  DiffLine,
  ProjectFile,
  SearchHit,
  SymbolNode,
} from '../types/platform';

export function extractSymbols(filePath: string, content: string): SymbolNode[] {
  const symbols: SymbolNode[] = [];
  const lines = content.split('\n');

  const patterns: Array<{ regex: RegExp; kind: SymbolNode['kind'] }> = [
    { regex: /^(export\s+)?(async\s+)?function\s+([A-Za-z0-9_]+)/, kind: 'function' },
    { regex: /^(export\s+)?class\s+([A-Za-z0-9_]+)/, kind: 'class' },
    { regex: /^(export\s+)?interface\s+([A-Za-z0-9_]+)/, kind: 'interface' },
    { regex: /^(export\s+)?type\s+([A-Za-z0-9_]+)\s*=/, kind: 'type' },
    { regex: /^(export\s+)?const\s+([A-Za-z0-9_]+)\s*(?::|=)/, kind: 'const' },
  ];

  lines.forEach((rawLine, idx) => {
    const line = rawLine.trim();
    for (const { regex, kind } of patterns) {
      const match = line.match(regex);
      if (match) {
        const exported = Boolean(match[1]);
        const name = kind === 'function' ? match[3] : match[2];
        if (name && (exported || kind !== 'const')) {
          symbols.push({
            name,
            kind,
            filePath,
            line: idx + 1,
            exported,
          });
        }
        break;
      }
    }
  });

  return symbols;
}

function resolveImportPath(fromFile: string, specifier: string, allPaths: Set<string>): string | null {
  if (!specifier.startsWith('.')) return null;

  const fromParts = fromFile.split('/');
  fromParts.pop(); // remove filename

  for (const part of specifier.split('/')) {
    if (part === '.' || part === '') continue;
    if (part === '..') {
      fromParts.pop();
    } else {
      fromParts.push(part);
    }
  }

  const base = fromParts.join('/');
  const candidates = [
    base,
    `${base}.ts`,
    `${base}.tsx`,
    `${base}.js`,
    `${base}.css`,
    `${base}/index.ts`,
    `${base}/index.tsx`,
  ];

  for (const candidate of candidates) {
    if (allPaths.has(candidate)) return candidate;
  }
  return null;
}

export function buildDependencyGraph(files: ProjectFile[]): DependencyEdge[] {
  const allPaths = new Set(files.map((f) => f.path));
  const edges: DependencyEdge[] = [];
  const importRegex = /import\s+(?:type\s+)?[\s\S]*?from\s+['"]([^'"]+)['"]/g;

  for (const file of files) {
    importRegex.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = importRegex.exec(file.content)) !== null) {
      const specifier = match[1];
      const resolved = resolveImportPath(file.path, specifier, allPaths);
      if (resolved) {
        edges.push({
          from: file.path,
          to: resolved,
          specifier,
        });
      }
    }
  }

  return edges;
}

export function searchWorkspace(
  files: ProjectFile[],
  query: string,
  useRegex = false
): SearchHit[] {
  const trimmed = query.trim();
  if (!trimmed) return [];

  let matcher: RegExp;
  try {
    matcher = useRegex
      ? new RegExp(trimmed, 'i')
      : new RegExp(trimmed.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'i');
  } catch {
    return [];
  }

  const hits: SearchHit[] = [];

  for (const file of files) {
    const lines = file.content.split('\n');
    for (let i = 0; i < lines.length; i++) {
      const match = matcher.exec(lines[i]);
      if (match) {
        hits.push({
          filePath: file.path,
          line: i + 1,
          column: (match.index ?? 0) + 1,
          snippet: lines[i].trim(),
        });
      }
    }
  }

  return hits;
}

export function computeLineDiff(original: string, modified: string): DiffLine[] {
  const oldLines = original.split('\n');
  const newLines = modified.split('\n');

  // Longest Common Subsequence DP for clean deterministic diffs
  const m = oldLines.length;
  const n = newLines.length;
  const dp: number[][] = Array.from({ length: m + 1 }, () => Array(n + 1).fill(0));

  for (let i = m - 1; i >= 0; i--) {
    for (let j = n - 1; j >= 0; j--) {
      if (oldLines[i] === newLines[j]) {
        dp[i][j] = 1 + dp[i + 1][j + 1];
      } else {
        dp[i][j] = Math.max(dp[i + 1][j], dp[i][j + 1]);
      }
    }
  }

  const diff: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < m && j < n) {
    if (oldLines[i] === newLines[j]) {
      diff.push({
        type: 'context',
        oldLineNumber: i + 1,
        newLineNumber: j + 1,
        content: oldLines[i],
      });
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      diff.push({
        type: 'removed',
        oldLineNumber: i + 1,
        newLineNumber: null,
        content: oldLines[i],
      });
      i++;
    } else {
      diff.push({
        type: 'added',
        oldLineNumber: null,
        newLineNumber: j + 1,
        content: newLines[j],
      });
      j++;
    }
  }

  while (i < m) {
    diff.push({
      type: 'removed',
      oldLineNumber: i + 1,
      newLineNumber: null,
      content: oldLines[i],
    });
    i++;
  }

  while (j < n) {
    diff.push({
      type: 'added',
      oldLineNumber: null,
      newLineNumber: j + 1,
      content: newLines[j],
    });
    j++;
  }

  return diff;
}

export function runStaticDiagnostics(files: ProjectFile[]): DiagnosticItem[] {
  const diagnostics: DiagnosticItem[] = [];
  let counter = 1;

  for (const file of files) {
    const lines = file.content.split('\n');

    if (file.language === 'json') {
      try {
        JSON.parse(file.content);
      } catch (err) {
        diagnostics.push({
          id: `diag-${counter++}`,
          filePath: file.path,
          line: 1,
          severity: 'error',
          source: 'syntax',
          message: `Invalid JSON: ${err instanceof Error ? err.message : 'parse error'}`,
        });
      }
    }

    let braceBalance = 0;
    lines.forEach((line, idx) => {
      const lineNum = idx + 1;

      // Track brace balance outside simple comments
      if (!line.trim().startsWith('//')) {
        for (const ch of line) {
          if (ch === '{') braceBalance++;
          if (ch === '}') braceBalance--;
        }
      }

      if (/\beval\s*\(/.test(line)) {
        diagnostics.push({
          id: `diag-${counter++}`,
          filePath: file.path,
          line: lineNum,
          severity: 'error',
          source: 'security',
          message: 'Unsafe eval() invocation violates sandbox security policy.',
        });
      }

      if (/(sk_live_|AIzaSy|ghp_[A-Za-z0-9]{10,}|BEGIN RSA PRIVATE KEY)/.test(line)) {
        diagnostics.push({
          id: `diag-${counter++}`,
          filePath: file.path,
          line: lineNum,
          severity: 'error',
          source: 'security',
          message: 'Potential hardcoded credential detected. Secrets must never be committed or exposed to models.',
        });
      }

      if (/dangerouslySetInnerHTML|innerHTML\s*=/.test(line)) {
        diagnostics.push({
          id: `diag-${counter++}`,
          filePath: file.path,
          line: lineNum,
          severity: 'warning',
          source: 'security',
          message: 'Raw HTML sink detected; verify sanitization before merge.',
        });
      }

      if (/TODO\(security\)|FIXME/i.test(line)) {
        diagnostics.push({
          id: `diag-${counter++}`,
          filePath: file.path,
          line: lineNum,
          severity: 'info',
          source: 'lint',
          message: 'Unresolved engineering note flagged prior to release.',
        });
      }
    });

    if (
      (file.language === 'typescript' || file.language === 'tsx' || file.language === 'css') &&
      braceBalance !== 0
    ) {
      diagnostics.push({
        id: `diag-${counter++}`,
        filePath: file.path,
        line: lines.length,
        severity: 'error',
        source: 'syntax',
        message: `Unbalanced curly braces detected (delta: ${braceBalance > 0 ? `+${braceBalance}` : braceBalance}).`,
      });
    }
  }

  return diagnostics;
}
