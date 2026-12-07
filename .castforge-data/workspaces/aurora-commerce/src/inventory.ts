export interface InventoryRecord {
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
      reason: `Insufficient inventory: requested ${quantity}, available ${available}.`,
    };
  }

  return {
    ok: true,
    sku: record.sku,
    remaining: available - quantity,
  };
}
