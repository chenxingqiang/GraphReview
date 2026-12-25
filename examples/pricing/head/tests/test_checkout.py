from src.checkout import checkout


def test_checkout():
    result = checkout(18.17)
    assert result["status"] == "paid"
    assert result["total"] == 19.99
