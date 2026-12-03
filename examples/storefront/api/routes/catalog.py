"""Catalog endpoints: browse products, change a price."""
from fastapi import APIRouter, HTTPException

from ..services import catalog as catalog_service

router = APIRouter(prefix="/products", tags=["catalog"])


@router.get("")
def list_products():
    return catalog_service.list_products()


@router.get("/{sku}")
def get_product(sku: str):
    product = catalog_service.find_product(sku)
    if product is None:
        raise HTTPException(status_code=404, detail="unknown product")
    return product


@router.put("/{sku}/price")
def put_price(sku: str, price_cents: int):
    return catalog_service.change_price(sku, price_cents)
