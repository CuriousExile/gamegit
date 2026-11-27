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
  const base = item.priceCents * quantity;
  let percent = quantity >= 50 ? 10 : quantity >= 10 ? 5 : 0;
  if (member) percent += 5;
  return roundCents(base - (base * percent) / 100);
}
