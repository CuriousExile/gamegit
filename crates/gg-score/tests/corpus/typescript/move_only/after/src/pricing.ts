import { roundCents } from "./money";
import type { Item } from "./inventory";

export function lineValue(item: Item): number {
  return roundCents(item.priceCents * item.quantity);
}
