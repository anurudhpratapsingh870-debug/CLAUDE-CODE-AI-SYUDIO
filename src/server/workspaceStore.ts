import fs from 'fs';
import path from 'path';
import { execFile } from 'child_process';
import { promisify } from 'util';
import type { CheckpointRecord, ProjectFile, ProjectWorkspace } from '../types/platform';

const execFileAsync = promisify(execFile);

export const DATA_ROOT = path.resolve(process.cwd(), '.castforge-data');
export const WORKSPACES_ROOT = path.resolve(DATA_ROOT, 'workspaces');
export const STATE_FILE = path.resolve(DATA_ROOT, 'state.json');

export interface PersistedPlatformState {
  version: number;
  updatedAt: string;
  activeProjectId: string;
  projects: ProjectWorkspace[];
}

export function ensureDataRoots(): void {
  fs.mkdirSync(DATA_ROOT, { recursive: true });
  fs.mkdirSync(WORKSPACES_ROOT, { recursive: true });
}

export function resolveWorkspaceDir(slug: string): string {
  ensureDataRoots();
  const safeSlug =
    String(slug || 'default')
      .toLowerCase()
      .replace(/[^a-z0-9-_]/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 64) || 'default';
  const dir = path.resolve(WORKSPACES_ROOT, safeSlug);
  if (!dir.startsWith(WORKSPACES_ROOT + path.sep)) {
    throw new Error('Invalid workspace identifier.');
  }
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

export function resolveSafeFilePath(workspaceDir: string, relativeFilePath: string): string {
  const cleaned = String(relativeFilePath || '')
    .replace(/\\/g, '/')
    .replace(/^\/+/, '');
  if (!cleaned || cleaned.includes('\0')) {
    throw new Error('Invalid file path.');
  }
  const resolved = path.resolve(workspaceDir, cleaned);
  if (!resolved.startsWith(workspaceDir + path.sep)) {
    throw new Error(`Path traversal blocked: ${relativeFilePath}`);
  }
  return resolved;
}

export function syncFilesToDisk(
  workspaceDir: string,
  files: Array<{ path?: string; content?: string }>
): string[] {
  const written: string[] = [];
  for (const file of files) {
    if (!file.path || typeof file.content !== 'string') continue;
    const targetPath = resolveSafeFilePath(workspaceDir, file.path);
    fs.mkdirSync(path.dirname(targetPath), { recursive: true });
    fs.writeFileSync(targetPath, file.content, 'utf8');
    written.push(file.path);
  }
  return written;
}

export function readFilesFromDisk(
  workspaceDir: string,
  trackedPaths: string[]
): Array<{ path: string; content: string }> {
  const results: Array<{ path: string; content: string }> = [];
  for (const rel of trackedPaths) {
    try {
      const targetPath = resolveSafeFilePath(workspaceDir, rel);
      if (fs.existsSync(targetPath) && fs.statSync(targetPath).isFile()) {
        results.push({
          path: rel,
          content: fs.readFileSync(targetPath, 'utf8'),
        });
      }
    } catch {
      // Skip invalid or deleted files
    }
  }
  return results;
}

export function loadPersistedState(): PersistedPlatformState | null {
  ensureDataRoots();
  if (!fs.existsSync(STATE_FILE)) return null;
  try {
    const raw = fs.readFileSync(STATE_FILE, 'utf8');
    const parsed = JSON.parse(raw) as PersistedPlatformState;
    if (parsed && Array.isArray(parsed.projects) && parsed.projects.length > 0) {
      return parsed;
    }
    return null;
  } catch {
    return null;
  }
}

export function savePersistedState(state: PersistedPlatformState): void {
  ensureDataRoots();
  const payload: PersistedPlatformState = {
    version: 2,
    updatedAt: new Date().toISOString(),
    activeProjectId: state.activeProjectId,
    projects: state.projects,
  };
  const tmpFile = `${STATE_FILE}.${process.pid}.${Date.now()}.tmp`;
  fs.writeFileSync(tmpFile, JSON.stringify(payload, null, 2), 'utf8');
  fs.renameSync(tmpFile, STATE_FILE);

  // Materialize active project files cleanly onto disk
  const active =
    state.projects.find((p) => p.id === state.activeProjectId) ?? state.projects[0];
  if (active) {
    try {
      const dir = resolveWorkspaceDir(active.slug);
      syncFilesToDisk(dir, active.files);
    } catch {
      // Ignore individual sync error
    }
  }
}

export function createCheckpointSnapshot(
  project: ProjectWorkspace,
  label: string,
  trigger: CheckpointRecord['trigger']
): CheckpointRecord {
  const changedFiles = project.files
    .filter((f) => f.content !== f.originalContent)
    .map((f) => f.path);
  return {
    id: `chk-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    label,
    trigger,
    createdAt: new Date().toLocaleTimeString('en-US', { hour12: false }),
    changedFiles,
    files: project.files.map((f) => ({
      path: f.path,
      language: f.language,
      content: f.content,
      originalContent: f.originalContent,
    })),
  };
}

export function isPrivateOrLoopbackHost(hostname: string): boolean {
  const lower = hostname.toLowerCase().replace(/^\[|\]$/g, '');
  if (
    lower === 'localhost' ||
    lower === '127.0.0.1' ||
    lower === '0.0.0.0' ||
    lower === '::1' ||
    lower === '169.254.169.254' ||
    lower.endsWith('.internal') ||
    lower.endsWith('.local')
  ) {
    return true;
  }
  if (/^10\./.test(lower) || /^192\.168\./.test(lower)) return true;
  if (/^172\.(1[6-9]|2[0-9]|3[0-1])\./.test(lower)) return true;
  if (/^fc00:|^fd[0-9a-f]{2}:|^fe80:/i.test(lower)) return true;
  return false;
}

export function validatePublicGitRepoUrl(rawUrl: string): string {
  const trimmed = rawUrl.trim();
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    throw new Error('Enter a valid public https:// Git repository URL.');
  }
  if (parsed.protocol !== 'https:') {
    throw new Error('Only public https:// repository URLs are permitted.');
  }
  if (parsed.username || parsed.password) {
    throw new Error('Embedded credentials in Git URLs are not permitted.');
  }
  if (isPrivateOrLoopbackHost(parsed.hostname)) {
    throw new Error('Private, loopback, or internal network repository hosts are blocked.');
  }
  if (!/^\/[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+(\.git)?\/?$/.test(parsed.pathname)) {
    throw new Error('Use a standard repository path such as https://github.com/owner/repo');
  }
  return parsed.toString();
}

function inferProjectLanguage(filePath: string): ProjectFile['language'] {
  const lower = filePath.toLowerCase();
  if (lower.endsWith('.tsx') || lower.endsWith('.jsx')) return 'tsx';
  if (lower.endsWith('.css') || lower.endsWith('.scss')) return 'css';
  if (lower.endsWith('.json')) return 'json';
  if (lower.endsWith('.html') || lower.endsWith('.htm')) return 'html';
  if (lower.endsWith('.md')) return 'markdown';
  return 'typescript';
}

const SKIP_DIRS = new Set([
  '.git',
  'node_modules',
  'dist',
  'build',
  'target',
  '.next',
  'vendor',
  'coverage',
]);
const ALLOWED_EXTS = new Set([
  '.ts',
  '.tsx',
  '.js',
  '.jsx',
  '.mjs',
  '.cjs',
  '.json',
  '.html',
  '.css',
  '.md',
  '.rs',
  '.toml',
  '.yml',
  '.yaml',
  '.py',
]);

function walkImportedFiles(rootDir: string, maxFiles = 60, maxFileBytes = 120_000): ProjectFile[] {
  const collected: ProjectFile[] = [];

  function visit(currentDir: string) {
    if (collected.length >= maxFiles) return;
    const entries = fs.readdirSync(currentDir, { withFileTypes: true });
    for (const entry of entries) {
      if (collected.length >= maxFiles) break;
      const name = entry.name;
      if (SKIP_DIRS.has(name)) continue;
      if (name === '.env' || name.startsWith('.env.') || name.endsWith('.pem') || name.endsWith('.key')) {
        continue;
      }
      const full = path.join(currentDir, name);
      if (entry.isSymbolicLink()) continue;
      if (entry.isDirectory()) {
        visit(full);
      } else if (entry.isFile()) {
        const ext = path.extname(name).toLowerCase();
        if (!ALLOWED_EXTS.has(ext)) continue;
        const stat = fs.statSync(full);
        if (stat.size > maxFileBytes) continue;
        const rel = path.relative(rootDir, full).replace(/\\/g, '/');
        try {
          const content = fs.readFileSync(full, 'utf8');
          if (content.includes('\0')) continue;
          collected.push({
            path: rel,
            language: inferProjectLanguage(rel),
            content,
            originalContent: content,
          });
        } catch {
          // Skip unreadable files
        }
      }
    }
  }

  visit(rootDir);
  collected.sort((a, b) => a.path.localeCompare(b.path));
  return collected;
}

export async function importPublicGitRepository(rawUrl: string): Promise<ProjectWorkspace> {
  const validUrl = validatePublicGitRepoUrl(rawUrl);
  const parsed = new URL(validUrl);
  const segments = parsed.pathname.replace(/\/+$/, '').split('/').filter(Boolean);
  const owner = segments[0] || 'repo';
  const rawRepoName = (segments[1] || 'imported').replace(/\.git$/i, '');
  const slug = `${rawRepoName}-${Date.now().toString(36)}`
    .toLowerCase()
    .replace(/[^a-z0-9-_]/g, '-')
    .slice(0, 56);

  const targetDir = resolveWorkspaceDir(slug);
  // Ensure clean directory before clone
  fs.rmSync(targetDir, { recursive: true, force: true });

  await execFileAsync(
    'git',
    ['clone', '--depth', '1', '--single-branch', validUrl, targetDir],
    {
      timeout: 25_000,
      env: {
        PATH: process.env.PATH,
        GIT_TERMINAL_PROMPT: '0',
      },
    }
  );

  let defaultBranch = 'main';
  try {
    const { stdout } = await execFileAsync('git', ['rev-parse', '--abbrev-ref', 'HEAD'], {
      cwd: targetDir,
      timeout: 4000,
    });
    if (stdout.trim()) defaultBranch = stdout.trim();
  } catch {
    // Keep main
  }

  const files = walkImportedFiles(targetDir);
  if (files.length === 0) {
    throw new Error('Cloned repository contained no readable text source files within size limits.');
  }

  const detectedStack: string[] = [];
  if (files.some((f) => f.path.endsWith('.ts') || f.path.endsWith('.tsx'))) detectedStack.push('TypeScript');
  if (files.some((f) => f.path.endsWith('.rs') || f.path.endsWith('Cargo.toml'))) detectedStack.push('Rust');
  if (files.some((f) => f.path.endsWith('.py'))) detectedStack.push('Python');
  if (files.some((f) => f.path === 'package.json')) detectedStack.push('Node.js');
  if (detectedStack.length === 0) detectedStack.push('Git Repository');

  const workspace: ProjectWorkspace = {
    id: `proj-git-${Date.now()}`,
    name: `${owner}/${rawRepoName}`,
    slug,
    description: `Imported real Git repository from ${validUrl} (${files.length} indexed source files).`,
    stack: detectedStack,
    targetEnvironment: 'cloud',
    defaultBranch,
    lastUpdated: 'Just imported',
    sourceUrl: validUrl,
    files,
    worktrees: [],
    tasks: [],
    approvals: [],
    checkpoints: [],
  };

  workspace.checkpoints = [createCheckpointSnapshot(workspace, 'Initial Git Clone Baseline', 'import')];
  return workspace;
}
