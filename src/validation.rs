use std::path::Path;

pub fn nonempty(value: &str) -> std::result::Result<String, String> {
    if value.is_empty() {
        Err("path must not be empty".into())
    } else {
        Ok(value.into())
    }
}
pub fn uuid(value: &str) -> std::result::Result<String, String> {
    if value.len() == 36
        && [8, 13, 18, 23].iter().all(|i| value.as_bytes()[*i] == b'-')
        && uuid::Uuid::parse_str(value).is_ok()
    {
        Ok(value.into())
    } else {
        Err("document identity must be a UUID".into())
    }
}
pub fn folder(value: &str) -> std::result::Result<String, String> {
    if value.is_empty() {
        Ok(String::new())
    } else {
        uuid(value)
    }
}
pub fn title(value: &str) -> std::result::Result<String, String> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        Err("upload title must be nonempty and contain no control characters".into())
    } else {
        Ok(value.into())
    }
}
pub fn evidence(value: &str) -> std::result::Result<String, String> {
    if value.is_empty() {
        Err("upload evidence path is required".into())
    } else {
        Ok(value.into())
    }
}
pub fn query(value: &str) -> std::result::Result<String, String> {
    if value.trim().is_empty() {
        Err("query must not be empty or only whitespace".into())
    } else {
        Ok(value.into())
    }
}
pub fn pairing_code(value: &str) -> std::result::Result<String, String> {
    let value = value.trim();
    if value.len() == 8 {
        Ok(value.into())
    } else {
        Err(format!(
            "pairing code must be exactly 8 characters (got {})",
            value.len()
        ))
    }
}
pub fn cat_format(value: &str) -> std::result::Result<String, String> {
    let value = value.trim().to_ascii_lowercase();
    if ["pdf", "text", "rm", "svg"].contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(format!(
            "unsupported format {value:?} (choose from: pdf, text, rm, svg)"
        ))
    }
}
pub fn sync_format(value: &str) -> std::result::Result<String, String> {
    if value.is_empty() {
        Ok("png".into())
    } else if ["png", "svg", "rm"].contains(&value) {
        Ok(value.into())
    } else {
        Err(format!(
            "unsupported format {value:?} (choose from: png, svg, rm)"
        ))
    }
}
pub fn index(value: &str) -> std::result::Result<usize, String> {
    match usize::try_from(crate::numbers::integer(value)?) {
        Ok(index) => Ok(index),
        Err(_) => Err("page index must be 0 or greater".into()),
    }
}
pub fn page_count(value: &str) -> std::result::Result<usize, String> {
    let count = crate::numbers::integer(value)?;
    if (1..=816).contains(&count) {
        Ok(count as usize)
    } else {
        Err("page count must be between 1 and 816".into())
    }
}
pub fn orientation(value: &str) -> std::result::Result<String, String> {
    let value = value.trim().to_ascii_lowercase();
    if ["portrait", "landscape"].contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(format!(
            "unsupported orientation {value:?} (choose from: portrait, landscape)"
        ))
    }
}
pub fn template(value: &str) -> std::result::Result<String, String> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        Err("template must be nonempty and contain no control characters".into())
    } else {
        Ok(value.into())
    }
}
pub fn layer_name(value: &str) -> std::result::Result<String, String> {
    if value.is_empty() {
        Err("layer name must not be empty".into())
    } else {
        Ok(value.into())
    }
}
pub fn positive_dpi(value: &str) -> std::result::Result<i32, String> {
    let parsed = crate::numbers::integer(value)?;
    if (1..=i64::from(i32::MAX)).contains(&parsed) {
        Ok(parsed as i32)
    } else {
        Err("DPI must be a positive integer".into())
    }
}
pub fn positive_count(value: &str) -> std::result::Result<usize, String> {
    let parsed = crate::numbers::integer(value)?;
    if parsed >= 1 {
        usize::try_from(parsed).map_err(|_| "limit must be a positive integer".into())
    } else {
        Err("limit must be 1 or greater".into())
    }
}
pub fn seed(value: &str) -> std::result::Result<u64, String> {
    crate::numbers::unsigned(value)
}
pub fn crop(value: &str) -> std::result::Result<remarkable_render::CropRegion, String> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() != 4 {
        return Err(format!("crop must be formatted as x,y,w,h (got {value:?})"));
    }
    let mut values = [0.0_f64; 4];
    for (slot, part) in values.iter_mut().zip(parts) {
        let parsed = crate::numbers::float(part.trim())?;
        if !parsed.is_finite() {
            return Err("crop coordinates must be finite numbers".into());
        }
        *slot = parsed;
    }
    let [x, y, width, height] = values;
    if width <= 0.0 || height <= 0.0 {
        return Err("crop width and height must be positive".into());
    }
    Ok(remarkable_render::CropRegion::Coordinates {
        x,
        y,
        width,
        height,
    })
}
/// The directory name `doc sync` exports a document into.
pub fn document_dir(title: &str, id: &str) -> std::result::Result<String, String> {
    let value = title.replace(['/', '\\'], "-").trim().to_string();
    if value.is_empty() || value == "." || value == ".." || value.contains('\0') || !local(&value) {
        return Err(format!(
            "document {id:?} has an invalid output directory name {title:?}"
        ));
    }
    Ok(value)
}
/// Windows names a device or drive with some file names.
fn local(name: &str) -> bool {
    if !cfg!(windows) {
        return true;
    }
    let stem = name.split(['.', ' ']).next().unwrap_or_default();
    let stem = stem.to_ascii_uppercase();
    let numbered = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| n.chars().count() == 1 && "123456789\u{b9}\u{b2}\u{b3}".contains(n));
    !(name.contains(':') || numbered || ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()))
}
pub fn safe_native_path(value: &str) -> bool {
    !value.is_empty()
        && !value.contains(['\\', '\0', '\r', '\n', ':'])
        && !Path::new(value).is_absolute()
        && value
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}
