//! What a pasted URL or colour may be.

/// Reject dangerous URL schemes. `javascript:`/`vbscript:` are always rejected;
/// `data:` is rejected for links and allowed only for **raster** image data URIs
/// (`data:image/svg+xml` is excluded — SVG can carry `<script>`). Whitespace
/// (including embedded newlines/tabs) is stripped before the scheme check to defeat
/// `java\nscript:`-style obfuscation. Shared with the markdown ingress path.
pub(crate) fn is_safe_url(url: &str, allow_data_image: bool) -> bool {
    let normalized: String = url
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if normalized.starts_with("javascript:") || normalized.starts_with("vbscript:") {
        return false;
    }
    if normalized.starts_with("data:") {
        if !allow_data_image {
            return false;
        }
        return [
            "data:image/png",
            "data:image/jpeg",
            "data:image/jpg",
            "data:image/gif",
            "data:image/webp",
            "data:image/avif",
            "data:image/bmp",
        ]
        .iter()
        .any(|prefix| normalized.starts_with(prefix));
    }
    true
}

/// Whitelist for CSS color values accepted from pasted `style` attributes. Allows
/// only named colors (letters), hex (`#rgb`/`#rgba`/`#rrggbb`/`#rrggbbaa`), and the
/// numeric color functions `rgb()/rgba()/hsl()/hsla()`. Everything else — notably
/// `expression(...)`, `url(...)`, and anything carrying `;`/`@` — is rejected, so a
/// pasted color can never smuggle arbitrary CSS into the model or HTML copy-out.
pub(crate) fn is_safe_css_color(value: &str) -> bool {
    let v = value.trim();
    if v.is_empty() || v.len() > 64 {
        return false;
    }
    if let Some(hex) = v.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if let Some(open) = v.find('(') {
        let name = v[..open].trim().to_ascii_lowercase();
        if !matches!(name.as_str(), "rgb" | "rgba" | "hsl" | "hsla") || !v.ends_with(')') {
            return false;
        }
        let args = &v[open + 1..v.len() - 1];
        return args
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b',' | b'%' | b' ' | b'/'));
    }
    v.bytes().all(|b| b.is_ascii_alphabetic())
}
