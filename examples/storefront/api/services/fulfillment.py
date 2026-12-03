"""Shipping a paid order. The worker calls this through POST /orders/{id}/ship."""
from ..models import Order
from ..repositories.orders import OrderRepository
from . import notifications


class NotShippable(Exception):
    """Only a paid order can be shipped."""


def ship(order_id: str) -> Order:
    orders = OrderRepository()
    order = orders.get(order_id)
    if order is None or order.status != "paid":
        raise NotShippable(order_id)
    orders.set_status(order_id, "shipped")
    order.status = "shipped"
    notifications.order_shipped(order)
    return order
