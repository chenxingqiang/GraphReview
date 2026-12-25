use std::cmp::Ordering;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// Fixed-scale decimal used by the built-in checker.
/// Values are stored as `coeff * 10^(-scale)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decimal {
    coeff: i128,
    scale: u32,
}

impl Decimal {
    pub fn zero() -> Self {
        Self { coeff: 0, scale: 0 }
    }

    pub fn from_i128(value: i128) -> Self {
        Self {
            coeff: value,
            scale: 0,
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let negative = text.starts_with('-');
        let text = text.trim_start_matches(['+', '-']);
        let (whole, frac) = match text.split_once('.') {
            Some((whole, frac)) => (whole, frac),
            None => (text, ""),
        };
        if whole.is_empty() && frac.is_empty() {
            return None;
        }
        if !whole.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let digits = format!("{whole}{frac}");
        let mut coeff: i128 = digits.parse().ok()?;
        if negative {
            coeff = -coeff;
        }
        Some(
            Self {
                coeff,
                scale: frac.len() as u32,
            }
            .normalize(),
        )
    }

    pub fn normalize(mut self) -> Self {
        if self.coeff == 0 {
            self.scale = 0;
            return self;
        }
        while self.scale > 0 && self.coeff % 10 == 0 {
            self.coeff /= 10;
            self.scale -= 1;
        }
        self
    }

    pub fn rescale(self, scale: u32) -> Self {
        if scale == self.scale {
            return self;
        }
        if scale > self.scale {
            let factor = pow10(scale - self.scale);
            Self {
                coeff: self.coeff * factor,
                scale,
            }
        } else {
            let factor = pow10(self.scale - scale);
            Self {
                coeff: self.coeff / factor,
                scale,
            }
        }
    }

    pub fn abs(self) -> Self {
        Self {
            coeff: self.coeff.abs(),
            scale: self.scale,
        }
    }

    pub fn is_negative(self) -> bool {
        self.coeff < 0
    }

    pub fn to_f64(self) -> f64 {
        self.coeff as f64 / 10f64.powi(self.scale as i32)
    }

    pub fn render(self) -> String {
        let value = self.normalize();
        if value.scale == 0 {
            return value.coeff.to_string();
        }
        let negative = value.coeff < 0;
        let digits = value.coeff.abs().to_string();
        let scale = value.scale as usize;
        let padded = if digits.len() <= scale {
            format!("{:0>width$}", digits, width = scale + 1)
        } else {
            digits
        };
        let split = padded.len() - scale;
        let rendered = format!("{}.{}", &padded[..split], &padded[split..]);
        if negative {
            format!("-{rendered}")
        } else {
            rendered
        }
    }

    /// Banker's rounding, matching Python 3 `round`.
    pub fn round_half_even(self, digits: u32) -> Self {
        let target = digits;
        if self.scale <= target {
            return self.rescale(target).normalize();
        }
        let drop = self.scale - target;
        let factor = pow10(drop);
        let truncated = self.coeff / factor;
        let remainder = (self.coeff % factor).abs();
        let half = factor / 2;
        let mut rounded = truncated;
        if remainder > half || (remainder == half && truncated % 2 != 0) {
            rounded += if self.coeff >= 0 { 1 } else { -1 };
        }
        Self {
            coeff: rounded,
            scale: target,
        }
        .normalize()
    }

    /// Truncate toward zero, matching Python `int`.
    pub fn trunc_toward_zero(self) -> Self {
        Self::from_i128(self.coeff / pow10(self.scale))
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        let scale = self.scale.max(other.scale);
        self.rescale(scale).coeff.cmp(&other.rescale(scale).coeff)
    }
}

impl Add for Decimal {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        let scale = self.scale.max(rhs.scale);
        Self {
            coeff: self.rescale(scale).coeff + rhs.rescale(scale).coeff,
            scale,
        }
        .normalize()
    }
}

impl Sub for Decimal {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        self + (-rhs)
    }
}

impl Mul for Decimal {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self {
            coeff: self.coeff * rhs.coeff,
            scale: self.scale + rhs.scale,
        }
        .normalize()
    }
}

impl Div for Decimal {
    type Output = Self;
    fn div(self, rhs: Self) -> Self {
        let extra = 12;
        let numer = self.coeff * pow10(rhs.scale + extra);
        let denom = rhs.coeff * pow10(self.scale);
        Self {
            coeff: numer / denom,
            scale: extra,
        }
        .normalize()
    }
}

impl Neg for Decimal {
    type Output = Self;
    fn neg(self) -> Self {
        Self {
            coeff: -self.coeff,
            scale: self.scale,
        }
    }
}

fn pow10(exp: u32) -> i128 {
    10i128.pow(exp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_round_half_even_and_price_example() {
        let amount = Decimal::parse("18.17").unwrap();
        let taxed = amount * (Decimal::from_i128(1) + Decimal::parse("0.1").unwrap());
        assert_eq!(taxed.render(), "19.987");
        assert_eq!(taxed.round_half_even(2).render(), "19.99");
        let truncated =
            (taxed * Decimal::from_i128(100)).trunc_toward_zero() / Decimal::from_i128(100);
        assert_eq!(truncated.render(), "19.98");
    }
}
