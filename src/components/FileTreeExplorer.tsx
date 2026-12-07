import { useMemo, useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  FileCode2,
  FileJson,
  FileText,
  Folder,
  FolderOpen,
  Plus,
  Trash2,
} from 'lucide-react';
import type { ProjectFile } from '../types/platform';

interface TreeFolder {
  kind: 'folder';
  name: string;
  fullPath: string;
  children: TreeNode[];
}

interface TreeFile {
  kind: 'file';
  name: string;
  file: ProjectFile;
}

type TreeNode = TreeFolder | TreeFile;

function buildFileTree(files: ProjectFile[]): TreeNode[] {
  const root: TreeFolder = { kind: 'folder', name: '', fullPath: '', children: [] };

  for (const file of files) {
    const parts = file.path.split('/');
    let current = root;

    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      const isLast = i === parts.length - 1;
      if (isLast) {
        current.children.push({ kind: 'file', name: part, file });
      } else {
        const folderPath = parts.slice(0, i + 1).join('/');
        let folder = current.children.find(
          (c): c is TreeFolder => c.kind === 'folder' && c.name === part
        );
        if (!folder) {
          folder = { kind: 'folder', name: part, fullPath: folderPath, children: [] };
          current.children.push(folder);
        }
        current = folder;
      }
    }
  }

  const sortNodes = (nodes: TreeNode[]): TreeNode[] =>
    [...nodes]
      .sort((a, b) => {
        if (a.kind !== b.kind) return a.kind === 'folder' ? -1 : 1;
        return a.name.localeCompare(b.name);
      })
      .map((node) =>
        node.kind === 'folder' ? { ...node, children: sortNodes(node.children) } : node
      );

  return sortNodes(root.children);
}

function FileTypeIcon({ language }: { language: ProjectFile['language'] }) {
  if (language === 'json') {
    return <FileJson className="w-3.5 h-3.5 text-[#F59E0B] shrink-0" aria-hidden="true" />;
  }
  if (language === 'html') {
    return <FileCode2 className="w-3.5 h-3.5 text-[#F97316] shrink-0" aria-hidden="true" />;
  }
  if (language === 'css') {
    return <FileCode2 className="w-3.5 h-3.5 text-[#38BDF8] shrink-0" aria-hidden="true" />;
  }
  if (language === 'markdown') {
    return <FileText className="w-3.5 h-3.5 text-[#94A3B8] shrink-0" aria-hidden="true" />;
  }
  return <FileCode2 className="w-3.5 h-3.5 text-[#60A5FA] shrink-0" aria-hidden="true" />;
}

interface FileTreeExplorerProps {
  projectName: string;
  files: ProjectFile[];
  activeFilePath: string;
  onOpenFile: (path: string) => void;
  onCreateFile: (path: string) => void;
  onDeleteFile: (path: string) => void;
}

export function FileTreeExplorer({
  projectName,
  files,
  activeFilePath,
  onOpenFile,
  onCreateFile,
  onDeleteFile,
}: FileTreeExplorerProps) {
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const [creating, setCreating] = useState(false);
  const [newPath, setNewPath] = useState('');
  const [err, setErr] = useState('');

  const tree = useMemo(() => buildFileTree(files), [files]);

  const toggleFolder = (fullPath: string) => {
    setCollapsed((prev) => ({ ...prev, [fullPath]: !prev[fullPath] }));
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const cleaned = newPath.trim().replace(/^\/+/, '');
    if (!cleaned || !cleaned.includes('.')) {
      setErr('Include an extension (e.g. src/analytics.ts)');
      return;
    }
    if (files.some((f) => f.path === cleaned)) {
      setErr('File already exists');
      return;
    }
    setErr('');
    onCreateFile(cleaned);
    setNewPath('');
    setCreating(false);
  };

  const renderNodes = (nodes: TreeNode[], depth = 0) =>
    nodes.map((node) => {
      if (node.kind === 'folder') {
        const isCollapsed = Boolean(collapsed[node.fullPath]);
        return (
          <div key={node.fullPath}>
            <button
              type="button"
              onClick={() => toggleFolder(node.fullPath)}
              style={{ paddingLeft: `${8 + depth * 12}px` }}
              className="w-full py-1 pr-2 flex items-center gap-1.5 text-[12.5px] text-[#C8CFD9] hover:bg-[#171C26] rounded-sm transition-colors text-left"
            >
              {isCollapsed ? (
                <ChevronRight className="w-3.5 h-3.5 text-[#6B7485] shrink-0" aria-hidden="true" />
              ) : (
                <ChevronDown className="w-3.5 h-3.5 text-[#6B7485] shrink-0" aria-hidden="true" />
              )}
              {isCollapsed ? (
                <Folder className="w-3.5 h-3.5 text-[#8C95A6] shrink-0" aria-hidden="true" />
              ) : (
                <FolderOpen className="w-3.5 h-3.5 text-[#60A5FA] shrink-0" aria-hidden="true" />
              )}
              <span className="truncate font-medium">{node.name}</span>
            </button>
            {!isCollapsed && <div>{renderNodes(node.children, depth + 1)}</div>}
          </div>
        );
      }

      const file = node.file;
      const isSelected = activeFilePath === file.path;
      const isModified = file.content !== file.originalContent;

      return (
        <div
          key={file.path}
          className={`group flex items-center justify-between gap-1 rounded-sm ${
            isSelected ? 'bg-[#1D2535] text-white' : 'text-[#C8CFD9] hover:bg-[#171C26]'
          }`}
        >
          <button
            type="button"
            onClick={() => onOpenFile(file.path)}
            style={{ paddingLeft: `${22 + depth * 12}px` }}
            className="flex-1 min-w-0 py-1 pr-1 flex items-center justify-between gap-2 text-left text-[12.5px]"
          >
            <span className="flex items-center gap-1.5 min-w-0">
              <FileTypeIcon language={file.language} />
              <span className="truncate font-mono text-[12px]">{node.name}</span>
            </span>
            <span className="flex items-center gap-1.5 shrink-0">
              {file.ownerAgentId && (
                <span
                  className="text-[10px] font-mono text-[#6B7485] truncate max-w-[64px]"
                  title={`Owned by ${file.ownerAgentId}`}
                >
                  {file.ownerAgentId.replace('Coding ', '').replace(' Agent', '')}
                </span>
              )}
              {isModified && (
                <span className="text-[11px] font-mono font-semibold text-[#F59E0B]" title="Modified">
                  M
                </span>
              )}
            </span>
          </button>
          {files.length > 1 && (
            <button
              type="button"
              aria-label={`Delete ${file.path}`}
              onClick={() => onDeleteFile(file.path)}
              className="opacity-0 group-hover:opacity-100 focus:opacity-100 p-1 mr-1 text-[#6B7485] hover:text-[#EF4444] transition-opacity"
            >
              <Trash2 className="w-3 h-3" aria-hidden="true" />
            </button>
          )}
        </div>
      );
    });

  return (
    <div className="flex flex-col h-full">
      <div className="px-3 py-2 border-b border-[#1E2430] flex items-center justify-between gap-2">
        <span className="text-[11px] font-semibold tracking-wider text-[#8C95A6] truncate uppercase">
          {projectName}
        </span>
        <button
          type="button"
          aria-label="New file"
          onClick={() => setCreating((v) => !v)}
          className="p-1 text-[#8C95A6] hover:text-white hover:bg-[#1B202B] rounded transition-colors"
        >
          <Plus className="w-3.5 h-3.5" aria-hidden="true" />
        </button>
      </div>

      {creating && (
        <form onSubmit={handleSubmit} className="p-2.5 border-b border-[#1E2430] bg-[#0B0E14] space-y-1.5">
          <input
            type="text"
            aria-label="New file path"
            value={newPath}
            onChange={(e) => setNewPath(e.target.value)}
            placeholder="src/coupons.ts"
            className="w-full px-2 py-1 text-[12px] font-mono bg-[#11151E] border border-[#2A3242] rounded text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
          />
          {err && <p className="text-[11px] text-[#EF4444]">{err}</p>}
          <div className="flex justify-end gap-1.5">
            <button
              type="button"
              onClick={() => {
                setCreating(false);
                setErr('');
              }}
              className="px-2 py-0.5 text-[11px] text-[#8C95A6] hover:text-white"
            >
              Cancel
            </button>
            <button
              type="submit"
              className="px-2 py-0.5 text-[11px] font-medium text-white bg-[#3B82F6] rounded"
            >
              Create
            </button>
          </div>
        </form>
      )}

      <div className="flex-1 overflow-y-auto py-1.5 px-1">{renderNodes(tree)}</div>
    </div>
  );
}
