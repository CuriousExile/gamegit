import { StockError } from "./errors";
import { formatCents, roundCents } from "./money";

export class Inventory {
  items = new Map();
  reserved = new Map();
  listeners = new Set();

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

  reserve(sku, quantity) {
    if (quantity > this.available(sku)) {
      throw new StockError(`only ${this.available(sku)} of ${sku} available`);
    }
    this.reserved.set(sku, (this.reserved.get(sku) ?? 0) + quantity);
  }

  release(sku, quantity) {
    const held = this.reserved.get(sku);
    if (held === undefined) return;
    if (quantity >= held) {
      this.reserved.delete(sku);
    } else {
      this.reserved.set(sku, held - quantity);
    }
  }

  ship(sku, quantity) {
    const item = this.items.get(sku);
    if (!item) {
      throw new StockError(`unknown sku ${sku}`);
    }
    if (quantity > (this.reserved.get(sku) ?? 0)) {
      throw new StockError("not reserved");
    }
    item.quantity -= quantity;
    this.release(sku, quantity);
    return this.alertFor(sku, 5);
  }

  levelOf(sku, low) {
    const n = this.available(sku);
    switch (true) {
      case n === 0:
        return "empty";
      case n <= low:
        return "low";
      default:
        return "healthy";
    }
  }

  alertFor(sku, low) {
    const level = this.levelOf(sku, low);
    return level === "healthy" ? null : { sku, remaining: this.available(sku), level };
  }

  lowStock(low) {
    return [...this.items.keys()].map((sku) => this.alertFor(sku, low)).filter(Boolean);
  }

  onLowStock(listener) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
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
