export interface CartLineItem {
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
