"""The shapes passed between routes, services and repositories. Money is in cents."""
from dataclasses import dataclass, field


@dataclass
class Product:
    sku: str
    title: str
    price_cents: int
    stock: int


@dataclass
class OrderLine:
    sku: str
    quantity: int


@dataclass
class Quote:
    subtotal_cents: int
    discount_cents: int
    tax_cents: int
    total_cents: int
    currency: str


@dataclass
class Order:
    id: str
    lines: list[OrderLine]
    total_cents: int
    currency: str
    status: str = "paid"
    label_url: str = ""
    notes: list[str] = field(default_factory=list)
