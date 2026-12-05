"""Rows of the products table."""
from ..models import Product
from . import db


class ProductRepository:
    def __init__(self) -> None:
        self.connection = db.connect()

    def all(self) -> list[Product]:
        rows = self.connection.execute("SELECT sku, title, price_cents, stock FROM products")
        return [Product(**dict(row)) for row in rows]

    def get(self, sku: str) -> Product | None:
        row = self.connection.execute(
            "SELECT sku, title, price_cents, stock FROM products WHERE sku = ?", (sku,)
        ).fetchone()
        return Product(**dict(row)) if row else None

    def set_price(self, sku: str, price_cents: int) -> None:
        self.connection.execute(
            "UPDATE products SET price_cents = ? WHERE sku = ?", (price_cents, sku)
        )
        self.connection.commit()

    def add_stock(self, sku: str, delta: int) -> None:
        self.connection.execute(
            "UPDATE products SET stock = stock + ? WHERE sku = ?", (delta, sku)
        )
        self.connection.commit()
