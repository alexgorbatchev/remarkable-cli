use crate::error::{Result, message};
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Value, value::RawValue};
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
};
pub type Object = BTreeMap<String, Box<RawValue>>;
struct Checked;
impl<'de> Deserialize<'de> for Checked {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        d.deserialize_any(CheckVisitor)
    }
}
struct CheckVisitor;
impl<'de> Visitor<'de> for CheckVisitor {
    type Value = Checked;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("one JSON value without duplicate keys")
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> std::result::Result<Checked, E> {
        Ok(Checked)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> std::result::Result<Checked, E> {
        Ok(Checked)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> std::result::Result<Checked, E> {
        Ok(Checked)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> std::result::Result<Checked, E> {
        Ok(Checked)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> std::result::Result<Checked, E> {
        Ok(Checked)
    }
    fn visit_unit<E: de::Error>(self) -> std::result::Result<Checked, E> {
        Ok(Checked)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Checked, A::Error> {
        while seq.next_element::<Checked>()?.is_some() {}
        Ok(Checked)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Checked, A::Error> {
        let mut seen = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(de::Error::custom(format!("duplicate JSON key {key:?}")));
            }
            map.next_value::<Checked>()?;
        }
        Ok(Checked)
    }
}
pub fn validate(data: &[u8]) -> Result<()> {
    std::str::from_utf8(data).map_err(|_| message("JSON contains invalid UTF-8"))?;
    let mut d = serde_json::Deserializer::from_slice(data);
    Checked::deserialize(&mut d)?;
    d.end()?;
    Ok(())
}
pub fn decode<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T> {
    validate(data)?;
    Ok(serde_json::from_slice(data)?)
}
/// Encodes a document file without whitespace, including inside raw values.
pub fn compact(value: &impl serde::Serialize) -> Result<Vec<u8>> {
    let text = serde_json::to_string(value)?;
    let mut compact = String::with_capacity(text.len());
    let (mut quoted, mut escaped) = (false, false);
    for ch in text.chars() {
        if quoted {
            quoted = escaped || ch != '"';
            escaped = !escaped && ch == '\\';
        } else if ch.is_ascii_whitespace() {
            continue;
        } else {
            quoted = ch == '"';
        }
        compact.push(ch);
    }
    Ok(escape(&compact).into_bytes())
}
/// Encodes a readable file indented by two spaces and ending in a newline.
pub fn pretty(value: &impl serde::Serialize) -> Result<Vec<u8>> {
    let mut text = escape(&serde_json::to_string_pretty(value)?);
    text.push('\n');
    Ok(text.into_bytes())
}
/// Escapes the characters that are unsafe in HTML; JSON only has them in strings.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                escaped.push_str(&format!("\\u{:04x}", u32::from(ch)));
            }
            ch => escaped.push(ch),
        }
    }
    escaped
}
pub fn object(data: &[u8]) -> Result<Object> {
    decode(data)
}
pub fn raw(value: &impl serde::Serialize) -> Result<Box<RawValue>> {
    Ok(serde_json::value::to_raw_value(value)?)
}
pub fn value(fields: &Object, key: &str) -> Result<Value> {
    fields
        .get(key)
        .map_or(Ok(Value::Null), |v| Ok(serde_json::from_str(v.get())?))
}
pub fn same(a: &RawValue, b: &RawValue) -> bool {
    let (a, b) = (a.get().trim(), b.get().trim());
    match (a.as_bytes().first(), b.as_bytes().first()) {
        (Some(b'{'), Some(b'{')) => {
            let (Ok(a), Ok(b)) = (
                serde_json::from_str::<Object>(a),
                serde_json::from_str::<Object>(b),
            ) else {
                return false;
            };
            a.len() == b.len() && a.iter().all(|(k, a)| b.get(k).is_some_and(|b| same(a, b)))
        }
        (Some(b'['), Some(b'[')) => {
            let (Ok(a), Ok(b)) = (
                serde_json::from_str::<Vec<Box<RawValue>>>(a),
                serde_json::from_str::<Vec<Box<RawValue>>>(b),
            ) else {
                return false;
            };
            a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| same(a, b))
        }
        (Some(b'"'), Some(b'"')) => {
            let (Ok(a), Ok(b)) = (
                serde_json::from_str::<String>(a),
                serde_json::from_str::<String>(b),
            ) else {
                return false;
            };
            a == b
        }
        (Some(b'-' | b'0'..=b'9'), Some(b'-' | b'0'..=b'9')) => decimal(a) == decimal(b),
        (Some(b't' | b'f' | b'n'), Some(b't' | b'f' | b'n')) => a == b,
        _ => false,
    }
}
fn decimal(text: &str) -> (String, num_bigint::BigInt) {
    let lower = text.to_ascii_lowercase();
    let (mantissa, exponent) = lower.split_once('e').unwrap_or((&lower, "0"));
    let mut exponent = exponent
        .parse::<num_bigint::BigInt>()
        .expect("validated JSON exponent");
    let negative = mantissa.starts_with('-');
    let mantissa = mantissa.trim_start_matches('-');
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let joined = format!("{integer}{fraction}");
    let digits = joined.trim_start_matches('0');
    if digits.is_empty() {
        return ("0".into(), 0.into());
    }
    let coefficient = digits.trim_end_matches('0');
    exponent -= num_bigint::BigInt::from(fraction.len());
    exponent += num_bigint::BigInt::from(digits.len() - coefficient.len());
    (
        format!("{}{coefficient}", if negative { "-" } else { "" }),
        exponent,
    )
}
pub fn page_ids(fields: &Object) -> Result<Vec<String>> {
    let legacy: Vec<String> = match value(fields, "pages")? {
        Value::Null => Vec::new(),
        v => serde_json::from_value(v)?,
    };
    let mut ids = legacy.clone();
    if let Some(cpages) = fields.get("cPages") {
        let object = object(cpages.get().as_bytes())?;
        let rows: Vec<Object> = decode(
            object
                .get("pages")
                .ok_or_else(|| message("missing cPages.pages"))?
                .get()
                .as_bytes(),
        )?;
        if !rows.is_empty() {
            ids = Vec::new();
            for row in rows {
                let id: String = serde_json::from_value(value(&row, "id")?)?;
                if let Some(deleted) = row.get("deleted") {
                    let deleted = object_fn(deleted.get().as_bytes())?;
                    let v: i64 = serde_json::from_value(value(&deleted, "value")?)?;
                    if v != 0 {
                        return Err(message("native page is deleted or incompatible"));
                    }
                }
                ids.push(id);
            }
            if !legacy.is_empty() && legacy != ids {
                return Err(message("native page schemas disagree"));
            }
        }
    }
    let count: i64 = match fields.get("pageCount") {
        None => 0,
        Some(raw) => serde_json::from_str(raw.get())?,
    };
    if count < 0 {
        return Err(message("invalid pageCount"));
    }
    crate::library::complete_page_ids(ids, count)
}
fn object_fn(data: &[u8]) -> Result<Object> {
    object(data)
}
