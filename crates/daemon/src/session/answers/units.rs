use crate::session::{
    api::{Fault, Result},
    platform, process, store,
};
use regex::Regex;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
use tokio::sync::Semaphore;

static CALCULATORS: Semaphore = Semaphore::const_new(3);
static REFRESH: Semaphore = Semaphore::const_new(1);
const BUNDLED: &str = "/usr/share/qalculate/rates.json";
fn mine() -> PathBuf {
    platform::data_root()
        .with_file_name("qalculate")
        .join("rates.json")
}
fn rates(path: &Path) -> Value {
    store::bytes(path, 2 * 1024 * 1024)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn rates_date() -> String {
    let path = mine();
    let rates = rates(if path.is_file() {
        &path
    } else {
        Path::new(BUNDLED)
    });
    rates["date"]
        .as_str()
        .filter(|v| chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").is_ok())
        .map(|v| format!("exchange rates of {v}"))
        .unwrap_or_else(|| "exchange rate date unknown".into())
}
fn currency(text: &str) -> bool {
    static CODES: LazyLock<Value> = LazyLock::new(|| rates(Path::new(BUNDLED)));
    text.chars().any(|c| "$€£¥₹₩₽₺₪₫฿₴₦₱".contains(c))
        || text.split(|c: char| !c.is_ascii_alphabetic()).any(|v| {
            v.len() == 3
                && (matches!(
                    v.to_ascii_uppercase().as_str(),
                    "USD" | "EUR" | "GBP" | "CAD" | "JPY" | "AUD" | "CNY" | "CHF" | "INR" | "MXN"
                ) || !CODES["eur"][v.to_ascii_lowercase()].is_null())
        })
}
fn fresh() -> bool {
    mine()
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|d| d.elapsed().ok())
        .is_some_and(|age| age.as_secs() < 86400)
}
fn qalc() -> Result<tokio::process::Command> {
    let mut cmd = process::command("qalc")?;
    cmd.env("LC_ALL", "C.UTF-8")
        .args(["-defaults", "-s", "update exchange rates 0"]);
    Ok(cmd)
}
pub(super) async fn refresh(text: &str, offline: bool) -> &'static str {
    if !currency(text) || fresh() || !safe(text) {
        return "";
    }
    if offline {
        return "\nUsing the existing exchange rates offline.";
    }
    let Ok(mut cmd) = qalc() else { return "" };
    let Ok(_permit) = REFRESH.try_acquire() else {
        return "\nAn exchange rate update is pending.";
    };
    if process::run(cmd.args(["-e", "1"]), &[], 16384, 60)
        .await
        .is_ok_and(|v| v.success)
        && fresh()
    {
        ""
    } else {
        "\nNewer exchange rates could not be fetched."
    }
}
fn degrees(unit: &str) -> &str {
    match unit.to_ascii_lowercase().as_str() {
        "c" | "celsius" | "°c" => "°C",
        "f" | "fahrenheit" | "°f" => "°F",
        "k" | "kelvin" => "K",
        _ => unit,
    }
}
fn money(n: f64) -> String {
    let plain = format!("{:.2}", n.abs());
    let (whole, decimals) = plain.split_once('.').unwrap_or((&plain, "00"));
    let mut result = String::new();
    if n < 0. {
        result.push('-')
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            result.push(',')
        }
        result.push(c);
    }
    format!("{result}.{decimals}")
}

pub(super) async fn convert(text: &str) -> Option<(String, String)> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(-?[0-9.,]+)\s*([a-z°µ/²³ ]{1,30}?) +(?:to|in|as) +([a-z°µ/²³ ]{1,30}?)$")
            .unwrap()
    });
    let m = RE.captures(text.trim())?;
    let n = m[1].replace(',', "");
    if !n.parse::<f64>().ok()?.is_finite() {
        return None;
    }
    let (source, target) = (degrees(m[2].trim()), degrees(m[3].trim()));
    let temp = |s: &str| matches!(s, "K" | "°F" | "°C");
    if temp(source) != temp(target) || source.is_empty() || target.is_empty() {
        return None;
    }
    let expression = if temp(source) {
        format!("{n} {source} to {target}")
    } else {
        format!("({n} {source})/(1 {target})")
    };
    let _permit = CALCULATORS.try_acquire().ok()?;
    let out = process::run(
        qalc().ok()?.args(["-t", "-m", "1600", "--", &expression]),
        &[],
        4096,
        2,
    )
    .await
    .ok()?;
    if !out.success || String::from_utf8_lossy(&out.stderr).contains("error:") {
        return None;
    }
    let result = std::str::from_utf8(&out.stdout).ok()?.trim();
    let amount = if temp(source) {
        result.strip_suffix(target)?.trim()
    } else {
        result
    };
    let value = amount.replace('−', "-").parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    let (amount, detail) = if currency(text) {
        (money(value), format!("{text} · {}", rates_date()))
    } else {
        (amount.to_owned(), text.to_owned())
    };
    Some((format!("{amount} {target}"), detail))
}

// qalc also has interactive commands and file functions. Only accept math
// notation, unit names and known, side-effect-free function calls here.
fn safe(text: &str) -> bool {
    if text.is_empty()
        || text.starts_with('-')
            && !text[1..].starts_with(|c: char| c.is_ascii_digit() || matches!(c, '(' | '.'))
        || !text
            .chars()
            .all(|c| c.is_alphanumeric() || " .,+-*/^()%![]°µ²³×÷−√$€£¥₹₩₽₺₪₫฿₴₦₱".contains(c))
    {
        return false;
    }
    let lower = text.to_lowercase();
    for token in lower.split(|c: char| !c.is_alphabetic()) {
        if matches!(
            token,
            "save"
                | "load"
                | "import"
                | "export"
                | "plot"
                | "delete"
                | "set"
                | "store"
                | "execute"
                | "update"
                | "csv"
                | "write"
                | "print"
                | "command"
                | "function"
                | "variable"
                | "stack"
                | "quit"
                | "exit"
                | "exchange"
                | "file"
                | "shell"
        ) {
            return false;
        }
    }
    static CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z]+[0-9]*)\s*\(").unwrap());
    CALL.captures_iter(&lower).all(|m| {
        matches!(
            &m[1],
            "sin"
                | "cos"
                | "tan"
                | "asin"
                | "acos"
                | "atan"
                | "atan2"
                | "sinh"
                | "cosh"
                | "tanh"
                | "ln"
                | "log"
                | "log10"
                | "exp"
                | "sqrt"
                | "root"
                | "cbrt"
                | "round"
                | "abs"
                | "ceil"
                | "floor"
                | "trunc"
                | "min"
                | "max"
                | "mean"
                | "median"
                | "mode"
                | "variance"
                | "stddev"
                | "sum"
                | "product"
                | "gcd"
                | "lcm"
                | "factorial"
                | "binomial"
                | "mod"
                | "rem"
                | "percentile"
                | "base"
                | "bin"
                | "hex"
                | "oct"
                | "factor"
                | "solve"
                | "integrate"
                | "diff"
        )
    })
}
pub(super) async fn evaluate(text: &str) -> Result<String> {
    if !safe(text) {
        return Err(Fault::invalid(
            "Use a mathematical expression or unit conversion.",
        ));
    }
    let _permit = CALCULATORS
        .try_acquire()
        .map_err(|_| Fault::failed("The calculator is busy."))?;
    let mut cmd = qalc()?;
    let money = currency(text);
    cmd.args(["-s", "precision 16"]);
    if money {
        cmd.args(["-s", "min decimals 2", "-s", "max decimals 2"]);
    }
    let out = process::run(cmd.args(["-m", "3000", "--", text]), &[], 65536, 5).await?;
    let lines = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let mut answer = None;
    let mut warnings = String::new();
    for line in lines.lines().map(str::trim).filter(|v| !v.is_empty()) {
        if line.starts_with("error:") {
            return Err(Fault::invalid(line));
        }
        if line.starts_with("warning:") {
            if !line.contains("since the exchange rates") {
                warnings.push_str(&format!("\n{line}"))
            }
        } else {
            answer = Some(line)
        }
    }
    let final_line = answer
        .filter(|_| out.success)
        .ok_or_else(|| Fault::failed("The calculator returned no result."))?;
    let mut result = if let Some((reading, v)) = final_line
        .split_once(" = ")
        .or_else(|| final_line.split_once(" ≈ "))
    {
        if !warnings.is_empty() && reading.replace(' ', "") == v.replace(' ', "") {
            return Err(Fault::invalid(warnings.trim()));
        }
        let sign = if final_line.contains(" ≈ ") {
            "≈ "
        } else {
            ""
        };
        format!(
            "Result: {sign}{v}\nqalc read it as: {reading}. If that is not what was meant, rephrase it."
        )
    } else {
        format!("Result: {final_line}")
    };
    result.push_str(&warnings);
    if money {
        result.push_str(&format!("\n{}.", rates_date()))
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inputs() {
        assert_eq!(money(-12043.756), "-12,043.76");
        assert!(currency("100USD to EUR"));
        for q in [
            "-f /etc/passwd",
            "plot(1)",
            "load(x)",
            "save(0, x)",
            "3 + 4\ncommand",
            "foo(1)",
            "--list-functions",
        ] {
            assert!(!safe(q), "{q}")
        }
    }
    #[tokio::test]
    async fn installed_calculator() {
        if qalc().is_err() {
            return;
        }
        for (text, want) in [
            ("5 km to miles", "3.106855961 miles"),
            ("100 F in C", "37.77777778 °C"),
            ("3 GB to MB", "3000 MB"),
        ] {
            assert_eq!(convert(text).await.unwrap().0, want)
        }
        assert!(convert("5 km to kg").await.is_none());
        assert!(convert("5 apples to pears").await.is_none());
        assert!(
            evaluate("mean(3, 5, 10)")
                .await
                .unwrap()
                .starts_with("Result: 6\n")
        );
        assert!(evaluate("1/0").await.is_err())
    }
}
