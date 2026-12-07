import type { DiffHunk } from '../types/platform';

interface RawOp {
  type: 'equal' | 'remove' | 'add';
  line: string;
  oldIndex: number;
  newIndex: number;
}

function splitLines(text: string): string[] {
  if (text === '') return [];
  return text.replace(/\r\n/g, '\n').split('\n');
}

function joinLines(lines: string[], preserveTrailingNewline: boolean): string {
  if (lines.length === 0) return '';
  const joined = lines.join('\n');
  if (preserveTrailingNewline && !joined.endsWith('\n')) {
    return `${joined}\n`;
  }
  return joined;
}

/**
 * Computes line-level edit operations using LCS for files up to 2,000 lines,
 * with a clean prefix/suffix trim fallback for very large files.
 */
function computeLineOps(oldLines: string[], newLines: string[]): RawOp[] {
  let prefix = 0;
  const minLen = Math.min(oldLines.length, newLines.length);
  while (prefix < minLen && oldLines[prefix] === newLines[prefix]) {
    prefix++;
  }

  let suffix = 0;
  while (
    suffix < minLen - prefix &&
    oldLines[oldLines.length - 1 - suffix] === newLines[newLines.length - 1 - suffix]
  ) {
    suffix++;
  }

  const ops: RawOp[] = [];
  for (let i = 0; i < prefix; i++) {
    ops.push({ type: 'equal', line: oldLines[i], oldIndex: i, newIndex: i });
  }

  const midOld = oldLines.slice(prefix, oldLines.length - suffix);
  const midNew = newLines.slice(prefix, newLines.length - suffix);

  if (midOld.length * midNew.length <= 2_500_000) {
    const m = midOld.length;
    const n = midNew.length;
    const dp: Int32Array[] = Array.from({ length: m + 1 }, () => new Int32Array(n + 1));

    for (let i = m - 1; i >= 0; i--) {
      for (let j = n - 1; j >= 0; j--) {
        if (midOld[i] === midNew[j]) {
          dp[i][j] = dp[i + 1][j + 1] + 1;
        } else {
          dp[i][j] = dp[i + 1][j] >= dp[i][j + 1] ? dp[i + 1][j] : dp[i][j + 1];
        }
      }
    }

    let i = 0;
    let j = 0;
    while (i < m || j < n) {
      if (i < m && j < n && midOld[i] === midNew[j]) {
        ops.push({
          type: 'equal',
          line: midOld[i],
          oldIndex: prefix + i,
          newIndex: prefix + j,
        });
        i++;
        j++;
      } else if (i < m && (j === n || dp[i + 1][j] >= dp[i][j + 1])) {
        ops.push({
          type: 'remove',
          line: midOld[i],
          oldIndex: prefix + i,
          newIndex: prefix + j,
        });
        i++;
      } else {
        ops.push({
          type: 'add',
          line: midNew[j],
          oldIndex: prefix + i,
          newIndex: prefix + j,
        });
        j++;
      }
    }
  } else {
    for (let i = 0; i < midOld.length; i++) {
      ops.push({
        type: 'remove',
        line: midOld[i],
        oldIndex: prefix + i,
        newIndex: prefix,
      });
    }
    for (let j = 0; j < midNew.length; j++) {
      ops.push({
        type: 'add',
        line: midNew[j],
        oldIndex: prefix + midOld.length,
        newIndex: prefix + j,
      });
    }
  }

  for (let k = 0; k < suffix; k++) {
    const oi = oldLines.length - suffix + k;
    const ni = newLines.length - suffix + k;
    ops.push({ type: 'equal', line: oldLines[oi], oldIndex: oi, newIndex: ni });
  }

  return ops;
}

/**
 * Groups contiguous changed operations into independent reviewable hunks
 * (zero-indexed ranges internally, 1-indexed display headers).
 */
export function computeDiffHunks(originalContent: string, modifiedContent: string): DiffHunk[] {
  if (originalContent === modifiedContent) return [];

  const oldLines = splitLines(originalContent);
  const newLines = splitLines(modifiedContent);
  const ops = computeLineOps(oldLines, newLines);

  const hunks: DiffHunk[] = [];
  let i = 0;
  let hunkIdx = 0;

  while (i < ops.length) {
    if (ops[i].type === 'equal') {
      i++;
      continue;
    }

    const originalLines: string[] = [];
    const modifiedLines: string[] = [];
    const originalStart = ops[i].oldIndex;
    const modifiedStart = ops[i].newIndex;

    while (i < ops.length && ops[i].type !== 'equal') {
      if (ops[i].type === 'remove') {
        originalLines.push(ops[i].line);
      } else {
        modifiedLines.push(ops[i].line);
      }
      i++;
    }

    const originalCount = originalLines.length;
    const modifiedCount = modifiedLines.length;
    const displayOldStart = originalCount > 0 ? originalStart + 1 : originalStart;
    const displayNewStart = modifiedCount > 0 ? modifiedStart + 1 : modifiedStart;

    hunks.push({
      id: `hunk-${hunkIdx}-${originalStart}-${modifiedStart}`,
      index: hunkIdx,
      originalStart,
      originalCount,
      modifiedStart,
      modifiedCount,
      addedCount: modifiedCount,
      removedCount: originalCount,
      originalLines,
      modifiedLines,
      header: `@@ -${displayOldStart},${originalCount} +${displayNewStart},${modifiedCount} @@`,
    });
    hunkIdx++;
  }

  return hunks;
}

/**
 * Accepts a single hunk: merges that hunk's modified lines into the baseline `originalContent`,
 * leaving all other unreviewed hunks cleanly visible in the diff.
 */
export function acceptDiffHunk(
  originalContent: string,
  modifiedContent: string,
  hunkId: string
): { originalContent: string; modifiedContent: string } {
  const hunks = computeDiffHunks(originalContent, modifiedContent);
  const target = hunks.find((h) => h.id === hunkId);
  if (!target) {
    return { originalContent, modifiedContent };
  }

  const oldLines = splitLines(originalContent);
  const nextOriginal = [
    ...oldLines.slice(0, target.originalStart),
    ...target.modifiedLines,
    ...oldLines.slice(target.originalStart + target.originalCount),
  ];

  const preserveNewline = modifiedContent.endsWith('\n') || originalContent.endsWith('\n');
  const nextOriginalText =
    nextOriginal.join('\n') === splitLines(modifiedContent).join('\n')
      ? modifiedContent
      : joinLines(nextOriginal, preserveNewline && !nextOriginal[nextOriginal.length - 1]?.endsWith('\n'));

  return {
    originalContent: nextOriginalText,
    modifiedContent,
  };
}

/**
 * Rejects a single hunk: reverts only that hunk's lines inside `modifiedContent`
 * back to `originalLines` without touching any other hunks.
 */
export function rejectDiffHunk(
  originalContent: string,
  modifiedContent: string,
  hunkId: string
): { originalContent: string; modifiedContent: string } {
  const hunks = computeDiffHunks(originalContent, modifiedContent);
  const target = hunks.find((h) => h.id === hunkId);
  if (!target) {
    return { originalContent, modifiedContent };
  }

  const newLines = splitLines(modifiedContent);
  const nextModified = [
    ...newLines.slice(0, target.modifiedStart),
    ...target.originalLines,
    ...newLines.slice(target.modifiedStart + target.modifiedCount),
  ];

  const preserveNewline = originalContent.endsWith('\n') || modifiedContent.endsWith('\n');
  const nextModifiedText =
    nextModified.join('\n') === splitLines(originalContent).join('\n')
      ? originalContent
      : joinLines(nextModified, preserveNewline && !nextModified[nextModified.length - 1]?.endsWith('\n'));

  return {
    originalContent,
    modifiedContent: nextModifiedText,
  };
}
