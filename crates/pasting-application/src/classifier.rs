use pasting_domain::{ClipPayload, ColorRgba};

/// Classifies copied plain text into Link, Color, Code, or `PlainText` for rich previews.
pub fn classify_text(raw: &str) -> ClipPayload {
    let trimmed = raw.trim();

    if let Some(rgba) = parse_color(trimmed) {
        return ClipPayload::Color {
            raw: trimmed.to_string(),
            rgba,
        };
    }

    if is_single_url(trimmed) {
        return ClipPayload::Link {
            url: trimmed.to_string(),
            title: None,
            description: None,
            favicon_blob_id: None,
            og_image_blob_id: None,
        };
    }

    let char_count = raw.chars().count();
    let line_count = raw.lines().count().max(1);

    if let Some(language) = detect_code_language(trimmed) {
        return ClipPayload::Code {
            text: raw.to_string(),
            language: Some(language.to_string()),
            char_count,
            line_count,
        };
    }

    ClipPayload::PlainText {
        text: raw.to_string(),
        char_count,
        line_count,
    }
}

fn is_single_url(trimmed: &str) -> bool {
    if trimmed.contains(char::is_whitespace) || trimmed.len() > 2048 {
        return false;
    }
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && (host.contains('.') || host.starts_with("localhost"))
}

fn parse_color(trimmed: &str) -> Option<ColorRgba> {
    parse_hex_color(trimmed).or_else(|| parse_rgb_color(trimmed))
}

fn parse_rgb_color(trimmed: &str) -> Option<ColorRgba> {
    let lower = trimmed.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split([',', ' ', '/'])
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let r: u8 = parts[0].parse().ok()?;
    let g: u8 = parts[1].parse().ok()?;
    let b: u8 = parts[2].parse().ok()?;
    let a: u8 = if parts.len() == 4 {
        let raw_a: f32 = parts[3].parse().ok()?;
        if !(0.0..=1.0).contains(&raw_a) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            (raw_a * 255.0).round() as u8
        }
    } else {
        255
    };
    Some(ColorRgba::new(r, g, b, a))
}

fn parse_hex_color(trimmed: &str) -> Option<ColorRgba> {
    let hex = trimmed.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }

    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(ColorRgba::new(r, g, b, 255))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(ColorRgba::new(r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(ColorRgba::new(r, g, b, a))
        }
        _ => None,
    }
}

fn detect_code_language(trimmed: &str) -> Option<&'static str> {
    // JSON object or array
    if ((trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']')))
        && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
    {
        return Some("json");
    }

    // Rust heuristics
    if trimmed.contains("pub fn ")
        || trimmed.contains("pub async fn ")
        || trimmed.contains("async fn ")
        || trimmed.contains("impl ")
        || trimmed.contains("let mut ")
        || trimmed.contains("Result<")
    {
        return Some("rust");
    }

    // TypeScript / JavaScript heuristics
    if trimmed.contains("export const ")
        || trimmed.contains("export function ")
        || trimmed.contains("interface ")
        || (trimmed.contains("const ") && trimmed.contains(" => "))
    {
        return Some("typescript");
    }

    // SQL heuristics
    let upper = trimmed.to_ascii_uppercase();
    if (upper.starts_with("SELECT ") && upper.contains(" FROM "))
        || upper.starts_with("CREATE TABLE ")
        || upper.starts_with("INSERT INTO ")
        || upper.starts_with("ALTER TABLE ")
    {
        return Some("sql");
    }

    // Shell command heuristics
    let first_word = trimmed.split_whitespace().next().unwrap_or("");
    if matches!(
        first_word,
        "cargo" | "git" | "docker" | "kubectl" | "curl" | "npm" | "pnpm" | "bun" | "brew"
    ) && !trimmed.contains('\n')
    {
        return Some("shell");
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use pasting_domain::ClipKind;

    #[test]
    fn classifies_urls_colors_code_and_plain_text() {
        assert_eq!(
            classify_text("https://linear.app/g2i-ai/issue/GHOUSE-16").kind(),
            ClipKind::Link
        );
        assert_eq!(classify_text("#6366F1").kind(), ClipKind::Color);
        assert_eq!(classify_text("rgb(140, 240, 83)").kind(), ClipKind::Color);
        assert_eq!(
            classify_text("pub async fn sync_deltas(&self) -> Result<()> { Ok(()) }").kind(),
            ClipKind::Code
        );
        assert_eq!(
            classify_text("cargo test --workspace --all-targets").kind(),
            ClipKind::Code
        );
        assert_eq!(
            classify_text("Just a normal note about tomorrow's meeting.").kind(),
            ClipKind::PlainText
        );
    }
}
