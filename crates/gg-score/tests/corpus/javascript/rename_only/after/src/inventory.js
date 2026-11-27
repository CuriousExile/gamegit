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
    const onHand = this.items.get(sku)?.quantity ?? 0;
    const hold = this.reserved.get(sku) ?? 0;
    return Math.max(onHand - hold, 0);
  }

  totalValueCents() {
    let acc = 0;
    for (const entry of this.items.values()) {
      acc += stockValueOf(entry);
    }
    return acc;
  }

  describe() {
    return `${this.items.size} items worth ${formatCents(this.totalValueCents())}`;
  }
}

function stockValueOf(item) {
  return roundCents(item.priceCents * item.quantity);
}
