def calculate_price(amount: float, tax_rate: float = 0.1) -> float:
    """Return a tax-inclusive price rounded to cents."""
    return round(amount * (1 + tax_rate), 2)
