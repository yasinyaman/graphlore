import { requestQuote, submitOrder, type Order, type Quote } from '../api/client';
import { cart } from '../lib/cart';
import { formatMoney } from '../lib/money';

// The checkout page: shows what the cart costs and places the order.
export class CheckoutPage {
  private discountCode = '';

  constructor(private root: HTMLElement) {}

  setDiscountCode(code: string): Promise<Quote> {
    this.discountCode = code.trim();
    return this.refreshQuote();
  }

  async refreshQuote(): Promise<Quote> {
    const quote = await requestQuote(cart.toLines(), this.discountCode);
    this.showTotals(quote);
    return quote;
  }

  async submit(): Promise<Order> {
    const order = await submitOrder(cart.toLines(), this.discountCode);
    cart.clear();
    this.root.textContent = `Thank you! Order ${order.id} is confirmed.`;
    return order;
  }

  private showTotals(quote: Quote): void {
    const total = formatMoney(quote.total_cents, quote.currency);
    const saved = formatMoney(quote.discount_cents, quote.currency);
    this.root.textContent = `Total ${total} (you save ${saved})`;
  }
}
