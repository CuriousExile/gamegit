import { StockError } from "./errors";
import { formatCents, roundCents } from "./money";

export class Inventory {
  items = new Map();
  reserved = new Map();

  add(item) {
    if (!item.sku) {
      throw new StockError("invalid sku");
    }
    const existing = this.items.get(item.sku);
    if (existing) {
      existing.quantity += item.quantity;
    } else {
      this.items.set(item.sku, { ...item });
    }
  }

  available(sku) {
    const total = this.items.get(sku)?.quantity ?? 0;
    const held = this.reserved.get(sku) ?? 0;
    return Math.max(total - held, 0);
  }

  totalValueCents() {
    let sum = 0;
    for (const item of this.items.values()) {
      sum += lineValue(item);
    }
    return sum;
  }

  describe() {
    return `${this.items.size} items worth ${formatCents(this.totalValueCents())}`;
  }
}

function lineValue(item) {
  return roundCents(item.priceCents * item.quantity);
}

export function discountedPrice(item, quantity, member) {
  const pricePerUnit = item.priceCents;
  const amount = quantity;
  let base = 0;
  let counter = 0;
  while (counter < amount) {
    base = base + pricePerUnit;
    counter = counter + 1;
  }
  let percent = 0;
  if (quantity >= 10) {
    if (quantity >= 50) {
      percent = 10;
    } else {
      percent = 5;
    }
  } else {
    percent = 0;
  }
  if (member === true) {
    const extra = 5;
    percent = percent + extra;
  }
  const reduction = (base * percent) / 100;
  const result = roundCents(base - reduction);
  return result;
}
