// The browser's side of the Storefront API. Each function is one request.

export interface Line {
  sku: string;
  quantity: number;
}

export interface Product {
  sku: string;
  title: string;
  price_cents: number;
  stock: number;
}

export interface Quote {
  subtotal_cents: number;
  discount_cents: number;
  tax_cents: number;
  total_cents: number;
  currency: string;
}

export interface Order {
  id: string;
  total_cents: number;
  currency: string;
  status: string;
}

async function json<T>(response: Response): Promise<T> {
  if (!response.ok) {
    throw new Error(`request failed: ${response.status}`);
  }
  return (await response.json()) as T;
}

export async function fetchProducts(): Promise<Product[]> {
  return json(await fetch('/api/v1/products'));
}

export async function fetchProduct(sku: string): Promise<Product> {
  return json(await fetch(`/api/v1/products/${sku}`));
}

export async function requestQuote(lines: Line[], discountCode: string): Promise<Quote> {
  const response = await fetch(`/api/v1/orders/quote?discount_code=${discountCode}`, {
    method: 'POST',
    body: JSON.stringify(lines),
  });
  return json(response);
}

export async function submitOrder(lines: Line[], discountCode: string): Promise<Order> {
  const response = await fetch(`/api/v1/orders?discount_code=${discountCode}`, {
    method: 'POST',
    body: JSON.stringify(lines),
  });
  return json(response);
}

export async function fetchOrder(orderId: string): Promise<Order> {
  return json(await fetch(`/api/v1/orders/${orderId}`));
}
