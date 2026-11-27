import { describe, expect, it } from "vitest";
import { Inventory } from "../src/inventory";

const widget = (quantity: number) => ({ sku: "w-1", name: "Widget", quantity, priceCents: 250 });

describe("Inventory", () => {
  it("accumulates stock", () => {
    const inv = new Inventory();
    inv.add(widget(2));
    inv.add(widget(3));
    expect(inv.available("w-1")).toBe(5);
  });

  it("rejects empty skus", () => {
    const inv = new Inventory();
    expect(() => inv.add({ ...widget(1), sku: "" })).toThrow();
  });

  it("values stock", () => {
    const inv = new Inventory();
    inv.add(widget(4));
    if (inv.totalValueCents() !== 1000) throw new Error("wrong value");
  });
});
