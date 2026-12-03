"""What an order costs: unit prices, discounts and tax."""
from .. import config
from ..cache import PRICE_CACHE
from ..models import OrderLine, Quote
from ..repositories.products import ProductRepository

DISCOUNTS = {"WELCOME10": 10, "BULK25": 25}


def unit_price(sku: str) -> int:
    """A product's price in cents, remembered after the first lookup."""
    if sku not in PRICE_CACHE:
        PRICE_CACHE[sku] = ProductRepository().get(sku).price_cents
    return PRICE_CACHE[sku]


def subtotal(lines: list[OrderLine]) -> int:
    return sum(unit_price(line.sku) * line.quantity for line in lines)


def apply_discount(subtotal_cents: int, code: str) -> int:
    """The discount in cents a code takes off a subtotal; an unknown code takes nothing."""
    percent = DISCOUNTS.get(code.upper(), 0)
    return subtotal_cents * percent // 100


def add_tax(amount_cents: int) -> int:
    return round(amount_cents * config.tax_rate())


def quote(lines: list[OrderLine], discount_code: str = "") -> Quote:
    """Price a cart: subtotal, minus the discount, plus tax."""
    before = subtotal(lines)
    discount = apply_discount(before, discount_code)
    tax = add_tax(before - discount)
    return Quote(
        subtotal_cents=before,
        discount_cents=discount,
        tax_cents=tax,
        total_cents=before - discount + tax,
        currency=config.currency(),
    )


def legacy_round(amount_cents: int) -> int:
    """Rounded prices to 5 cents for the 2019 cash registers."""
    return 5 * round(amount_cents / 5)
