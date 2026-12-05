"""Nightly CSV export for the old accounting system, switched off in 2023."""
from ..models import Order
from ..utils.money import format_money


def _escape(value: str) -> str:
    return '"' + value.replace('"', '""') + '"'


def order_row(order: Order) -> str:
    return ",".join(
        [_escape(order.id), _escape(order.status), format_money(order.total_cents, order.currency)]
    )


def export_orders(orders: list[Order]) -> str:
    return "\n".join(order_row(order) for order in orders)
