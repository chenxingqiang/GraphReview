from src.invoice import generate_invoice


def test_invoice_rounding():
    invoice = generate_invoice(18.17)
    assert invoice["total"] == 19.99
