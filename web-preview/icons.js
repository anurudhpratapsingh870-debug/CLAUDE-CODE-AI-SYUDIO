// Semantic multi-color SVG icon library shared across every page of Castforge Studio

export function fileIconSvg(filePath) {
  const lower = String(filePath || '').toLowerCase();
  let color = 'var(--teal)';
  if (lower.endsWith('.rs')) color = '#EA580C';
  else if (lower.endsWith('.ts')) color = '#2563EB';
  else if (lower.endsWith('.tsx') || lower.endsWith('.jsx')) color = 'var(--teal)';
  else if (lower.endsWith('.html')) color = '#E11D48';
  else if (lower.endsWith('.css')) color = '#7C3AED';
  else if (lower.endsWith('.json') || lower.endsWith('.toml')) color = '#D97706';
  else if (lower.endsWith('.md')) color = '#64748B';

  return `<svg class="file-semantic-icon" style="color:${color}" width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M4 2.5h5.2L12.5 5.8v7.7a1 1 0 0 1-1 1h-7.5a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1z" fill="currentColor" fill-opacity="0.12"/>
    <polyline points="9 2.5 9 6 12.5 6"/>
  </svg>`;
}

export function cubeIconSvg(top, left, right, size = 14) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" aria-hidden="true">
    <polygon points="8,1.4 13.8,4.7 8,8 2.2,4.7" fill="${top}"/>
    <polygon points="2.2,4.7 8,8 8,14.6 2.2,11.3" fill="${left}"/>
    <polygon points="13.8,4.7 8,8 8,14.6 13.8,11.3" fill="${right}"/>
  </svg>`;
}

export const STUDIO_SVGS = {
  folder: `<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h2.7l1.3 1.5h5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5v-7z"/></svg>`,
  cloud: `<svg class="cloud-glyph" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.5 12h7a2.5 2.5 0 0 0 .4-4.96A3.8 3.8 0 0 0 4.6 5.9 2.7 2.7 0 0 0 4.5 12z"/></svg>`,
  branch: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="5" cy="4" r="1.5"/><circle cx="5" cy="12" r="1.5"/><circle cx="11" cy="6.5" r="1.5"/><line x1="5" y1="5.5" x2="5" y2="10.5"/><path d="M5 9.5c0-2 6-1 6-3"/></svg>`,
  search: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="7.25" cy="7.25" r="4.5"/><line x1="10.6" y1="10.6" x2="13.5" y2="13.5"/></svg>`,
  shield: `<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2L3 4.2v3.7c0 3 2.1 5.4 5 6.1 2.9-.7 5-3.1 5-6.1V4.2L8 2z" fill="currentColor" fill-opacity="0.1"/></svg>`,
  plug: `<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 2.5v3M10 2.5v3M4 5.5h8v2a4 4 0 0 1-8 0v-2zM8 11.5v2.5"/></svg>`,
  sliders: `<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="2.5" y1="4.5" x2="13.5" y2="4.5"/><circle cx="5.5" cy="4.5" r="1.5" fill="var(--surface-bg)"/><line x1="2.5" y1="11.5" x2="13.5" y2="11.5"/><circle cx="10.5" cy="11.5" r="1.5" fill="var(--surface-bg)"/></svg>`,
  checkCircle: `<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="8" cy="8" r="5.8" fill="currentColor" fill-opacity="0.1"/><polyline points="5.5 8.1 7.2 9.8 10.6 6.3"/></svg>`,
  terminal: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="3.5 5 6.8 8 3.5 11"/><line x1="8.2" y1="11" x2="12.5" y2="11"/></svg>`,
  spark: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2l1.3 4.5 4.5 1.3-4.5 1.3L8 13.8l-1.3-4.5-4.5-1.3 4.5-1.3L8 2.2z" fill="currentColor" fill-opacity="0.12"/></svg>`,
};
