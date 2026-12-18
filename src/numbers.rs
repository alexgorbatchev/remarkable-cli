//! Flag value syntax shared by every numeric and boolean option.

/// Parses a signed integer in decimal, `0x`, `0o`, `0b` or leading-zero octal,
/// with underscores between digits of a prefixed number.
pub fn integer(value: &str) -> Result<i64, String> {
    let invalid = || format!("invalid integer {value:?}");
    let (negative, digits) = match value.as_bytes().first() {
        Some(b'-') => (true, &value[1..]),
        Some(b'+') => (false, &value[1..]),
        _ => (false, value),
    };
    let lower = digits.to_ascii_lowercase();
    let (radix, body) = match lower.get(..2) {
        Some("0x") => (16, &lower[2..]),
        Some("0b") => (2, &lower[2..]),
        Some("0o") => (8, &lower[2..]),
        _ if lower.len() > 1 && lower.starts_with('0') => (8, &lower[1..]),
        _ => (10, lower.as_str()),
    };
    if body.is_empty()
        || body.ends_with('_')
        || body.contains("__")
        || (radix == 10 && body.contains('_'))
        || !body.chars().all(|c| c == '_' || c.is_digit(radix))
    {
        return Err(invalid());
    }
    let sign = if negative { "-" } else { "" };
    i64::from_str_radix(&format!("{sign}{}", body.replace('_', "")), radix).map_err(|_| invalid())
}

/// Parses an unsigned 64-bit integer using the same radix rules as [`integer`].
pub fn unsigned(value: &str) -> Result<u64, String> {
    let invalid = || format!("invalid unsigned integer {value:?}");
    let digits = match value.as_bytes().first() {
        Some(b'+') => &value[1..],
        Some(b'-') => return Err(invalid()),
        _ => value,
    };
    let lower = digits.to_ascii_lowercase();
    let (radix, body) = match lower.get(..2) {
        Some("0x") => (16, &lower[2..]),
        Some("0b") => (2, &lower[2..]),
        Some("0o") => (8, &lower[2..]),
        _ if lower.len() > 1 && lower.starts_with('0') => (8, &lower[1..]),
        _ => (10, lower.as_str()),
    };
    if body.is_empty()
        || body.ends_with('_')
        || body.contains("__")
        || (radix == 10 && body.contains('_'))
        || !body.chars().all(|c| c == '_' || c.is_digit(radix))
    {
        return Err(invalid());
    }
    u64::from_str_radix(&body.replace('_', ""), radix).map_err(|_| invalid())
}

/// An integer narrowed to the range rendering accepts.
pub fn dpi(value: &str) -> Result<i32, String> {
    Ok(integer(value)?.clamp(i32::MIN.into(), i32::MAX.into()) as i32)
}

pub fn float(value: &str) -> Result<f64, String> {
    value
        .parse()
        .map_err(|_| format!("invalid number {value:?}"))
}

pub fn boolean(value: &str) -> Result<bool, String> {
    match value {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
        _ => Err(format!("invalid boolean {value:?}")),
    }
}
