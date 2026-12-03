import pytest

from api.models import OrderLine
from api.services import checkout, inventory


def test_an_order_is_refused_without_stock(monkeypatch):
    monkeypatch.setattr(inventory, "reserve", lambda lines: False)
    with pytest.raises(checkout.OutOfStock):
        checkout.place_order([OrderLine("book", 1)])
