"""Rows of the orders table. The fulfillment worker writes to it too."""
import json

from ..models import Order, OrderLine
from . import db


class OrderRepository:
    def __init__(self) -> None:
        self.connection = db.connect()

    def save(self, order: Order) -> None:
        lines = json.dumps([[line.sku, line.quantity] for line in order.lines])
        self.connection.execute(
            "INSERT INTO orders (id, lines, total_cents, currency, status) VALUES (?, ?, ?, ?, ?)",
            (order.id, lines, order.total_cents, order.currency, order.status),
        )
        self.connection.commit()

    def get(self, order_id: str) -> Order | None:
        row = self.connection.execute(
            "SELECT id, lines, total_cents, currency, status, label_url FROM orders WHERE id = ?",
            (order_id,),
        ).fetchone()
        if row is None:
            return None
        lines = [OrderLine(sku, quantity) for sku, quantity in json.loads(row["lines"])]
        return Order(
            id=row["id"],
            lines=lines,
            total_cents=row["total_cents"],
            currency=row["currency"],
            status=row["status"],
            label_url=row["label_url"] or "",
        )

    def set_status(self, order_id: str, status: str) -> None:
        self.connection.execute("UPDATE orders SET status = ? WHERE id = ?", (status, order_id))
        self.connection.commit()
