"""Stock: reserve it for an order, give it back."""
from ..models import OrderLine
from ..repositories.products import ProductRepository
from . import checkout


def reserve(lines: list[OrderLine]) -> bool:
    """Take every line's quantity out of stock, or nothing at all."""
    products = ProductRepository()
    if any(products.get(line.sku).stock < line.quantity for line in lines):
        return False
    for line in lines:
        products.add_stock(line.sku, -line.quantity)
    return True


def release(lines: list[OrderLine]) -> None:
    products = ProductRepository()
    for line in lines:
        products.add_stock(line.sku, line.quantity)


def expire_unpaid(order_ids: list[str]) -> int:
    """Cancel the orders nobody paid for; their stock goes back on the shelf."""
    for order_id in order_ids:
        checkout.cancel_order(order_id)
    return len(order_ids)
