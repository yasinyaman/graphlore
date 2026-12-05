import type { Line } from '../api/client';
import { bus } from './bus';

// What the visitor means to buy. Every change is announced on the bus.
export class Cart {
  private lines = new Map<string, number>();

  add(sku: string, quantity = 1): void {
    this.lines.set(sku, (this.lines.get(sku) ?? 0) + quantity);
    bus.emit('cart:changed', this.count());
  }

  remove(sku: string): void {
    this.lines.delete(sku);
    bus.emit('cart:changed', this.count());
  }

  clear(): void {
    this.lines.clear();
    bus.emit('cart:changed', 0);
  }

  count(): number {
    let total = 0;
    for (const quantity of this.lines.values()) {
      total += quantity;
    }
    return total;
  }

  toLines(): Line[] {
    return [...this.lines].map(([sku, quantity]) => ({ sku, quantity }));
  }
}

export const cart = new Cart();
