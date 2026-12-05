"""Messages to the customer."""
from ..models import Order

OUTBOX: list[str] = []


def format_money(cents: int, currency: str) -> str:
    whole, rest = divmod(abs(cents), 100)
    sign = "-" if cents < 0 else ""
    return f"{sign}{whole}.{rest:02d} {currency}"


def order_placed(order: Order) -> str:
    message = f"Order {order.id} confirmed: {format_money(order.total_cents, order.currency)}"
    OUTBOX.append(message)
    return message


def order_shipped(order: Order) -> str:
    message = f"Order {order.id} is on its way"
    OUTBOX.append(message)
    return message


def resend_confirmation(order_id: str) -> str | None:
    # Imported here: checkout imports this module at the top.
    from .checkout import find_order

    order = find_order(order_id)
    return order_placed(order) if order else None
