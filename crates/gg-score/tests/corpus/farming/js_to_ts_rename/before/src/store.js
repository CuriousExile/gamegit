export class Store {
  constructor() { this.items = new Map(); }
  get(k) { if (!k) { throw new Error('k'); } return this.items.get(k); }
  put(k, v) { this.items.set(k, v); }
}
export function make() { return new Store(); }
