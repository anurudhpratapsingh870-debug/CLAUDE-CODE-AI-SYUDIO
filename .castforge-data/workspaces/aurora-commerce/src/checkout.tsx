import { calculateOrderTotal, type CartLineItem } from './pricing';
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
      return { status: 'error' as const, message: `Unknown SKU: ${item.sku}` };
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
