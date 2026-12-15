//! Forgiving HTML parser producing an arena-allocated DOM.
//!
//! Nodes are appended in document order, so iterating `nodes` linearly is a
//! pre-order tree walk.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

pub type NodeId = usize;

#[derive(Debug, Clone)]
pub enum NodeKind {
    Document,
    Element {
        tag: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub nodes: Vec<Node>,
}

/// Maximum element nesting depth kept by the tree builder.
///
/// Layout and painting are recursive. 200 levels used more than the host
/// test thread's 8 MiB stack and aborted on a hostile page. 64 covers the
/// real articles this renderer targets (Wikipedia's Rust article is 22) with
/// headroom for the WebAssembly stack. Deeper elements stay siblings of the
/// last kept node instead of nesting further.
pub const MAX_DEPTH: usize = 64;
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title"];
const HEAD_OK: &[&str] = &[
    "title", "meta", "link", "style", "script", "base", "noscript", "template",
];
const P_CLOSERS: &[&str] = &[
    "p",
    "div",
    "ul",
    "ol",
    "dl",
    "li",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "table",
    "pre",
    "blockquote",
    "hr",
    "form",
    "section",
    "article",
    "aside",
    "header",
    "footer",
    "nav",
    "main",
    "address",
    "fieldset",
    "figure",
];
const P_BOUNDARY: &[&str] = &[
    "div",
    "td",
    "th",
    "li",
    "body",
    "html",
    "table",
    "section",
    "article",
    "blockquote",
    "ul",
    "ol",
    "main",
    "aside",
    "header",
    "footer",
    "nav",
    "form",
    "button",
    "dd",
    "dt",
    "fieldset",
];

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Document {
            nodes: vec![Node {
                kind: NodeKind::Document,
                parent: None,
                children: Vec::new(),
            }],
        }
    }

    fn push(&mut self, parent: NodeId, kind: NodeKind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            parent: Some(parent),
            children: Vec::new(),
        });
        self.nodes[parent].children.push(id);
        id
    }

    pub fn tag(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { tag, .. } => Some(tag.as_str()),
            _ => None,
        }
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        match &self.nodes[id].kind {
            NodeKind::Text(t) => out.push_str(t),
            _ => {
                for &c in &self.nodes[id].children {
                    self.collect_text(c, out);
                }
            }
        }
    }

    /// All elements with the given tag in document order.
    pub fn find_all(&self, tag: &str) -> Vec<NodeId> {
        (0..self.nodes.len())
            .filter(|&i| self.tag(i) == Some(tag))
            .collect()
    }

    pub fn title(&self) -> Option<String> {
        let t = self.find_all("title").into_iter().next()?;
        let s = collapse_ws(&self.text_content(t));
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub fn parse(html: &str) -> Document {
        let b = html.as_bytes();
        let n = b.len();
        let mut doc = Document::new();
        let mut stack: Vec<NodeId> = vec![0];
        let mut raw = String::new();
        let mut i = 0;
        while i < n {
            if b[i] == b'<' && i + 1 < n {
                if b[i + 1..].starts_with(b"!--") {
                    flush_text(&mut doc, &stack, &mut raw);
                    i = find_bytes(b, i + 4, b"-->").map(|p| p + 3).unwrap_or(n);
                    continue;
                }
                if b[i + 1] == b'!' || b[i + 1] == b'?' {
                    flush_text(&mut doc, &stack, &mut raw);
                    i = find_bytes(b, i, b">").map(|p| p + 1).unwrap_or(n);
                    continue;
                }
                if b[i + 1] == b'/' && i + 2 < n && b[i + 2].is_ascii_alphabetic() {
                    flush_text(&mut doc, &stack, &mut raw);
                    let end = find_bytes(b, i, b">").unwrap_or(n - 1);
                    let name = html[i + 2..end]
                        .split(|c: char| c.is_whitespace() || c == '/')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if let Some(pos) = stack
                        .iter()
                        .rposition(|&s| doc.tag(s) == Some(name.as_str()))
                    {
                        if pos > 0 {
                            stack.truncate(pos);
                        }
                    }
                    i = end + 1;
                    continue;
                }
                if b[i + 1].is_ascii_alphabetic() {
                    flush_text(&mut doc, &stack, &mut raw);
                    i = parse_start_tag(&mut doc, &mut stack, html, i);
                    continue;
                }
            }
            let next = find_bytes(b, i + 1, b"<").unwrap_or(n);
            raw.push_str(&html[i..next]);
            i = next;
        }
        flush_text(&mut doc, &stack, &mut raw);
        doc
    }
}

fn find_bytes(h: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= h.len() || h.len() - from < needle.len() {
        return None;
    }
    (from..=h.len() - needle.len()).find(|&i| &h[i..i + needle.len()] == needle)
}

fn find_ci(h: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= h.len() || h.len() - from < needle.len() {
        return None;
    }
    (from..=h.len() - needle.len()).find(|&i| h[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

fn flush_text(doc: &mut Document, stack: &[NodeId], raw: &mut String) {
    if raw.is_empty() {
        return;
    }
    let text = decode_entities(raw);
    raw.clear();
    let top = *stack.last().unwrap_or(&0);
    doc.push(top, NodeKind::Text(text));
}

fn pop_to(
    stack: &mut Vec<NodeId>,
    doc: &Document,
    pos_tag_filter: impl Fn(&str) -> bool,
    stop: &[&str],
) {
    // Find nearest matching element above a boundary and pop it (and everything above).
    for idx in (1..stack.len()).rev() {
        let t = doc.tag(stack[idx]).unwrap_or("");
        if pos_tag_filter(t) {
            stack.truncate(idx);
            return;
        }
        if stop.contains(&t) {
            return;
        }
    }
}

fn parse_start_tag(doc: &mut Document, stack: &mut Vec<NodeId>, html: &str, start: usize) -> usize {
    let b = html.as_bytes();
    let n = b.len();
    let mut j = start + 1;
    while j < n && !b[j].is_ascii_whitespace() && b[j] != b'/' && b[j] != b'>' {
        j += 1;
    }
    let tag = html[start + 1..j].to_ascii_lowercase();
    let mut attrs: Vec<(String, String)> = Vec::new();
    loop {
        while j < n && (b[j].is_ascii_whitespace() || b[j] == b'/') {
            j += 1;
        }
        if j >= n {
            break;
        }
        if b[j] == b'>' {
            j += 1;
            break;
        }
        let ns = j;
        while j < n && !b[j].is_ascii_whitespace() && b[j] != b'=' && b[j] != b'>' && b[j] != b'/' {
            j += 1;
        }
        let name = html[ns..j].to_ascii_lowercase();
        while j < n && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let mut value = String::new();
        if j < n && b[j] == b'=' {
            j += 1;
            while j < n && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < n && (b[j] == b'"' || b[j] == b'\'') {
                let q = b[j];
                j += 1;
                let vs = j;
                while j < n && b[j] != q {
                    j += 1;
                }
                value = decode_entities(&html[vs..j]);
                j = (j + 1).min(n);
            } else {
                let vs = j;
                while j < n && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                    j += 1;
                }
                value = decode_entities(&html[vs..j]);
            }
        }
        if !name.is_empty() && !attrs.iter().any(|(k, _)| *k == name) {
            attrs.push((name, value));
        }
    }

    // Structural tags are never duplicated.
    if matches!(tag.as_str(), "html" | "head" | "body") && !doc.find_all(&tag).is_empty() {
        return j;
    }
    if tag == "body" {
        if let Some(p) = stack.iter().position(|&s| doc.tag(s) == Some("head")) {
            stack.truncate(p);
        }
    } else if !HEAD_OK.contains(&tag.as_str()) && tag != "head" && tag != "html" {
        if let Some(p) = stack.iter().position(|&s| doc.tag(s) == Some("head")) {
            stack.truncate(p);
        }
    }

    // Implied end tags.
    match tag.as_str() {
        "li" => pop_to(
            stack,
            doc,
            |t| t == "li",
            &["ul", "ol", "div", "td", "table"],
        ),
        "dd" | "dt" => pop_to(
            stack,
            doc,
            |t| t == "dd" || t == "dt",
            &["dl", "div", "table"],
        ),
        "td" | "th" => pop_to(stack, doc, |t| t == "td" || t == "th", &["tr", "table"]),
        "tr" => pop_to(stack, doc, |t| t == "tr", &["table"]),
        "option" => pop_to(stack, doc, |t| t == "option", &["select"]),
        _ => {}
    }
    if P_CLOSERS.contains(&tag.as_str()) {
        pop_to(stack, doc, |t| t == "p", P_BOUNDARY);
    }

    let parent = *stack.last().unwrap_or(&0);
    let id = doc.push(
        parent,
        NodeKind::Element {
            tag: tag.clone(),
            attrs,
        },
    );

    if RAW_TEXT.contains(&tag.as_str()) {
        let close = {
            let mut pat = Vec::with_capacity(tag.len() + 2);
            pat.extend_from_slice(b"</");
            pat.extend_from_slice(tag.as_bytes());
            pat
        };
        let end = find_ci(b, j, &close).unwrap_or(n);
        let content = &html[j..end];
        if !content.is_empty() {
            let text = if tag == "title" || tag == "textarea" {
                decode_entities(content)
            } else {
                content.to_string()
            };
            doc.push(id, NodeKind::Text(text));
        }
        return find_bytes(b, end, b">").map(|p| p + 1).unwrap_or(n);
    }
    // Bound the tree depth so that recursive layout can never overflow the stack.
    if !VOID.contains(&tag.as_str()) && stack.len() < MAX_DEPTH {
        stack.push(id);
    }
    j
}

/// Collapse runs of whitespace into single spaces and trim.
pub fn collapse_ws(s: &str) -> String {
    let mut out = String::new();
    for w in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let semi = rest
            .char_indices()
            .take(12)
            .find(|&(_, c)| c == ';')
            .map(|(i, _)| i);
        let decoded = semi.and_then(|e| {
            let name = &rest[1..e];
            let ch = if let Some(num) = name.strip_prefix('#') {
                let code =
                    if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        num.parse::<u32>().ok()
                    };
                code.and_then(char::from_u32)
            } else {
                named_entity(name)
            };
            ch.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "laquo" => '\u{ab}',
        "raquo" => '\u{bb}',
        "middot" => '\u{b7}',
        "bull" => '\u{2022}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "euro" => '\u{20ac}',
        "pound" => '\u{a3}',
        "yen" => '\u{a5}',
        "cent" => '\u{a2}',
        "deg" => '\u{b0}',
        "plusmn" => '\u{b1}',
        "times" => '\u{d7}',
        "divide" => '\u{f7}',
        "larr" => '\u{2190}',
        "rarr" => '\u{2192}',
        "uarr" => '\u{2191}',
        "darr" => '\u{2193}',
        "sect" => '\u{a7}',
        "para" => '\u{b6}',
        "frac12" => '\u{bd}',
        "micro" => '\u{b5}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(doc: &Document) -> Vec<&str> {
        (0..doc.nodes.len()).filter_map(|i| doc.tag(i)).collect()
    }

    #[test]
    fn parses_nested_structure() {
        let d = Document::parse("<html><head><title>T &amp; U</title></head><body><p class=a>Hi <b>there</b></p></body></html>");
        assert_eq!(tags(&d), ["html", "head", "title", "body", "p", "b"]);
        assert_eq!(d.title().as_deref(), Some("T & U"));
        let p = d.find_all("p")[0];
        assert_eq!(d.attr(p, "class"), Some("a"));
        assert_eq!(d.text_content(p), "Hi there");
    }

    #[test]
    fn handles_void_and_attrs() {
        let d = Document::parse("<p>a<br>b<img src='x.png' alt=\"A B\" hidden><hr/>c</p>");
        assert_eq!(tags(&d), ["p", "br", "img", "hr"]);
        let img = d.find_all("img")[0];
        assert_eq!(d.attr(img, "alt"), Some("A B"));
        assert_eq!(d.attr(img, "hidden"), Some(""));
        // void elements have no children
        assert!(d.nodes[img].children.is_empty());
    }

    #[test]
    fn implicit_end_tags() {
        let d = Document::parse("<ul><li>a<li>b<li>c</ul><p>x<p>y<div>z</div>");
        let ul = d.find_all("ul")[0];
        assert_eq!(d.nodes[ul].children.len(), 3);
        let ps = d.find_all("p");
        assert_eq!(ps.len(), 2);
        // second <p> must be a sibling of the first, not a child
        assert_eq!(d.parent(ps[1]), d.parent(ps[0]));
        // <div> closed the second <p>
        let div = d.find_all("div")[0];
        assert_ne!(d.parent(div), Some(ps[1]));
    }

    #[test]
    fn raw_text_elements() {
        let d =
            Document::parse("<style>a > b { x: '<p>' }</style><script>if (a<b) {}</script><p>ok");
        assert_eq!(d.find_all("p").len(), 1);
        let s = d.find_all("style")[0];
        assert!(d.text_content(s).contains("<p>"));
    }

    #[test]
    fn comments_and_doctype() {
        let d = Document::parse("<!DOCTYPE html><!-- <b>no</b> --><p>x</p>");
        assert_eq!(tags(&d), ["p"]);
    }

    #[test]
    fn entities() {
        assert_eq!(
            decode_entities("a &lt;b&gt; &#65;&#x42; &unknown; &amp"),
            "a <b> AB &unknown; &amp"
        );
    }

    #[test]
    fn head_closed_implicitly() {
        let d = Document::parse("<html><head><title>x</title><body><p>hi");
        let p = d.find_all("p")[0];
        let mut cur = d.parent(p);
        while let Some(c) = cur {
            assert_ne!(d.tag(c), Some("head"));
            cur = d.parent(c);
        }
    }

    #[test]
    fn stray_lt_is_text() {
        let d = Document::parse("<p>1 < 2 and 3 <4</p>");
        assert_eq!(d.text_content(d.find_all("p")[0]), "1 < 2 and 3 <4");
    }

    #[test]
    fn unicode_is_preserved() {
        let d = Document::parse("<p>Grüße – 日本</p>");
        assert_eq!(d.text_content(d.find_all("p")[0]), "Grüße – 日本");
    }
}
