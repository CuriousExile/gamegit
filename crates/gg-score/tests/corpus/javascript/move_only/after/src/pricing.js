import { roundCents } from "./money";

export function lineValue(item) {
  return roundCents(item.priceCents * item.quantity);
}
