from src.pricing import calculate_price


def create_order(amount: float) -> dict:
    price = calculate_price(amount)
    return {"amount": amount, "price": price}


def update_cart(amount: float) -> dict:
    return create_order(amount)


def apply_coupon(amount: float, coupon: float = 0.0) -> dict:
    return create_order(max(amount - coupon, 0.0))
