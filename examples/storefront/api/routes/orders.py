"""Order endpoints: quote a cart, place an order, follow and ship it."""
from fastapi import APIRouter, HTTPException

from ..models import OrderLine
from ..services import checkout, fulfillment, pricing

router = APIRouter(prefix="/orders", tags=["orders"])


def _lines(payload: list[dict]) -> list[OrderLine]:
    return [OrderLine(sku=item["sku"], quantity=int(item["quantity"])) for item in payload]


@router.post("/quote")
def quote_cart(lines: list[dict], discount_code: str = ""):
    return pricing.quote(_lines(lines), discount_code)


@router.post("")
def create_order(lines: list[dict], discount_code: str = ""):
    try:
        return checkout.place_order(_lines(lines), discount_code)
    except checkout.OutOfStock as error:
        raise HTTPException(status_code=409, detail=str(error)) from error


@router.get("/{order_id}")
def get_order(order_id: str):
    order = checkout.find_order(order_id)
    if order is None:
        raise HTTPException(status_code=404, detail="unknown order")
    return order


@router.post("/{order_id}/ship")
def ship_order(order_id: str):
    return fulfillment.ship(order_id)
