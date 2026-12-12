//! A bounded, side-effect-free expression evaluator for use on every keystroke.
use std::f64::consts::{E, PI};

pub(super) fn number(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    if value == 0. {
        return Some("0".into());
    }
    let sign = if value < 0. { "-" } else { "" };
    let n = value.abs();
    if n.fract() == 0. && n < 1e15 {
        let digits = format!("{n:.0}");
        if n < 10000. {
            return Some(format!("{sign}{digits}"));
        }
        let mut s = sign.to_owned();
        for (i, c) in digits.chars().enumerate() {
            if i != 0 && (digits.len() - i).is_multiple_of(3) {
                s.push(' ')
            }
            s.push(c)
        }
        return Some(s);
    }
    let scientific = format!("{n:.9e}");
    let (digits, power) = scientific.split_once('e')?;
    let power = power.parse::<i32>().ok()?;
    let trim = |s: &str| s.trim_end_matches('0').trim_end_matches('.').to_owned();
    if !(-4..10).contains(&power) {
        return Some(format!("{sign}{}e{power:+03}", trim(digits)));
    }
    let precision = (9 - power) as usize;
    let value = format!("{n:.precision$}");
    Some(format!(
        "{sign}{}",
        if precision == 0 { value } else { trim(&value) }
    ))
}

struct Parser<'a>(&'a str);
impl Parser<'_> {
    fn take(&mut self, s: &str) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(s) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn until(&mut self, test: impl Fn(char) -> bool) -> &str {
        let (token, rest) = self
            .0
            .split_at(self.0.find(|c| !test(c)).unwrap_or(self.0.len()));
        self.0 = rest;
        token
    }
    fn atom(&mut self, depth: u8) -> Option<f64> {
        if self.take("-") {
            return Some(-self.expression(3, depth)?);
        }
        if self.take("+") {
            return self.expression(3, depth);
        }
        if self.take("(") {
            let x = self.expression(0, depth)?;
            return self.take(")").then_some(x);
        }
        let start = self.0;
        if start.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            self.until(|c| c.is_ascii_digit() || c == '.');
            if let Some(t) = self.0.strip_prefix('e') {
                self.0 = t.strip_prefix(['-', '+']).unwrap_or(t);
                self.until(|c| c.is_ascii_digit());
            }
            return start[..start.len() - self.0.len()].parse().ok();
        }
        self.until(|c| c.is_ascii_alphabetic());
        let name = &start[..start.len() - self.0.len()];
        match name {
            "pi" => return Some(PI),
            "e" => return Some(E),
            "" => return None,
            _ => (),
        }
        if !self.take("(") {
            return None;
        }
        let x = self.expression(0, depth)?;
        if !self.take(")") {
            return None;
        }
        Some(match name {
            "sqrt" => x.sqrt(),
            "sin" => x.sin(),
            "cos" => x.cos(),
            "tan" => x.tan(),
            "log" => x.log10(),
            "ln" => x.ln(),
            "abs" => x.abs(),
            "round" => x.round_ties_even(),
            "exp" => x.exp(),
            "floor" => x.floor(),
            "ceil" => x.ceil(),
            _ => return None,
        })
    }
    fn expression(&mut self, min: u8, depth: u8) -> Option<f64> {
        let depth = depth.checked_sub(1)?;
        let mut left = self.atom(depth)?;
        loop {
            if !left.is_finite() {
                return None;
            }
            self.0 = self.0.trim_start();
            let Some((op, bp)) = [
                ("**", 4),
                ("^", 4),
                ("//", 2),
                ("*", 2),
                ("/", 2),
                ("%", 2),
                ("+", 1),
                ("-", 1),
            ]
            .into_iter()
            .find(|(op, _)| self.0.starts_with(op)) else {
                break;
            };
            if bp < min {
                break;
            }
            self.0 = &self.0[op.len()..];
            let right = self.expression(if bp == 4 { bp } else { bp + 1 }, depth)?;
            left = match op {
                "+" => left + right,
                "-" => left - right,
                "*" => left * right,
                "/" => left / right,
                "//" => (left / right).floor(),
                "%" => left - right * (left / right).floor(),
                "^" | "**" if right.abs() <= 1000. => left.powf(right),
                _ => return None,
            }
        }
        Some(left)
    }
}
pub(super) fn calculate(text: &str) -> Option<String> {
    if text.len() > 1024
        || !text.bytes().any(|c| c.is_ascii_digit())
        || !text.contains(['+', '-', '/', '*', '%', '^', '(', '×', '÷'])
    {
        return None;
    }
    let input = text
        .trim()
        .trim_end_matches('=')
        .to_ascii_lowercase()
        .replace('×', "*")
        .replace('÷', "/");
    let mut parser = Parser(&input);
    let value = parser.expression(0, 48)?;
    if !parser.0.trim().is_empty() {
        return None;
    }
    number(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precedence_and_display() {
        for (q, r) in [
            ("2+2*3", "8"),
            ("2^10", "1024"),
            ("sqrt(16)/2", "2"),
            ("(1+2)*3.5", "10.5"),
            ("123456*2", "246 912"),
            ("-2^2", "-4"),
            ("2**3**2", "512"),
            ("3÷2 ×4=", "6"),
            ("1e-4+0", "0.0001"),
            ("2^-4", "0.0625"),
            ("sqrt(2)", "1.414213562"),
            ("-3//2", "-2"),
            ("13%-2", "-1"),
            ("round(2.5)", "2"),
        ] {
            assert_eq!(calculate(q).as_deref(), Some(r), "{q}")
        }
    }
    #[test]
    fn invalid_incomplete_or_unbounded() {
        for q in [
            "tax return 2025 pdf",
            "2025",
            "1/0",
            "9**9999999",
            "open(1)",
            "a.b",
            "2 +",
            "sqrt(-1)",
            "1+1.e2345",
            "3 + 4 apples",
            &format!("{}2", "-".repeat(1024)),
        ] {
            assert!(calculate(q).is_none(), "{q}")
        }
    }
}
