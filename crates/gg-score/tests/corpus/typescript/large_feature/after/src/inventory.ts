import { StockError } from "./errors";
import { formatCents, roundCents } from "./money";

export interface Item {
  sku: string;
  name: string;
  quantity: number;
  priceCents: number;
}

export type Level = "empty" | "low" | "healthy";

export interface Alert {
  sku: string;
  remaining: number;
  level: Level;
}

export class Inventory {
  private items = new Map<string, Item>();
  private reserved = new Map<string, number>();
  private listeners = new Set<(alert: Alert) => void>();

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

  release(sku: string, quantity: number): void {
    const held = this.reserved.get(sku);
    if (held === undefined) return;
    if (quantity >= held) {
      this.reserved.delete(sku);
    } else {
      this.reserved.set(sku, held - quantity);
    }
  }

  ship(sku: string, quantity: number): Alert | null {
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

  levelOf(sku: string, low: number): Level {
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

  private alertFor(sku: string, low: number): Alert | null {
    const level = this.levelOf(sku, low);
    return level === "healthy" ? null : { sku, remaining: this.available(sku), level };
  }

  lowStock(low: number): Alert[] {
    return [...this.items.keys()].map((sku) => this.alertFor(sku, low)).filter(Boolean) as Alert[];
  }

  onLowStock(listener: (alert: Alert) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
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
