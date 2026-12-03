"""Settings, read from the environment at call time."""
import os


def tax_rate() -> float:
    """VAT applied to every order. The worker's invoices read the same variable."""
    return float(os.getenv("STOREFRONT_TAX_RATE", "0.20"))


def currency() -> str:
    return os.getenv("STOREFRONT_CURRENCY", "EUR")


def database_path() -> str:
    return os.getenv("STOREFRONT_DB_PATH", "storefront.db")
