import type {
  AuditEvent,
  MemoryEntry,
  ProjectWorkspace,
  SandboxConfig,
  SecurityPolicyRule,
} from '../types/platform';

export const DEFAULT_SECURITY_POLICIES: SecurityPolicyRule[] = [
  {
    operation: 'read_files',
    label: 'Read project files',
    description: 'Inspect source code, manifests, and directory structure inside the mounted workspace.',
    action: 'allow',
  },
  {
    operation: 'edit_files',
    label: 'Edit project files',
    description: 'Modify source files exclusively within assigned Git worktree ownership boundaries.',
    action: 'allow_workspace',
  },
  {
    operation: 'run_tests',
    label: 'Run project tests',
    description: 'Execute unit, integration, and isolated Playwright end-to-end test suites.',
    action: 'allow',
  },
  {
    operation: 'install_packages',
    label: 'Install packages',
    description: 'Add third-party dependencies to package manifests and lockfiles.',
    action: 'policy_controlled',
  },
  {
    operation: 'external_network',
    label: 'Access external websites',
    description: 'Outbound HTTP requests from inside the execution container.',
    action: 'restricted',
  },
  {
    operation: 'delete_directories',
    label: 'Delete major project directories',
    description: 'Recursive removal of source folders, migrations, or repository assets.',
    action: 'ask',
  },
  {
    operation: 'access_credentials',
    label: 'Access credentials',
    description: 'Environment secrets, tokens, and signing keys remain strictly isolated from models.',
    action: 'never_expose',
    locked: true,
  },
  {
    operation: 'deploy_production',
    label: 'Deploy production',
    description: 'Promote verified artifacts to staging or production cloud infrastructure.',
    action: 'explicit_approval',
  },
  {
    operation: 'destructive_commands',
    label: 'Execute destructive commands',
    description: 'Shell operations that overwrite history, drop tables, or purge state.',
    action: 'ask',
  },
];

export const DEFAULT_SANDBOX_CONFIG: SandboxConfig = {
  runtime: 'cloud_microvm',
  cpuCores: 4,
  memoryGb: 8,
  diskGb: 20,
  networkAccess: 'restricted',
  playwrightIsolatedContexts: true,
  hostFilesystemMount: 'workspace_only',
  snapshotOnTaskStart: true,
};

export const DEFAULT_MEMORY_ENTRIES: MemoryEntry[] = [
  {
    id: 'mem-s1',
    tier: 'session',
    title: 'Active task objective: Checkout coupon & inventory verification',
    category: 'Task Context',
    content:
      'Isolate pricing engine updates in wt/pricing-engine and inventory guards in wt/inventory-guard before running Playwright verification.',
    version: 3,
    updatedAt: 'Today, 09:42',
  },
  {
    id: 'mem-s2',
    tier: 'session',
    title: 'Prior tool call summary: AST index complete',
    category: 'Reasoning Summary',
    content:
      'Indexed 6 source modules and 12 exported symbols across Aurora Commerce. Zero circular imports detected.',
    version: 1,
    updatedAt: 'Today, 09:38',
  },
  {
    id: 'mem-p1',
    tier: 'project',
    title: 'File ownership invariant for parallel coding agents',
    category: 'Architecture Decision',
    content:
      'Pricing modules (src/pricing.ts) and Inventory modules (src/inventory.ts) must never share a write lock during parallel execution.',
    version: 4,
    updatedAt: 'Dec 04, 2026',
  },
  {
    id: 'mem-p2',
    tier: 'project',
    title: 'Currency calculations use integer cents',
    category: 'Convention',
    content:
      'All monetary amounts must be computed in integer cents and rounded at presentation boundaries to prevent floating-point drift.',
    version: 2,
    updatedAt: 'Dec 02, 2026',
  },
  {
    id: 'mem-p3',
    tier: 'project',
    title: 'Isolated Playwright browser contexts',
    category: 'QA Standard',
    content:
      'Every end-to-end checkout test runs in a fresh browser context so session cookies and cart storage never leak between assertions.',
    version: 1,
    updatedAt: 'Nov 29, 2026',
  },
  {
    id: 'mem-u1',
    tier: 'user',
    title: 'Preferred model allocation strategy',
    category: 'Model Preference',
    content:
      'Route long-context repository analysis to Gemini 4 Hydrogen and use an independent cross-provider model for code review.',
    version: 2,
    updatedAt: 'Dec 05, 2026',
  },
  {
    id: 'mem-u2',
    tier: 'user',
    title: 'Require explicit approval before package installs',
    category: 'Approval Policy',
    content:
      'Always pause agent worktrees when adding external npm dependencies or merging branches into main.',
    version: 1,
    updatedAt: 'Dec 01, 2026',
  },
];

export const DEFAULT_AUDIT_EVENTS: AuditEvent[] = [
  {
    id: 'aud-1',
    timestamp: '09:38:12',
    actor: 'Research Agent',
    action: 'INDEX_REPOSITORY',
    target: 'aurora-commerce',
    outcome: 'completed',
    details: 'Parsed 6 files and constructed import dependency graph.',
  },
  {
    id: 'aud-2',
    timestamp: '09:39:04',
    actor: 'Architect Agent',
    action: 'ASSIGN_WORKTREES',
    target: 'wt/pricing-engine, wt/inventory-guard',
    outcome: 'allowed',
    details: 'Partitioned file ownership with zero overlapping write locks.',
  },
  {
    id: 'aud-3',
    timestamp: '09:41:27',
    actor: 'Security Policy Engine',
    action: 'GATE_OPERATION',
    target: 'npm install zod',
    outcome: 'blocked',
    details: 'Paused Coding Agent A pending human approval for package installation.',
  },
];

const AURORA_PRICING_TS = `export interface CartLineItem {
  sku: string;
  name: string;
  unitPriceCents: number;
  quantity: number;
}

export interface CouponRule {
  code: string;
  percentOff: number;
  maxDiscountCents: number;
}

export interface OrderSummary {
  subtotalCents: number;
  discountCents: number;
  taxCents: number;
  totalCents: number;
  appliedCoupon: string | null;
}

const ACTIVE_COUPONS: Record<string, CouponRule> = {
  LAUNCH15: { code: 'LAUNCH15', percentOff: 15, maxDiscountCents: 7500 },
  TEAM25: { code: 'TEAM25', percentOff: 25, maxDiscountCents: 15000 },
};

export function calculateOrderTotal(
  items: CartLineItem[],
  taxRate = 0.0825,
  couponCode?: string
): OrderSummary {
  const subtotalCents = items.reduce(
    (sum, item) => sum + Math.max(0, item.unitPriceCents) * Math.max(0, item.quantity),
    0
  );

  let discountCents = 0;
  let appliedCoupon: string | null = null;

  if (couponCode) {
    const rule = ACTIVE_COUPONS[couponCode.trim().toUpperCase()];
    if (rule) {
      const rawDiscount = Math.round((subtotalCents * rule.percentOff) / 100);
      discountCents = Math.min(rawDiscount, rule.maxDiscountCents, subtotalCents);
      appliedCoupon = rule.code;
    }
  }

  const taxableCents = Math.max(0, subtotalCents - discountCents);
  const taxCents = Math.round(taxableCents * taxRate);
  const totalCents = Math.max(0, taxableCents + taxCents);

  return {
    subtotalCents,
    discountCents,
    taxCents,
    totalCents,
    appliedCoupon,
  };
}
`;

const AURORA_PRICING_ORIGINAL = AURORA_PRICING_TS.replace(
  "  TEAM25: { code: 'TEAM25', percentOff: 25, maxDiscountCents: 15000 },\n",
  ''
);

const AURORA_INVENTORY_TS = `export interface InventoryRecord {
  sku: string;
  warehouse: string;
  stock: number;
  reserved: number;
}

export interface ReservationResult {
  ok: boolean;
  sku: string;
  remaining: number;
  reason?: string;
}

export function reserveStock(
  record: InventoryRecord,
  quantity: number
): ReservationResult {
  if (quantity <= 0) {
    return {
      ok: false,
      sku: record.sku,
      remaining: record.stock - record.reserved,
      reason: 'Reservation quantity must be greater than zero.',
    };
  }

  const available = record.stock - record.reserved;
  if (available < quantity) {
    return {
      ok: false,
      sku: record.sku,
      remaining: available,
      reason: \`Insufficient inventory: requested \${quantity}, available \${available}.\`,
    };
  }

  return {
    ok: true,
    sku: record.sku,
    remaining: available - quantity,
  };
}
`;

const AURORA_CHECKOUT_TSX = `import { calculateOrderTotal, type CartLineItem } from './pricing';
import { reserveStock, type InventoryRecord } from './inventory';

export interface CheckoutPayload {
  items: CartLineItem[];
  inventory: InventoryRecord[];
  couponCode?: string;
}

export function executeCheckout(payload: CheckoutPayload) {
  for (const item of payload.items) {
    const stockRecord = payload.inventory.find((r) => r.sku === item.sku);
    if (!stockRecord) {
      return { status: 'error' as const, message: \`Unknown SKU: \${item.sku}\` };
    }
    const reservation = reserveStock(stockRecord, item.quantity);
    if (!reservation.ok) {
      return { status: 'error' as const, message: reservation.reason ?? 'Out of stock' };
    }
  }

  const summary = calculateOrderTotal(payload.items, 0.0825, payload.couponCode);
  return {
    status: 'confirmed' as const,
    summary,
  };
}
`;

const AURORA_PREVIEW_HTML = `<!doctype html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <style>
    body { margin: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; background: #0f1218; color: #e6e9ef; padding: 28px; }
    main { max-width: 680px; margin: 0 auto; }
    h1 { font-size: 22px; margin: 0 0 6px; font-weight: 600; }
    p.sub { color: #8c95a6; font-size: 13px; margin: 0 0 24px; }
    .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 14px; margin-bottom: 20px; }
    .card { background: #161b24; border: 1px solid #252c3b; border-radius: 8px; padding: 16px; }
    .label { font-size: 12px; color: #8c95a6; margin-bottom: 4px; }
    .price { font-size: 18px; font-weight: 600; font-variant-numeric: tabular-nums; }
    .row { display: flex; justify-content: space-between; padding: 10px 0; border-bottom: 1px solid #222936; font-size: 13px; }
    .row.total { border-bottom: none; font-weight: 600; font-size: 15px; padding-top: 14px; }
    .bar { display: flex; gap: 8px; margin-top: 16px; }
    input { flex: 1; background: #0c0e12; border: 1px solid #2a3242; color: #e6e9ef; padding: 8px 12px; border-radius: 6px; font-size: 13px; }
    button { background: #3b82f6; color: white; border: none; padding: 8px 16px; border-radius: 6px; font-size: 13px; font-weight: 500; cursor: pointer; }
    .note { margin-top: 10px; font-size: 12px; color: #22c55e; }
  </style>
</head>
<body>
  <main>
    <h1>Aurora Commerce Checkout</h1>
    <p class="sub">Isolated Playwright preview context · Verified pricing &amp; stock reservation</p>
    <div class="grid">
      <div class="card">
        <div class="label">Mechanical Keyboard Pro (SKU-KB-01)</div>
        <div class="price">$189.00 × 1</div>
      </div>
      <div class="card">
        <div class="label">USB-C Studio Dock (SKU-DK-04)</div>
        <div class="price">$124.00 × 1</div>
      </div>
    </div>
    <div class="card">
      <div class="row"><span>Subtotal</span><span id="sub">$313.00</span></div>
      <div class="row"><span>Coupon Discount</span><span id="disc">-$0.00</span></div>
      <div class="row"><span>Estimated Tax (8.25%)</span><span id="tax">$25.82</span></div>
      <div class="row total"><span>Order Total</span><span id="tot">$338.82</span></div>
      <div class="bar">
        <input id="code" value="LAUNCH15" aria-label="Coupon code" />
        <button id="apply">Apply Coupon</button>
      </div>
      <div class="note" id="msg">Try LAUNCH15 or TEAM25 to test coupon validation.</div>
    </div>
  </main>
  <script>
    const coupons = { LAUNCH15: 0.15, TEAM25: 0.25 };
    document.getElementById('apply').addEventListener('click', () => {
      const code = document.getElementById('code').value.trim().toUpperCase();
      const rate = coupons[code] || 0;
      const sub = 31300;
      const disc = Math.round(sub * rate);
      const taxable = Math.max(0, sub - disc);
      const tax = Math.round(taxable * 0.0825);
      const tot = taxable + tax;
      document.getElementById('disc').textContent = '-$' + (disc / 100).toFixed(2);
      document.getElementById('tax').textContent = '$' + (tax / 100).toFixed(2);
      document.getElementById('tot').textContent = '$' + (tot / 100).toFixed(2);
      document.getElementById('msg').textContent = rate > 0 ? 'Applied ' + code + ' discount.' : 'Coupon not recognized.';
    });
  </script>
</body>
</html>
`;

const AURORA_TEST_TS = `import { calculateOrderTotal } from './pricing';
import { reserveStock } from './inventory';

export const testManifest = {
  suite: 'aurora-commerce-e2e',
  assertions: [
    'calculateOrderTotal applies LAUNCH15 and clamps negative totals to 0',
    'reserveStock rejects quantities exceeding available warehouse stock',
    'checkout preview renders semantic landmarks in isolated browser context',
  ],
};

export function verifyPricingSample() {
  const res = calculateOrderTotal(
    [{ sku: 'SKU-KB-01', name: 'Keyboard', unitPriceCents: 18900, quantity: 1 }],
    0.0825,
    'LAUNCH15'
  );
  return res.discountCents === 2835 && res.totalCents > 0;
}

export function verifyInventorySample() {
  const res = reserveStock({ sku: 'SKU-KB-01', warehouse: 'us-west', stock: 5, reserved: 4 }, 2);
  return res.ok === false;
}
`;

const AURORA_PACKAGE_JSON = `{
  "name": "aurora-commerce",
  "version": "1.4.0",
  "private": true,
  "scripts": {
    "test": "vitest run",
    "build": "tsc && vite build"
  },
  "dependencies": {
    "react": "^19.0.0",
    "stripe": "^17.2.0"
  }
}
`;

const TELEMETRY_PIPELINE_TS = `export interface TelemetryFrame {
  deviceId: string;
  metric: 'cpu_temp' | 'voltage' | 'pressure';
  value: number;
  timestamp: number;
}

export interface AlertEvaluation {
  deviceId: string;
  severity: 'nominal' | 'warning' | 'critical';
  message: string;
}

export function evaluateTelemetryFrame(frame: TelemetryFrame): AlertEvaluation {
  if (frame.metric === 'cpu_temp' && frame.value > 85) {
    return {
      deviceId: frame.deviceId,
      severity: 'critical',
      message: \`Thermal threshold exceeded: \${frame.value}C\`,
    };
  }
  if (frame.metric === 'voltage' && (frame.value < 3.1 || frame.value > 3.6)) {
    return {
      deviceId: frame.deviceId,
      severity: 'warning',
      message: \`Voltage rail drift detected: \${frame.value}V\`,
    };
  }
  return {
    deviceId: frame.deviceId,
    severity: 'nominal',
    message: 'Frame within nominal operating envelope.',
  };
}
`;

const TELEMETRY_PREVIEW_HTML = `<!doctype html>
<html lang="en">
<head><meta charset="UTF-8" /><style>body{margin:0;background:#0f1218;color:#e6e9ef;font-family:sans-serif;padding:28px;}main{max-width:620px;margin:0 auto;}h1{font-size:20px;margin-bottom:8px;}.row{display:flex;justify-content:space-between;padding:12px 14px;border:1px solid #252c3b;border-radius:6px;margin-bottom:8px;background:#161b24;font-size:13px;}</style></head>
<body><main><h1>Pulse Telemetry Stream Monitor</h1><div class="row"><span>edge-node-01 · cpu_temp</span><span>64.2°C · Nominal</span></div><div class="row"><span>edge-node-02 · voltage</span><span>3.31V · Nominal</span></div></main></body>
</html>`;

const LEDGER_TS = `export interface LedgerEntry {
  accountId: string;
  direction: 'debit' | 'credit';
  amountCents: number;
}

export interface TransactionValidation {
  balanced: boolean;
  totalDebitCents: number;
  totalCreditCents: number;
}

export function validateDoubleEntry(entries: LedgerEntry[]): TransactionValidation {
  let totalDebitCents = 0;
  let totalCreditCents = 0;

  for (const entry of entries) {
    if (entry.direction === 'debit') totalDebitCents += entry.amountCents;
    if (entry.direction === 'credit') totalCreditCents += entry.amountCents;
  }

  return {
    balanced: entries.length >= 2 && totalDebitCents === totalCreditCents && totalDebitCents > 0,
    totalDebitCents,
    totalCreditCents,
  };
}
`;

const LEDGER_PREVIEW_HTML = `<!doctype html>
<html lang="en">
<head><meta charset="UTF-8" /><style>body{margin:0;background:#0f1218;color:#e6e9ef;font-family:sans-serif;padding:28px;}main{max-width:620px;margin:0 auto;}h1{font-size:20px;margin-bottom:8px;}.box{padding:16px;border:1px solid #252c3b;border-radius:6px;background:#161b24;font-size:13px;}</style></head>
<body><main><h1>Ledger Core Settlement Console</h1><div class="box">Double-entry invariant active: all posted journal entries balanced across clearing accounts.</div></main></body>
</html>`;

export const SEED_PROJECTS: ProjectWorkspace[] = [
  {
    id: 'proj-aurora',
    name: 'Aurora Commerce Platform',
    slug: 'aurora-commerce',
    description:
      'Full-stack e-commerce checkout, coupon pricing engine, warehouse stock reservation, and admin storefront.',
    stack: ['TypeScript', 'React', 'Playwright', 'PostgreSQL'],
    targetEnvironment: 'cloud',
    defaultBranch: 'main',
    lastUpdated: '12 min ago',
    files: [
      {
        path: 'src/pricing.ts',
        language: 'typescript',
        content: AURORA_PRICING_TS,
        originalContent: AURORA_PRICING_ORIGINAL,
        ownerAgentId: 'Coding Agent A',
        worktreeBranch: 'wt/pricing-engine',
      },
      {
        path: 'src/inventory.ts',
        language: 'typescript',
        content: AURORA_INVENTORY_TS,
        originalContent: AURORA_INVENTORY_TS,
        ownerAgentId: 'Coding Agent B',
        worktreeBranch: 'wt/inventory-guard',
      },
      {
        path: 'src/checkout.tsx',
        language: 'tsx',
        content: AURORA_CHECKOUT_TSX,
        originalContent: AURORA_CHECKOUT_TSX,
        ownerAgentId: 'Coding Agent B',
        worktreeBranch: 'wt/inventory-guard',
      },
      {
        path: 'src/checkout.test.ts',
        language: 'typescript',
        content: AURORA_TEST_TS,
        originalContent: AURORA_TEST_TS,
        ownerAgentId: 'Testing Agent',
        worktreeBranch: 'wt/qa-verify',
      },
      {
        path: 'public/preview.html',
        language: 'html',
        content: AURORA_PREVIEW_HTML,
        originalContent: AURORA_PREVIEW_HTML,
      },
      {
        path: 'package.json',
        language: 'json',
        content: AURORA_PACKAGE_JSON,
        originalContent: AURORA_PACKAGE_JSON,
      },
    ],
    worktrees: [
      {
        branch: 'wt/pricing-engine',
        agentId: 'coder-a',
        agentName: 'Coding Agent A',
        baseBranch: 'main',
        ownedFiles: ['src/pricing.ts'],
        status: 'ready_to_merge',
        commits: 2,
      },
      {
        branch: 'wt/inventory-guard',
        agentId: 'coder-b',
        agentName: 'Coding Agent B',
        baseBranch: 'main',
        ownedFiles: ['src/inventory.ts', 'src/checkout.tsx'],
        status: 'active',
        commits: 1,
      },
      {
        branch: 'wt/qa-verify',
        agentId: 'tester-1',
        agentName: 'Testing Agent',
        baseBranch: 'main',
        ownedFiles: ['src/checkout.test.ts'],
        status: 'ready_to_merge',
        commits: 1,
      },
    ],
    tasks: [
      {
        id: 'task-1',
        title: 'Analyze checkout modules and symbol dependencies',
        description: 'Map AST symbols across pricing, inventory, and checkout entry points.',
        role: 'research',
        agentName: 'Research Agent',
        category: 'repo_understanding',
        status: 'completed',
        dependsOn: [],
        ownedFiles: [],
        worktreeBranch: 'main',
        assignedModelId: 'gemini-4-hydrogen',
        progress: 100,
        retries: 0,
        summary: 'Mapped 6 files, 3 domain modules, and zero circular imports.',
        logs: [
          'Scanned repository manifest and entry points.',
          'Identified src/pricing.ts and src/inventory.ts as independent write domains.',
        ],
      },
      {
        id: 'task-2',
        title: 'Partition worktrees & define file ownership locks',
        description: 'Assign exclusive Git worktrees so parallel coding agents cannot overwrite files.',
        role: 'architect',
        agentName: 'Architect Agent',
        category: 'complex_architecture',
        status: 'completed',
        dependsOn: ['task-1'],
        ownedFiles: [],
        worktreeBranch: 'main',
        assignedModelId: 'gpt-5-codex',
        progress: 100,
        retries: 0,
        summary: 'Created isolated worktrees wt/pricing-engine and wt/inventory-guard.',
        logs: [
          'Assigned src/pricing.ts exclusively to Coding Agent A.',
          'Assigned src/inventory.ts and src/checkout.tsx to Coding Agent B.',
        ],
      },
      {
        id: 'task-3',
        title: 'Add TEAM25 coupon tier & negative-total clamp',
        description: 'Implement capped percentage discount rules with integer-cent precision.',
        role: 'coder',
        agentName: 'Coding Agent A',
        category: 'large_implementation',
        status: 'completed',
        dependsOn: ['task-2'],
        ownedFiles: ['src/pricing.ts'],
        worktreeBranch: 'wt/pricing-engine',
        assignedModelId: 'claude-sonnet-4',
        progress: 100,
        retries: 0,
        summary: 'Updated src/pricing.ts with TEAM25 rule and Math.max(0, ...) floor.',
        logs: [
          'Checked out isolated branch wt/pricing-engine.',
          'Added TEAM25 coupon cap (max $150.00) and non-negative subtotal clamp.',
        ],
      },
      {
        id: 'task-4',
        title: 'Harden warehouse oversell reservation guard',
        description: 'Verify stock availability prior to checkout confirmation and validate schema.',
        role: 'coder',
        agentName: 'Coding Agent B',
        category: 'simple_edit',
        status: 'awaiting_approval',
        dependsOn: ['task-2'],
        ownedFiles: ['src/inventory.ts', 'src/checkout.tsx'],
        worktreeBranch: 'wt/inventory-guard',
        assignedModelId: 'gemini-3.1-flash-lite',
        progress: 70,
        retries: 0,
        summary: 'Paused at policy gate: requested installing "zod" schema validator.',
        approvalRequestId: 'apr-1',
        logs: [
          'Verified oversell guard in src/inventory.ts.',
          'Policy Gate triggered: npm install zod requires operator approval.',
        ],
      },
      {
        id: 'task-5',
        title: 'Run isolated unit & Playwright checkout QA',
        description: 'Execute pricing and inventory suites inside clean sandbox contexts.',
        role: 'tester',
        agentName: 'Testing Agent',
        category: 'debugging',
        status: 'pending',
        dependsOn: ['task-3', 'task-4'],
        ownedFiles: ['src/checkout.test.ts'],
        worktreeBranch: 'wt/qa-verify',
        assignedModelId: 'gemini-4-hydrogen',
        progress: 0,
        retries: 0,
        logs: [],
      },
      {
        id: 'task-6',
        title: 'Security & secret-exposure inspection',
        description: 'Inspect worktree diffs for credential leaks, unsafe sinks, and policy compliance.',
        role: 'security',
        agentName: 'Security Agent',
        category: 'security_analysis',
        status: 'pending',
        dependsOn: ['task-3', 'task-4'],
        ownedFiles: [],
        worktreeBranch: 'wt/security-audit',
        assignedModelId: 'deepseek-r1',
        progress: 0,
        retries: 0,
        logs: [],
      },
      {
        id: 'task-7',
        title: 'Merge verified worktrees into main',
        description: 'Complete verification gate checklist and fast-forward verified branches.',
        role: 'integrator',
        agentName: 'Integration Agent',
        category: 'code_review',
        status: 'pending',
        dependsOn: ['task-5', 'task-6'],
        ownedFiles: [],
        worktreeBranch: 'main',
        assignedModelId: 'qwen3-coder-plus',
        progress: 0,
        retries: 0,
        logs: [],
      },
    ],
    approvals: [
      {
        id: 'apr-1',
        taskId: 'task-4',
        agentName: 'Coding Agent B',
        operation: 'install_packages',
        commandOrAction: 'npm install zod',
        riskLevel: 'medium',
        reason: 'Policy-controlled package installation requested for checkout payload schema validation.',
        status: 'pending',
        requestedAt: '09:41:27',
      },
    ],
  },
  {
    id: 'proj-pulse',
    name: 'Pulse Telemetry Gateway',
    slug: 'pulse-telemetry',
    description:
      'High-throughput sensor ingestion pipeline with thermal anomaly detection and edge alert routing.',
    stack: ['TypeScript', 'Node.js', 'OpenTelemetry', 'Docker'],
    targetEnvironment: 'local',
    defaultBranch: 'main',
    lastUpdated: '2 hours ago',
    files: [
      {
        path: 'src/pipeline.ts',
        language: 'typescript',
        content: TELEMETRY_PIPELINE_TS,
        originalContent: TELEMETRY_PIPELINE_TS,
      },
      {
        path: 'public/preview.html',
        language: 'html',
        content: TELEMETRY_PREVIEW_HTML,
        originalContent: TELEMETRY_PREVIEW_HTML,
      },
      {
        path: 'package.json',
        language: 'json',
        content: '{\n  "name": "pulse-telemetry",\n  "version": "0.9.2"\n}\n',
        originalContent: '{\n  "name": "pulse-telemetry",\n  "version": "0.9.2"\n}\n',
      },
    ],
    worktrees: [],
    tasks: [],
    approvals: [],
  },
  {
    id: 'proj-ledger',
    name: 'Ledger Core Service',
    slug: 'ledger-core',
    description:
      'Double-entry financial accounting engine enforcing strict debit/credit settlement invariants.',
    stack: ['TypeScript', 'FastAPI', 'PostgreSQL', 'Git'],
    targetEnvironment: 'cloud',
    defaultBranch: 'main',
    lastUpdated: 'Yesterday',
    files: [
      {
        path: 'src/ledger.ts',
        language: 'typescript',
        content: LEDGER_TS,
        originalContent: LEDGER_TS,
      },
      {
        path: 'public/preview.html',
        language: 'html',
        content: LEDGER_PREVIEW_HTML,
        originalContent: LEDGER_PREVIEW_HTML,
      },
      {
        path: 'package.json',
        language: 'json',
        content: '{\n  "name": "ledger-core",\n  "version": "2.1.0"\n}\n',
        originalContent: '{\n  "name": "ledger-core",\n  "version": "2.1.0"\n}\n',
      },
    ],
    worktrees: [],
    tasks: [],
    approvals: [],
  },
];
