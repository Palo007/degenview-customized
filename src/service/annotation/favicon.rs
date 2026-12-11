//! Favicons for the sources of a news note: each one is fetched from the source's own site
//! (`https://<host>/favicon.ico`, else the page's own `<link rel="icon">` on that same host), never
//! from a third-party icon service. The request follows the app's proxy setting, takes at most a
//! few seconds, follows one redirect to the same site at most, and reads at most [`MAX_ICON_BYTES`].
//! What comes back is decoded (PNG, ICO or JPEG), scaled to a small square and re-encoded as a PNG,
//! so nothing a site sent is kept or shown as it was. Icons are cached on disk (the shared image
//! cache, one file per host) and in memory; a site with no usable icon is remembered for the
//! session and its badge shows the site's first letter instead.

use crate::service::cache::disk::{self, Kind};
use crate::service::notify::Notify;
use crate::service::work_queue;
use degenview_market_core::lock::lock;
use image::{ImageFormat, ImageReader, imageops};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// An icon, or a page, larger than this is not read. Real favicons are a few kilobytes.
pub const MAX_ICON_BYTES: usize = 64 * 1024;
/// How much of a page is read to look for its icon link.
const MAX_PAGE_BYTES: usize = 128 * 1024;
/// The side, in pixels, an icon is kept at.
pub const ICON_SIDE: u32 = 32;
/// The biggest side an icon may declare before decoding it is refused.
const MAX_DECODE_SIDE: u32 = 512;
const TIMEOUT: Duration = Duration::from_secs(5);

/// What is known of a host's icon.
#[derive(Clone, Debug)]
pub enum Icon {
    /// Being fetched.
    Loading,
    /// A small PNG.
    Ready(Arc<Vec<u8>>),
    /// None could be had: the badge shows the site's letter.
    Missing,
}

/// The name an icon is cached under: the digest of a fixed prefix and the lower-case host, so a
/// host can never name a path and the icon cache's own files cannot be mistaken for one.
pub fn cache_name(host: &str) -> String {
    disk::digest_name(&format!("favicon:{}", host.to_ascii_lowercase()))
}

/// The address an icon is first asked for.
pub fn icon_url(host: &str) -> String {
    format!("https://{host}/favicon.ico")
}

/// Whether `bytes` may be kept as an icon at all: not empty, not over [`MAX_ICON_BYTES`].
pub fn within_limit(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() <= MAX_ICON_BYTES
}

fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0, 0, 1, 0]) {
        Some(ImageFormat::Ico)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else {
        None
    }
}

/// An icon as it is kept: decoded, scaled to [`ICON_SIDE`] square and re-encoded as a PNG.
/// `None` for bytes over the limit, of another type (an SVG, a page), or damaged.
pub fn normalize(bytes: &[u8]) -> Option<Vec<u8>> {
    if !within_limit(bytes) {
        return None;
    }
    let format = format_of(bytes)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_SIDE);
    limits.max_image_height = Some(MAX_DECODE_SIDE);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?.to_rgba8();
    if decoded.width() == 0 || decoded.height() == 0 {
        return None;
    }
    let scaled = imageops::resize(
        &decoded,
        ICON_SIDE,
        ICON_SIDE,
        imageops::FilterType::Triangle,
    );
    let mut out = Cursor::new(Vec::new());
    scaled.write_to(&mut out, ImageFormat::Png).ok()?;
    let out = out.into_inner();
    (out.len() <= MAX_ICON_BYTES).then_some(out)
}

/// The icon address a page names, when it is on `host` itself: the first
/// `<link rel="icon" | "shortcut icon" | "apple-touch-icon">` with an `href`, made absolute.
/// An address on another host, or not https, is ignored.
pub fn page_icon_href(html: &str, host: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("<link") {
        let start = from + found;
        let end = lower[start..]
            .find('>')
            .map_or(lower.len(), |at| start + at);
        let tag = &html[start..end];
        let tag_lower = &lower[start..end];
        from = end.max(start + 5);
        let Some(rel) = attribute(tag, tag_lower, "rel") else {
            continue;
        };
        let rel = rel.to_ascii_lowercase();
        if !rel
            .split_whitespace()
            .any(|word| word == "icon" || word == "apple-touch-icon")
        {
            continue;
        }
        let Some(href) = attribute(tag, tag_lower, "href") else {
            continue;
        };
        if let Some(url) = absolute(&href, host) {
            return Some(url);
        }
    }
    None
}

/// The value of attribute `name` in a tag (quoted with either quote mark, or bare).
fn attribute(tag: &str, tag_lower: &str, name: &str) -> Option<String> {
    let mut search = 0;
    while let Some(at) = tag_lower[search..].find(name) {
        let start = search + at;
        search = start + name.len();
        let before_ok = start == 0 || tag_lower.as_bytes()[start - 1].is_ascii_whitespace();
        let rest = tag[search..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        if !before_ok {
            continue;
        }
        let rest = rest.trim_start();
        return match rest.chars().next()? {
            quote @ ('"' | '\'') => {
                let inner = &rest[1..];
                Some(inner[..inner.find(quote)?].to_owned())
            }
            _ => Some(rest.split_whitespace().next()?.to_owned()),
        };
    }
    None
}

/// `href` as an https address on `host` (or its www / bare twin), or `None`.
fn absolute(href: &str, host: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with("data:") || href.len() > 2_048 {
        return None;
    }
    let url = if let Some(rest) = href.strip_prefix("//") {
        format!("https://{rest}")
    } else if href.starts_with("https://") {
        href.to_owned()
    } else if href.starts_with('/') {
        format!("https://{host}{href}")
    } else if href.contains("://") || href.contains(':') {
        return None;
    } else {
        format!("https://{host}/{href}")
    };
    let clean = crate::model::annotation::news_note::clean_url(&url)?;
    let found = crate::model::annotation::news_note::host_of(&clean)?;
    same_site(&found, host).then_some(clean)
}

/// Whether two hosts are one site: equal, or equal but for a leading `www.`.
pub fn same_site(a: &str, b: &str) -> bool {
    let strip = |host: &str| host.trim_start_matches("www.").to_ascii_lowercase();
    strip(a) == strip(b)
}

fn agent(url: &str) -> ureq::Agent {
    crate::service::net::agent::for_url(url, |config| {
        config
            .timeout_global(Some(TIMEOUT))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .https_only(true)
            .user_agent("DegenView")
    })
}

/// The body of `url` (at most `limit` bytes), following one redirect to the same site.
fn get(url: &str, host: &str, limit: usize) -> Option<Vec<u8>> {
    let agent = agent(url);
    let mut target = url.to_owned();
    for _ in 0..2 {
        let mut response = agent.get(&target).call().ok()?;
        let status = response.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = response.headers().get("location")?.to_str().ok()?;
            target = absolute(location, host)?;
            continue;
        }
        if status != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        return (bytes.len() <= limit).then_some(bytes);
    }
    None
}

/// The icon of `host`, fetched now (blocking), normalized. `None` when the site has none.
pub fn fetch(host: &str) -> Option<Vec<u8>> {
    let direct = get(&icon_url(host), host, MAX_ICON_BYTES).and_then(|bytes| normalize(&bytes));
    if direct.is_some() {
        return direct;
    }
    let page = get(&format!("https://{host}/"), host, MAX_PAGE_BYTES)?;
    let href = page_icon_href(&String::from_utf8_lossy(&page), host)?;
    get(&href, host, MAX_ICON_BYTES).and_then(|bytes| normalize(&bytes))
}

fn slots() -> &'static Mutex<HashMap<String, Icon>> {
    static SLOTS: OnceLock<Mutex<HashMap<String, Icon>>> = OnceLock::new();
    SLOTS.get_or_init(Default::default)
}

/// What is known of `host`'s icon; the first ask starts the lookup (the disk cache, then the
/// site) and `repaint` is asked for a frame when it ends.
pub fn lookup(host: &str, repaint: &Notify) -> Icon {
    let host = host.to_ascii_lowercase();
    {
        let mut slots = lock(slots());
        if let Some(icon) = slots.get(&host) {
            return icon.clone();
        }
        // Tests never reach the network: a host nobody seeded has no icon.
        if cfg!(test) {
            slots.insert(host, Icon::Missing);
            return Icon::Missing;
        }
        slots.insert(host.clone(), Icon::Loading);
    }
    let repaint = repaint.clone();
    work_queue::IMAGES.submit(move || {
        let icon = resolve(&host);
        lock(slots()).insert(host, icon);
        repaint.notify();
    });
    Icon::Loading
}

/// Gives `host` an icon without any fetch, for the gallery's pictures.
#[cfg(test)]
pub fn seed(host: &str, icon: Icon) {
    lock(slots()).insert(host.to_ascii_lowercase(), icon);
}

fn resolve(host: &str) -> Icon {
    let cache = disk::global();
    let name = cache_name(host);
    if let Some(stored) = cache.read(Kind::Images, &name)
        && stored.age(std::time::SystemTime::now()) < disk::IMAGE_MAX_AGE
        && within_limit(&stored.bytes)
        && format_of(&stored.bytes) == Some(ImageFormat::Png)
    {
        return Icon::Ready(Arc::new(stored.bytes));
    }
    let generation = cache.generation();
    match fetch(host) {
        Some(png) => {
            cache.write(Kind::Images, &name, &png, generation);
            Icon::Ready(Arc::new(png))
        }
        None => Icon::Missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(side: u32) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(side, side, image::Rgba([200, 30, 30, 255]));
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn ico(side: u8) -> Vec<u8> {
        // A one-image ICO whose image is a PNG, as modern icons are.
        let data = png(u32::from(side));
        let mut out = vec![0, 0, 1, 0, 1, 0, side, side, 0, 0, 1, 0, 32, 0];
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(22u32.to_le_bytes());
        out.extend(data);
        out
    }

    #[test]
    fn the_cache_name_is_per_host_ignores_case_and_is_a_plain_file_name() {
        assert_eq!(cache_name("Example.com"), cache_name("example.com"));
        assert_ne!(cache_name("example.com"), cache_name("www.example.com"));
        let name = cache_name("../../etc/passwd");
        assert_eq!(name.len(), 64);
        assert!(name.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(cache_name("example.com"), disk::digest_name("example.com"));
        assert_eq!(icon_url("example.com"), "https://example.com/favicon.ico");
    }

    #[test]
    fn an_icon_over_the_size_limit_is_refused() {
        assert!(within_limit(&[1; MAX_ICON_BYTES]));
        assert!(!within_limit(&[1; MAX_ICON_BYTES + 1]));
        assert!(!within_limit(&[]));
        let mut big = png(16);
        big.resize(MAX_ICON_BYTES + 1, 0);
        assert!(normalize(&big).is_none());
    }

    #[test]
    fn a_png_and_an_ico_become_a_small_png_square() {
        for bytes in [png(16), png(128), ico(16)] {
            let kept = normalize(&bytes).expect("decodes");
            assert_eq!(format_of(&kept), Some(ImageFormat::Png));
            let image = image::load_from_memory(&kept).unwrap();
            assert_eq!((image.width(), image.height()), (ICON_SIDE, ICON_SIDE));
        }
    }

    #[test]
    fn what_is_not_an_icon_is_refused() {
        assert!(normalize(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
        assert!(normalize(b"<html><body>Not found</body></html>").is_none());
        assert!(normalize(&png(16)[..20]).is_none());
        assert!(normalize(&[0, 0, 1, 0, 1, 0, 16, 16]).is_none());
    }

    #[test]
    fn a_page_names_its_icon_only_on_its_own_site() {
        let page = r#"<html><head><link rel="stylesheet" href="/a.css">
            <link rel="shortcut icon" type="image/png" href="/static/fav.png"></head>"#;
        assert_eq!(
            page_icon_href(page, "example.com").as_deref(),
            Some("https://example.com/static/fav.png")
        );
        let other = r#"<link rel='icon' href='https://cdn.tracker.net/i.png'>"#;
        assert_eq!(page_icon_href(other, "example.com"), None);
        let same = r#"<LINK REL="ICON" HREF="https://www.example.com/i.ico">"#;
        assert_eq!(
            page_icon_href(same, "example.com").as_deref(),
            Some("https://www.example.com/i.ico")
        );
        let data = r#"<link rel="icon" href="data:image/png;base64,AAAA">"#;
        assert_eq!(page_icon_href(data, "example.com"), None);
        let http = r#"<link rel="icon" href="http://example.com/i.ico">"#;
        assert_eq!(page_icon_href(http, "example.com"), None);
        let relative = r#"<link rel="icon" href="favicon-32.png">"#;
        assert_eq!(
            page_icon_href(relative, "example.com").as_deref(),
            Some("https://example.com/favicon-32.png")
        );
        assert_eq!(page_icon_href("<p>no head</p>", "example.com"), None);
    }

    #[test]
    fn a_missing_icon_falls_back_to_the_letter_of_the_site() {
        use crate::model::annotation::news_note::badge_letter;
        assert_eq!(badge_letter("Reuters"), 'R');
        assert_eq!(badge_letter("www.ft.com"), 'F');
    }

    #[test]
    #[ignore = "uses the network"]
    fn live_a_real_site_gives_an_icon() {
        let png = fetch("www.reuters.com").or_else(|| fetch("en.wikipedia.org"));
        assert!(png.is_some_and(|bytes| normalize(&bytes).is_some()));
    }
}
