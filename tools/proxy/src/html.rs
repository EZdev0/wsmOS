//! HTML and CSS rewriting.
//!
//! This is deliberately a small, conservative rewriter, not a full HTML
//! parser. It removes active content and makes every fetchable reference
//! absolute so the wsmOS document engine can resolve it through this proxy.

use url::Url;

const URL_ATTRIBUTES: &[&str] = &[
    "href",
    "src",
    "poster",
    "action",
    "formaction",
    "background",
    "cite",
    "data",
    "xlink:href",
];
const SRCSET_ATTRIBUTES: &[&str] = &["srcset", "imagesrcset"];

/// Rewrite a whole HTML document against `page_url`.
pub fn rewrite_html(html: &str, page_url: &Url) -> String {
    let base = document_base(html, page_url);
    let without_scripts = remove_scripts(html);
    rewrite_tags(&without_scripts, &base)
}

/// Rewrite CSS `url(...)` references against `base`.
pub fn rewrite_css(css: &str, base: &Url) -> String {
    let mut out = String::with_capacity(css.len());
    let mut cursor = 0;
    let lower = css.to_ascii_lowercase();
    while let Some(relative) = lower[cursor..].find("url(") {
        let start = cursor + relative;
        out.push_str(&css[cursor..start]);
        out.push_str("url(");
        let value_start = start + 4;
        let Some(end) = find_css_value_end(css, value_start) else {
            // Unclosed url(): leave the rest untouched rather than guessing.
            out.push_str(&css[value_start..]);
            return out;
        };
        let raw = &css[value_start..end];
        out.push_str(&rewrite_css_value(raw, base));
        out.push(')');
        cursor = end + 1;
    }
    out.push_str(&css[cursor..]);
    out
}

fn find_css_value_end(css: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, character) in css[start..].char_indices() {
        match (quote, character) {
            (None, '"') | (None, '\'') => quote = Some(character),
            (Some(active), current) if active == current => quote = None,
            (None, ')') => return Some(start + offset),
            _ => {}
        }
    }
    None
}

fn rewrite_css_value(raw: &str, base: &Url) -> String {
    let trimmed = raw.trim();
    let unquoted = trim_css_quotes(trimmed);
    match rewrite_reference(unquoted, base) {
        Reference::Keep(value) => format!("\"{value}\""),
        Reference::Drop => "\"\"".to_string(),
    }
}

fn trim_css_quotes(value: &str) -> &str {
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        if (bytes[0] == b'"' && bytes[value.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[value.len() - 1] == b'\'')
        {
            return &value[1..value.len() - 1];
        }
    }
    value
}

/// Find a document-level `<base href>` before rewriting. The browser engine
/// does not implement `<base>`, so its effect is applied here instead.
fn document_base(html: &str, page_url: &Url) -> Url {
    let lower = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(relative) = lower[cursor..].find("<base") {
        let start = cursor + relative;
        let after = start + 5;
        if lower
            .as_bytes()
            .get(after)
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        {
            cursor = after;
            continue;
        }
        let Some(end) = find_tag_end(html, start) else {
            break;
        };
        let tag = &html[start..end];
        if let Some(value) = attribute_value(tag, "href") {
            let value = decode_entities(value);
            if let Ok(joined) = page_url.join(value.trim()) {
                if matches!(joined.scheme(), "http" | "https") {
                    return joined;
                }
            }
        }
        cursor = end;
    }
    page_url.clone()
}

fn remove_scripts(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0;
    while cursor < html.len() {
        let Some(relative) = html[cursor..].find('<') else {
            out.push_str(&html[cursor..]);
            break;
        };
        let start = cursor + relative;
        out.push_str(&html[cursor..start]);

        // Comments are copied as a unit; a <script> inside a comment is text.
        if html[start..].starts_with("<!--") {
            match html[start + 4..].find("-->") {
                Some(close) => {
                    let end = start + 4 + close + 3;
                    out.push_str(&html[start..end]);
                    cursor = end;
                }
                None => {
                    out.push_str(&html[start..]);
                    break;
                }
            }
            continue;
        }

        let Some(end) = find_tag_end(html, start) else {
            out.push_str(&html[start..]);
            break;
        };
        let tag = &html[start..=end];
        if tag_name(tag).eq_ignore_ascii_case("script") {
            // The content of a script element is skipped to its closing tag.
            // This ignores attribute values, so `srcdoc="<script>"` does not
            // make the scanner swallow the rest of the document.
            let after = end + 1;
            match lower[after..].find("</script") {
                Some(close) => {
                    let close_start = after + close;
                    match find_tag_end(html, close_start) {
                        Some(close_end) => {
                            cursor = close_end + 1;
                            continue;
                        }
                        None => break,
                    }
                }
                None => break,
            }
        }
        out.push_str(tag);
        cursor = end + 1;
    }
    out
}

fn rewrite_tags(html: &str, base: &Url) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0;
    while cursor < html.len() {
        let Some(relative) = html[cursor..].find('<') else {
            out.push_str(&html[cursor..]);
            break;
        };
        let start = cursor + relative;
        out.push_str(&html[cursor..start]);

        // Comments and doctypes are copied verbatim. They cannot execute.
        if html[start..].starts_with("<!--") {
            match html[start + 4..].find("-->") {
                Some(close) => {
                    let end = start + 4 + close + 3;
                    out.push_str(&html[start..end]);
                    cursor = end;
                }
                None => {
                    out.push_str(&html[start..]);
                    break;
                }
            }
            continue;
        }

        let Some(end) = find_tag_end(html, start) else {
            out.push_str(&html[start..]);
            break;
        };
        let tag = &html[start..=end];
        let name = tag_name(tag);

        if name.eq_ignore_ascii_case("style") {
            out.push_str(&rewrite_tag(tag, base));
            let content_start = end + 1;
            if let Some(close) = lower[content_start..].find("</style") {
                let close_start = content_start + close;
                out.push_str(&rewrite_css(&html[content_start..close_start], base));
                // Copy the closing tag through its '>'.
                let close_end = find_tag_end(html, close_start).unwrap_or(html.len() - 1);
                out.push_str(&html[close_start..=close_end]);
                cursor = close_end + 1;
                continue;
            }
            out.push_str(&html[content_start..]);
            break;
        }

        out.push_str(&rewrite_tag(tag, base));
        cursor = end + 1;
    }
    out
}

fn find_tag_end(html: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, character) in html[start..].char_indices() {
        match (quote, character) {
            (None, '"') | (None, '\'') => quote = Some(character),
            (Some(active), current) if active == current => quote = None,
            (None, '>') => return Some(start + offset),
            _ => {}
        }
    }
    None
}

fn tag_name(tag: &str) -> String {
    let inner = tag
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_start();
    if inner.starts_with('/') || inner.starts_with('!') || inner.starts_with('?') {
        return String::new();
    }
    inner
        .split(|character: char| character.is_ascii_whitespace() || character == '/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn attribute_value<'a>(tag: &'a str, wanted: &str) -> Option<&'a str> {
    parse_attributes(tag)
        .into_iter()
        .find(|attribute| attribute.name.eq_ignore_ascii_case(wanted))
        .and_then(|attribute| attribute.value)
}

#[derive(Debug)]
struct Attribute<'a> {
    name: &'a str,
    value: Option<&'a str>,
    quote: Option<char>,
    self_closing: bool,
}

fn parse_attributes(tag: &str) -> Vec<Attribute<'_>> {
    let inner = tag
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_start();
    let mut rest = inner;
    // Skip the tag name.
    let name_end = rest
        .find(|character: char| character.is_ascii_whitespace() || character == '/')
        .unwrap_or(rest.len());
    rest = &rest[name_end..];

    let mut attributes: Vec<Attribute<'_>> = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if rest.starts_with('/') {
            if let Some(last) = attributes.last_mut() {
                last.self_closing = true;
            }
            break;
        }
        let name_end = rest
            .find(|character: char| {
                character.is_ascii_whitespace() || character == '=' || character == '/'
            })
            .unwrap_or(rest.len());
        if name_end == 0 {
            rest = &rest[1..];
            continue;
        }
        let name = &rest[..name_end];
        rest = &rest[name_end..];
        rest = rest.trim_start();
        if !rest.starts_with('=') {
            attributes.push(Attribute {
                name,
                value: None,
                quote: None,
                self_closing: false,
            });
            continue;
        }
        rest = rest[1..].trim_start();
        let (value, quote, consumed) =
            if let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let body = &rest[1..];
                match body.find(quote) {
                    Some(end) => (&body[..end], Some(quote), end + 2),
                    None => (body, Some(quote), rest.len()),
                }
            } else {
                // A slash is legal in an unquoted URL (`src=/img.png`), so only
                // whitespace ends the value here.
                let end = rest
                    .find(|character: char| character.is_ascii_whitespace())
                    .unwrap_or(rest.len());
                (&rest[..end], None, end)
            };
        attributes.push(Attribute {
            name,
            value: Some(value),
            quote,
            self_closing: false,
        });
        rest = &rest[consumed.min(rest.len())..];
    }
    attributes
}

fn rewrite_tag(tag: &str, base: &Url) -> String {
    let trimmed = tag.trim();
    if trimmed.starts_with("<!")
        || trimmed.starts_with("<?")
        || trimmed.starts_with("</")
        || tag_name(tag).is_empty()
    {
        return tag.to_string();
    }
    let self_closing = trimmed.ends_with("/>");
    let mut out = String::with_capacity(tag.len());
    out.push('<');
    out.push_str(&tag_name(tag));
    for attribute in parse_attributes(tag) {
        let lower = attribute.name.to_ascii_lowercase();
        // Event handlers and inline frames are active content. The wsmOS
        // engine ignores iframes, but the proxy output must also stay safe if
        // someone opens it directly in a normal browser.
        if (lower.starts_with("on") && lower.len() > 2) || lower == "srcdoc" {
            continue;
        }
        let mut value = attribute.value.map(str::to_string);
        if let Some(raw) = attribute.value {
            if URL_ATTRIBUTES.contains(&lower.as_str()) {
                let decoded = decode_entities(raw);
                value = match rewrite_reference(decoded.trim(), base) {
                    Reference::Keep(rewritten) => Some(rewritten),
                    Reference::Drop => None,
                };
                if value.is_none() {
                    continue;
                }
            } else if SRCSET_ATTRIBUTES.contains(&lower.as_str()) {
                let decoded = decode_entities(raw);
                let rewritten = rewrite_srcset(&decoded, base);
                if rewritten.is_none() {
                    continue;
                }
                value = rewritten;
            } else if lower == "style" {
                value = Some(rewrite_css_attribute(raw, base));
            }
        }
        out.push(' ');
        out.push_str(attribute.name);
        if let Some(rewritten) = value {
            out.push('=');
            let quote = attribute.quote.unwrap_or('"');
            out.push(quote);
            // URL values are re-escaped. The URL parser has already
            // percent-encoded unsafe characters; this only protects the
            // attribute delimiter and restores decoded ampersands.
            for character in rewritten.chars() {
                if character == quote {
                    out.push_str(if quote == '"' { "&quot;" } else { "&#39;" });
                } else if character == '&' && URL_ATTRIBUTES.contains(&lower.as_str()) {
                    out.push_str("&amp;");
                } else {
                    out.push(character);
                }
            }
            out.push(quote);
        }
        if attribute.self_closing {
            out.push('/');
        }
    }
    if self_closing && !out.ends_with('/') {
        out.push('/');
    }
    out.push('>');
    out
}

fn rewrite_css_attribute(raw: &str, base: &Url) -> String {
    rewrite_css(raw, base)
}

/// Decode the small set of HTML character references that can disguise a URL
/// scheme. Unknown references are left untouched.
fn decode_entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(end) = tail.find(';').filter(|end| *end <= 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = match entity.to_ascii_lowercase().as_str() {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "colon" => Some(':'),
            "tab" => Some('\t'),
            "newline" => Some('\n'),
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
        if let Some(decoded) = decoded {
            out.push(decoded);
            rest = &tail[end + 1..];
        } else {
            out.push('&');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

fn rewrite_srcset(raw: &str, base: &Url) -> Option<String> {
    if raw.to_ascii_lowercase().contains("data:") {
        // A comma inside a data URL makes the srcset grammar ambiguous. Data
        // images cannot run script in an image context, so keep them intact.
        return Some(raw.to_string());
    }
    let mut candidates = Vec::new();
    for candidate in raw.split(',') {
        let candidate = candidate.trim();
        if candidate.is_empty() {
            continue;
        }
        let mut parts = candidate.split_whitespace();
        let Some(url) = parts.next() else {
            continue;
        };
        let descriptor: Vec<&str> = parts.collect();
        match rewrite_reference(url, base) {
            Reference::Keep(rewritten) => {
                if descriptor.is_empty() {
                    candidates.push(rewritten);
                } else {
                    candidates.push(format!("{rewritten} {}", descriptor.join(" ")));
                }
            }
            Reference::Drop => {}
        }
    }
    if candidates.is_empty() {
        None
    } else {
        Some(candidates.join(", "))
    }
}

enum Reference {
    Keep(String),
    Drop,
}

fn rewrite_reference(raw: &str, base: &Url) -> Reference {
    let value = raw.trim();
    if value.is_empty() {
        return Reference::Keep(String::new());
    }
    let lower = value.to_ascii_lowercase();
    // Control characters can obscure a javascript: scheme.
    let compact: String = lower
        .chars()
        .filter(|character| !character.is_ascii_control() && !character.is_whitespace())
        .collect();
    if compact.starts_with("javascript:") || compact.starts_with("vbscript:") {
        return Reference::Drop;
    }
    if compact.starts_with("data:") {
        // Keep image data URLs only; other data types are not needed here.
        if compact.starts_with("data:image/") {
            return Reference::Keep(value.to_string());
        }
        return Reference::Drop;
    }
    if compact.starts_with("mailto:") || compact.starts_with("tel:") {
        return Reference::Keep(value.to_string());
    }
    if value.starts_with('#') {
        return Reference::Keep(value.to_string());
    }
    let joined = match base.join(value) {
        Ok(joined) => joined,
        Err(_) => return Reference::Drop,
    };
    if !matches!(joined.scheme(), "http" | "https") {
        return Reference::Drop;
    }
    if !joined.username().is_empty() || joined.password().is_some() {
        return Reference::Drop;
    }
    Reference::Keep(joined.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://example.com/news/page.html").expect("base URL")
    }

    #[test]
    fn relative_links_images_srcset_and_forms_become_absolute() {
        let html = r##"<html><head><base href="/docs/"><link href="style.css"></head>
<body><a href="next.html">next</a><img src="../img/coast.png" srcset="small.png 1x, /large.png 2x">
<form action="send"><input formaction="go"></form><a href="#part">part</a></body></html>"##;
        let out = rewrite_html(html, &base());
        assert!(
            out.contains("href=\"https://example.com/docs/style.css\""),
            "{out}"
        );
        assert!(
            out.contains("href=\"https://example.com/docs/next.html\""),
            "{out}"
        );
        assert!(
            out.contains("src=\"https://example.com/img/coast.png\""),
            "{out}"
        );
        assert!(out.contains("srcset=\"https://example.com/docs/small.png 1x, https://example.com/large.png 2x\""), "{out}");
        assert!(
            out.contains("action=\"https://example.com/docs/send\""),
            "{out}"
        );
        assert!(
            out.contains("formaction=\"https://example.com/docs/go\""),
            "{out}"
        );
        assert!(out.contains("href=\"#part\""), "{out}");
    }

    #[test]
    fn scripts_events_and_javascript_urls_are_removed() {
        let html = r#"<body onload="run()"><script src="x.js">alert(1)</script><SCRIPT>bad()</SCRIPT>
<a href="javascript:alert(1)" onclick="evil()">bad</a><a href="https://example.com/ok">ok</a>
<img src="x.png" onerror="evil()"><iframe srcdoc="<script>evil()</script>"></iframe><a href="JaVaScRiPt&#58;x">obscured</a></body>"#;
        let out = rewrite_html(html, &base());
        assert!(!out.to_ascii_lowercase().contains("<script"), "{out}");
        assert!(!out.to_ascii_lowercase().contains("onload"), "{out}");
        assert!(!out.to_ascii_lowercase().contains("onclick"), "{out}");
        assert!(!out.to_ascii_lowercase().contains("onerror"), "{out}");
        assert!(!out.to_ascii_lowercase().contains("javascript:"), "{out}");
        assert!(!out.to_ascii_lowercase().contains("srcdoc"), "{out}");
        assert!(out.contains("https://example.com/ok"), "{out}");
    }

    #[test]
    fn css_urls_are_resolved_against_the_stylesheet() {
        let css = "a{background:url('../img/a.png')} b{background:url(\"/b.png\")} c{background:url(data:image/png;base64,AA)}";
        let out = rewrite_css(
            css,
            &Url::parse("https://example.com/css/site.css").unwrap(),
        );
        assert!(
            out.contains("url(\"https://example.com/img/a.png\")"),
            "{out}"
        );
        assert!(out.contains("url(\"https://example.com/b.png\")"), "{out}");
        assert!(out.contains("data:image/png"), "{out}");
    }

    #[test]
    fn protocol_relative_and_entities_are_handled() {
        let html = r#"<a href="//cdn.example.net/a?x=1&amp;y=2">cdn</a><img src=/img/plain.png>"#;
        let out = rewrite_html(html, &base());
        assert!(
            out.contains("https://cdn.example.net/a?x=1&amp;y=2"),
            "{out}"
        );
        assert!(
            out.contains("src=\"https://example.com/img/plain.png\""),
            "unquoted URL was cut at a slash: {out}"
        );
    }

    #[test]
    fn entity_obscured_javascript_is_removed() {
        let html = r#"<a href="java&#x73;cript&#58;evil()">x</a>"#;
        let out = rewrite_html(html, &base());
        assert!(!out.to_ascii_lowercase().contains("script"), "{out}");
        assert!(!out.contains("evil"), "{out}");
    }

    #[test]
    fn script_text_inside_an_attribute_does_not_break_the_document() {
        let html = r#"<div data-example="<script>not real</script>" title="after">kept</div>"#;
        let out = rewrite_html(html, &base());
        assert!(out.contains("after"), "attribute was damaged: {out}");
        assert!(out.contains("kept"), "following text was lost: {out}");
    }

    #[test]
    fn malformed_markup_does_not_panic() {
        for html in [
            "<script>never closed",
            "<a href='unterminated",
            "<!-- comment without end",
            "<style>a{background:url(</style>",
            "<",
        ] {
            let _ = rewrite_html(html, &base());
        }
    }
}
