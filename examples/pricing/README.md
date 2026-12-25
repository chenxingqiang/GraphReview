# Pricing fixture

`base/` is the `main` branch. `head/` truncates tax-inclusive prices instead of rounding them.

`generate_invoice(18.17)` should stay `19.99`. After the change it becomes `19.98`, so `test_invoice_rounding` and `test_checkout` fail.
