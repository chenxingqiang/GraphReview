from src.orders import create_order


def checkout(amount: float) -> dict:
    order = create_order(amount)
    return {"status": "paid", "total": order["price"]}
