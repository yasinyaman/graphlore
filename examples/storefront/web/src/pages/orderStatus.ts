import { fetchOrder } from '../api/client';
import { formatMoney } from '../lib/money';

export async function renderOrderStatus(root: HTMLElement, orderId: string): Promise<void> {
  const order = await fetchOrder(orderId);
  root.textContent = `Order ${order.id}: ${order.status}, ${formatMoney(order.total_cents, order.currency)}`;
}
