use std::io::{Cursor, Read};
use std::net::IpAddr;
use std::time::Duration;

use image::ImageFormat;
use image::imageops::FilterType;
use pasting_domain::{DomainError, DomainResult};
use reqwest::Url;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;

const MAX_HTML_BYTES: u64 = 256 * 1024;
const MAX_OG_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_FAVICON_BYTES: u64 = 512 * 1024;
const MAX_OG_WIDTH: u32 = 720;
const MAX_OG_HEIGHT: u32 = 480;
const FAVICON_SIZE: u32 = 32;

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                          (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Fetched `OpenGraph` metadata and normalized PNG preview assets for a copied URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchedLinkPreview {
    pub title: Option<String>,
    pub description: Option<String>,
    pub favicon_png: Option<Vec<u8>>,
    pub og_image_png: Option<Vec<u8>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedHtmlMeta {
    title: Option<String>,
    description: Option<String>,
    og_image_url: Option<String>,
    favicon_url: Option<String>,
}

/// Validates that `raw_url` is a public `http://` or `https://` URL (SSRF protection).
pub fn validate_public_http_url(raw_url: &str) -> DomainResult<Url> {
    let url = Url::parse(raw_url.trim())
        .map_err(|err| DomainError::Validation(format!("invalid URL: {err}")))?;

    if !matches!(url.scheme(), "http" | "https") {
        return Err(DomainError::Validation(
            "only http and https URLs are supported for previews".into(),
        ));
    }

    let Some(host) = url.host_str() else {
        return Err(DomainError::Validation("URL missing host".into()));
    };

    let lower = host.to_ascii_lowercase();
    let tld = lower.rsplit('.').next().unwrap_or("");
    if lower == "localhost" || matches!(tld, "localhost" | "local" | "internal" | "lan") {
        return Err(DomainError::Validation(
            "private or local hostnames are blocked for link previews".into(),
        ));
    }

    if let Ok(ip) = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        && is_non_public_ip(ip)
    {
        return Err(DomainError::Validation(
            "private or loopback IP addresses are blocked for link previews".into(),
        ));
    }

    Ok(url)
}

const fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.is_multicast()
                // Carrier-grade NAT (100.64.0.0/10)
                || (octets[0] == 100 && (octets[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local (fc00::/7) and link-local (fe80::/10)
                || (seg0 & 0xfe00) == 0xfc00
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

/// Fetches `OpenGraph` metadata (`og:title`, `og:description`, `og:image`, and favicon)
/// for a public website URL and normalizes images to crisp PNGs.
pub fn fetch_link_preview(raw_url: &str) -> DomainResult<FetchedLinkPreview> {
    let url = validate_public_http_url(raw_url)?;

    let client = Client::builder()
        .timeout(Duration::from_secs(6))
        .redirect(Policy::limited(4))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|err| DomainError::Sync(format!("init link preview client: {err}")))?;

    let resp = client
        .get(url.clone())
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
        .send()
        .map_err(|err| DomainError::Sync(format!("fetch page metadata: {err}")))?;

    if !resp.status().is_success() {
        return Err(DomainError::Sync(format!(
            "page returned HTTP {}",
            resp.status()
        )));
    }

    let final_url = validate_public_http_url(resp.url().as_str())?;

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    // Direct image URL copied into clipboard
    if content_type.starts_with("image/") {
        let mut raw_bytes = Vec::new();
        resp.take(MAX_OG_IMAGE_BYTES)
            .read_to_end(&mut raw_bytes)
            .map_err(|err| DomainError::Sync(format!("read image URL bytes: {err}")))?;
        let png = normalize_preview_image(&raw_bytes, MAX_OG_WIDTH, MAX_OG_HEIGHT).ok();
        return Ok(FetchedLinkPreview {
            title: None,
            description: None,
            favicon_png: None,
            og_image_png: png,
        });
    }

    let mut html_bytes = Vec::new();
    resp.take(MAX_HTML_BYTES)
        .read_to_end(&mut html_bytes)
        .map_err(|err| DomainError::Sync(format!("read HTML head bytes: {err}")))?;
    let html = String::from_utf8_lossy(&html_bytes);

    let parsed = extract_html_metadata(&html, &final_url);

    let og_image_png = parsed
        .og_image_url
        .as_deref()
        .and_then(|img_url| fetch_and_normalize_image(&client, img_url, MAX_OG_IMAGE_BYTES, MAX_OG_WIDTH, MAX_OG_HEIGHT));

    let favicon_candidate = parsed.favicon_url.or_else(|| {
        final_url
            .join("/favicon.ico")
            .ok()
            .map(|u| u.to_string())
    });
    let favicon_png = favicon_candidate.as_deref().and_then(|icon_url| {
        fetch_and_normalize_image(&client, icon_url, MAX_FAVICON_BYTES, FAVICON_SIZE, FAVICON_SIZE)
    });

    Ok(FetchedLinkPreview {
        title: parsed.title,
        description: parsed.description,
        favicon_png,
        og_image_png,
    })
}

fn fetch_and_normalize_image(
    client: &Client,
    raw_url: &str,
    max_bytes: u64,
    max_w: u32,
    max_h: u32,
) -> Option<Vec<u8>> {
    let url = validate_public_http_url(raw_url).ok()?;
    let resp = client
        .get(url)
        .header(
            reqwest::header::ACCEPT,
            "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.5",
        )
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let _ = validate_public_http_url(resp.url().as_str()).ok()?;
    let mut bytes = Vec::new();
    resp.take(max_bytes).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() {
        return None;
    }
    normalize_preview_image(&bytes, max_w, max_h).ok()
}

/// Decodes JPEG/PNG/WebP bytes, downscales proportionally if larger than `(max_w, max_h)`,
/// and encodes as PNG for fast GPUI rendering.
pub fn normalize_preview_image(raw: &[u8], max_w: u32, max_h: u32) -> DomainResult<Vec<u8>> {
    let img = image::load_from_memory(raw)
        .map_err(|err| DomainError::Validation(format!("decode preview image: {err}")))?;
    let resized = if img.width() > max_w || img.height() > max_h {
        img.resize(max_w, max_h, FilterType::Triangle)
    } else {
        img
    };

    let mut out = Cursor::new(Vec::new());
    resized
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|err| DomainError::Storage(format!("encode preview PNG: {err}")))?;
    Ok(out.into_inner())
}

fn extract_html_metadata(html: &str, base_url: &Url) -> ParsedHtmlMeta {
    let mut og_title: Option<String> = None;
    let mut tw_title: Option<String> = None;
    let mut og_desc: Option<String> = None;
    let mut tw_desc: Option<String> = None;
    let mut std_desc: Option<String> = None;
    let mut og_image_secure: Option<String> = None;
    let mut og_image: Option<String> = None;
    let mut tw_image: Option<String> = None;
    let mut apple_icon: Option<String> = None;
    let mut std_icon: Option<String> = None;

    for tag in iter_html_tags(html) {
        let lower_tag = tag.to_ascii_lowercase();
        if lower_tag.starts_with("<meta") && tag_name_boundary(&lower_tag, 5) {
            let key = get_attr(tag, "property")
                .or_else(|| get_attr(tag, "name"))
                .map(|s| s.trim().to_ascii_lowercase());
            let content = get_attr(tag, "content")
                .map(|s| clean_text(&decode_html_entities(&s)))
                .filter(|s| !s.is_empty());

            if let (Some(k), Some(val)) = (key, content) {
                match k.as_str() {
                    "og:title" if og_title.is_none() => og_title = Some(val),
                    "twitter:title" if tw_title.is_none() => tw_title = Some(val),
                    "og:description" if og_desc.is_none() => og_desc = Some(val),
                    "twitter:description" if tw_desc.is_none() => tw_desc = Some(val),
                    "description" if std_desc.is_none() => std_desc = Some(val),
                    "og:image:secure_url" if og_image_secure.is_none() => {
                        og_image_secure = resolve_url(base_url, &val);
                    }
                    "og:image" | "og:image:url" if og_image.is_none() => {
                        og_image = resolve_url(base_url, &val);
                    }
                    "twitter:image" | "twitter:image:src" if tw_image.is_none() => {
                        tw_image = resolve_url(base_url, &val);
                    }
                    _ => {}
                }
            }
        } else if lower_tag.starts_with("<link") && tag_name_boundary(&lower_tag, 5) {
            let rel = get_attr(tag, "rel").map(|s| s.to_ascii_lowercase());
            let href = get_attr(tag, "href")
                .map(|s| decode_html_entities(&s))
                .and_then(|s| resolve_url(base_url, &s));
            if let (Some(r), Some(url)) = (rel, href) {
                let tokens: Vec<&str> = r.split_whitespace().collect();
                if tokens.contains(&"apple-touch-icon") && apple_icon.is_none() {
                    apple_icon = Some(url);
                } else if tokens.contains(&"icon") && std_icon.is_none() {
                    std_icon = Some(url);
                }
            }
        }
    }

    let html_title = extract_title_tag(html);
    let title = og_title
        .or(tw_title)
        .or(html_title)
        .map(|s| truncate_chars(&s, 140));
    let description = og_desc
        .or(tw_desc)
        .or(std_desc)
        .map(|s| truncate_chars(&s, 220));

    ParsedHtmlMeta {
        title,
        description,
        og_image_url: og_image_secure.or(og_image).or(tw_image),
        favicon_url: apple_icon.or(std_icon),
    }
}

fn tag_name_boundary(lower: &str, name_len: usize) -> bool {
    lower
        .as_bytes()
        .get(name_len)
        .is_some_and(|b| b.is_ascii_whitespace() || *b == b'/' || *b == b'>')
}

fn iter_html_tags(html: &str) -> Vec<&str> {
    let mut tags = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i;
            i += 1;
            let mut in_quote: Option<u8> = None;
            while i < bytes.len() {
                let b = bytes[i];
                if let Some(q) = in_quote {
                    if b == q {
                        in_quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    in_quote = Some(b);
                } else if b == b'>' {
                    tags.push(&html[start..=i]);
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    tags
}

fn get_attr(tag: &str, attr_name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut i = 0;
    // Skip tag name (`<meta` / `<link`)
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
        i += 1;
    }

    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' {
            break;
        }

        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let name = &tag[name_start..i];

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }

        let value = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let val = &tag[val_start..i];
                if i < bytes.len() {
                    i += 1;
                }
                Some(val.to_string())
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                Some(tag[val_start..i].to_string())
            }
        } else {
            None
        };

        if name.eq_ignore_ascii_case(attr_name) {
            return value;
        }
    }

    None
}

fn extract_title_tag(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start_open = lower.find("<title")?;
    let after_open = lower[start_open..].find('>')? + start_open + 1;
    let end_close = lower[after_open..].find("</title>")? + after_open;
    let raw = &html[after_open..end_close];
    let cleaned = clean_text(&decode_html_entities(raw));
    (!cleaned.is_empty()).then_some(cleaned)
}

fn resolve_url(base: &Url, candidate: &str) -> Option<String> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() || trimmed.starts_with("data:") {
        return None;
    }
    base.join(trimmed).ok().map(|u| u.to_string())
}

fn clean_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';')
            && semi <= 10
        {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_public_urls_and_blocks_ssrf_targets() {
        assert!(validate_public_http_url("https://br.pinterest.com/pin/1086986060089969292/").is_ok());
        assert!(validate_public_http_url("https://github.com/VerstandTech/pasting").is_ok());

        assert!(validate_public_http_url("http://localhost:8080/secret").is_err());
        assert!(validate_public_http_url("http://127.0.0.1/admin").is_err());
        assert!(validate_public_http_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_public_http_url("http://10.0.0.5/internal").is_err());
        assert!(validate_public_http_url("http://192.168.1.1/router").is_err());
        assert!(validate_public_http_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn extracts_opengraph_title_description_image_and_favicon_with_entity_decoding() {
        let html = r#"<!doctype html>
        <html>
          <head>
            <title>Fallback Title</title>
            <meta property="og:title" content="Minimal Dashboard &amp; UI Inspiration &#39;26" />
            <meta property="og:description" content="Clean dark mode &quot;Obsidian&quot; layout ideas." />
            <meta property="og:image" content="https://i.pinimg.com/736x/ab/cd/ef/pin.jpg" />
            <link rel="apple-touch-icon" href="/static/apple-icon.png" />
          </head>
          <body></body>
        </html>"#;

        let base = Url::parse("https://br.pinterest.com/pin/1086986060089969292/").unwrap();
        let meta = extract_html_metadata(html, &base);

        assert_eq!(
            meta.title.as_deref(),
            Some("Minimal Dashboard & UI Inspiration '26")
        );
        assert_eq!(
            meta.description.as_deref(),
            Some("Clean dark mode \"Obsidian\" layout ideas.")
        );
        assert_eq!(
            meta.og_image_url.as_deref(),
            Some("https://i.pinimg.com/736x/ab/cd/ef/pin.jpg")
        );
        assert_eq!(
            meta.favicon_url.as_deref(),
            Some("https://br.pinterest.com/static/apple-icon.png")
        );
    }

    #[test]
    fn normalizes_and_downscales_preview_images_to_png() {
        let img = image::RgbaImage::from_pixel(1200, 800, image::Rgba([140, 240, 83, 255]));
        let mut raw_png = Cursor::new(Vec::new());
        img.write_to(&mut raw_png, ImageFormat::Png).unwrap();

        let normalized = normalize_preview_image(&raw_png.into_inner(), 720, 480).unwrap();
        let decoded = image::load_from_memory(&normalized).unwrap();
        assert_eq!(decoded.width(), 720);
        assert_eq!(decoded.height(), 480);
    }
}
