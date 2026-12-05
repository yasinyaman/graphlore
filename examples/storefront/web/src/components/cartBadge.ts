import { bus } from '../lib/bus';

// The number next to the basket icon. It knows nothing of the cart: it listens.
export function mountCartBadge(element: HTMLElement): void {
  bus.on('cart:changed', (count) => {
    element.textContent = String(count);
    element.hidden = count === 0;
  });
}
