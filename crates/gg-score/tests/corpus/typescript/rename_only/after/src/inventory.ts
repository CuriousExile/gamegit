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
    const onHand = this.items.get(sku)?.quantity ?? 0;
    const hold = this.reserved.get(sku) ?? 0;
    return Math.max(onHand - hold, 0);
  }

  totalValueCents(): number {
    let acc = 0;
    for (const entry of this.items.values()) {
      acc += stockValueOf(entry);
    }
    return acc;
  }

  describe(): string {
    return `${this.items.size} items worth ${formatCents(this.totalValueCents())}`;
  }
}

function stockValueOf(item: Item): number {
  return roundCents(item.priceCents * item.quantity);
}
