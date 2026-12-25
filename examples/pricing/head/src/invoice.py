from src.orders import create_order


def generate_invoice(amount: float) -> dict:
    order = create_order(amount)
    return {"total": order["price"], "currency": "USD"}


def refund_order(amount: float) -> dict:
    invoice = generate_invoice(amount)
    return {"refund": invoice["total"]}
