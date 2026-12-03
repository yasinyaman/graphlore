import { fetchProducts, type Product } from '../api/client';
import { cart } from '../lib/cart';
import { formatMoney } from '../lib/money';

function productCard(product: Product): HTMLElement {
  const card = document.createElement('article');
  const price = formatMoney(product.price_cents, 'EUR');
  card.innerHTML = `<h3></h3><p>${price}</p><button>Add to cart</button>`;
  card.querySelector('h3')!.textContent = product.title;
  card.querySelector('button')!.addEventListener('click', () => cart.add(product.sku));
  return card;
}

export async function renderCatalog(root: HTMLElement): Promise<void> {
  const products = await fetchProducts();
  root.replaceChildren(...products.map(productCard));
}
