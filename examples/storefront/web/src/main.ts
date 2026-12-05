import { mountCartBadge } from './components/cartBadge';
import { renderCatalog } from './pages/catalog';
import { CheckoutPage } from './pages/checkout';
import { renderOrderStatus } from './pages/orderStatus';

function start(): void {
  mountCartBadge(document.getElementById('cart-badge')!);
  const root = document.getElementById('app')!;
  const path = window.location.pathname;
  if (path.startsWith('/orders/')) {
    void renderOrderStatus(root, path.split('/')[2]);
  } else if (path === '/checkout') {
    const page = new CheckoutPage(root);
    void page.refreshQuote();
    document.getElementById('pay')!.addEventListener('click', () => void page.submit());
  } else {
    void renderCatalog(root);
  }
}

start();
