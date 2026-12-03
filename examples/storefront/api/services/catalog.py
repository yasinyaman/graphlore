"""Browsing and maintaining the product catalog."""
from ..cache import PRICE_CACHE
from ..models import Product
from ..repositories.products import ProductRepository


def list_products() -> list[Product]:
    return ProductRepository().all()


def find_product(sku: str) -> Product | None:
    return ProductRepository().get(sku)


def change_price(sku: str, price_cents: int) -> Product:
    """Store a new price and drop the remembered one, so the next quote sees it."""
    products = ProductRepository()
    products.set_price(sku, price_cents)
    if sku in PRICE_CACHE:
        del PRICE_CACHE[sku]
    return products.get(sku)
