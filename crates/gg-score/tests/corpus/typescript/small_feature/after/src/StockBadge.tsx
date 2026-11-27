import type { Inventory } from "./inventory";

export function StockBadge({ inventory, sku }: { inventory: Inventory; sku: string }) {
  const left = inventory.available(sku);
  if (left === 0) {
    return <span className="badge badge-empty">Sold out</span>;
  }
  return <span className={left < 5 ? "badge badge-low" : "badge"}>{left} left</span>;
}
