"""Turning a cart into an order."""
import uuid

from ..models import Order, OrderLine
from ..repositories.orders import OrderRepository
from . import inventory, notifications, pricing


class OutOfStock(Exception):
    """A line asks for more than the warehouse holds."""


def place_order(lines: list[OrderLine], discount_code: str = "") -> Order:
    """Reserve the stock, price the cart, store the order and tell the customer."""
    if not inventory.reserve(lines):
        raise OutOfStock("not enough stock")
    priced = pricing.quote(lines, discount_code)
    order = Order(
        id=uuid.uuid4().hex,
        lines=lines,
        total_cents=priced.total_cents,
        currency=priced.currency,
    )
    OrderRepository().save(order)
    notifications.order_placed(order)
    return order


def find_order(order_id: str) -> Order | None:
    return OrderRepository().get(order_id)


def cancel_order(order_id: str) -> None:
    """Give the stock back and mark the order cancelled."""
    orders = OrderRepository()
    order = orders.get(order_id)
    if order is None:
        return
    inventory.release(order.lines)
    orders.set_status(order_id, "cancelled")
