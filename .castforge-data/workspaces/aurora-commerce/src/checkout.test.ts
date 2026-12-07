import { calculateOrderTotal } from './pricing';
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
