from api.cache import PRICE_CACHE
from api.models import OrderLine
from api.services import pricing


def test_a_known_code_takes_its_percentage():
    assert pricing.apply_discount(10_000, "welcome10") == 1_000


def test_an_unknown_code_takes_nothing():
    assert pricing.apply_discount(10_000, "NOPE") == 0


def test_quote_adds_tax_after_the_discount(monkeypatch):
    monkeypatch.setenv("STOREFRONT_TAX_RATE", "0.10")
    PRICE_CACHE["book"] = 2_000
    priced = pricing.quote([OrderLine("book", 5)], "WELCOME10")
    assert (priced.subtotal_cents, priced.discount_cents, priced.tax_cents) == (10_000, 1_000, 900)
    assert priced.total_cents == 9_900
