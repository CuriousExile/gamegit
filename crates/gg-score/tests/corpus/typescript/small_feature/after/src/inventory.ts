import { StockError } from "./errors";
import { formatCents, roundCents } from "./money";

export interface Item {
  sku: string;
  name: string;
  quantity: number;
  priceCents: number;
}

export class Inventory {
  private items = new Map<string, Item>();
  private reserved = new Map<string, number>();

  add(item: Item): void {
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

  available(sku: string): number {
    const total = this.items.get(sku)?.quantity ?? 0;
    const held = this.reserved.get(sku) ?? 0;
    return Math.max(total - held, 0);
  }

  reserve(sku: string, quantity: number): void {
    if (quantity > this.available(sku)) {
      throw new StockError(`only ${this.available(sku)} of ${sku} available`);
    }
    this.reserved.set(sku, (this.reserved.get(sku) ?? 0) + quantity);
  }

  totalValueCents(): number {
    let sum = 0;
    for (const item of this.items.values()) {
      sum += lineValue(item);
    }
    return sum;
  }

  describe(): string {
    return `${this.items.size} items worth ${formatCents(this.totalValueCents())}`;
  }
}

function lineValue(item: Item): number {
  return roundCents(item.priceCents * item.quantity);
}
