"""Money formatting for reports."""


def format_money(cents: int, currency: str) -> str:
    whole, rest = divmod(abs(cents), 100)
    sign = "-" if cents < 0 else ""
    return f"{sign}{whole}.{rest:02d} {currency}"


def parse_money(text: str) -> int:
    whole, _, rest = text.strip().partition(".")
    return int(whole) * 100 + int((rest + "00")[:2])
