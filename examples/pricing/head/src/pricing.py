def calculate_price(amount: float, tax_rate: float = 0.1) -> float:
    """Return a tax-inclusive price truncated to cents."""
    return int(amount * (1 + tax_rate) * 100) / 100
