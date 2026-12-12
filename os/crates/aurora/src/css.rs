//! CSS parser: style sheets, selectors, declarations, specificity and matching.

use crate::html::{Document, NodeId};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comb {
    Descendant,
    Child,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrOp {
    Exists,
    Eq,
    Prefix,
    Suffix,
    Contains,
    Word,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, AttrOp, String)>,
    pub first_child: bool,
    pub last_child: bool,
    pub root: bool,
    pub link: bool,
    /// The element is under the pointer. Matched only when the caller supplies
    /// the same node as the hovered one.
    pub hover: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    /// Left-to-right; the combinator of part `i` links it to part `i-1`.
    pub parts: Vec<(Comb, Compound)>,
    /// Selector uses a feature we do not support: it never matches.
    pub never: bool,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub decls: Vec<Decl>,
}

#[derive(Debug, Clone, Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
}

pub fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("/*") {
        out.push_str(&rest[..p]);
        match rest[p + 2..].find("*/") {
            Some(e) => rest = &rest[p + 2 + e + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

impl Stylesheet {
    pub fn parse(css: &str) -> Stylesheet {
        let css = strip_comments(css);
        let mut rules = Vec::new();
        let b = css.as_bytes();
        let mut i = 0;
        while i < b.len() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= b.len() {
                break;
            }
            if b[i] == b'@' {
                // At-rule: skip statement or block.
                let mut j = i;
                while j < b.len() && b[j] != b';' && b[j] != b'{' {
                    j += 1;
                }
                if j < b.len() && b[j] == b'{' {
                    j = skip_block(b, j);
                } else {
                    j += 1;
                }
                i = j;
                continue;
            }
            let open = match css[i..].find('{') {
                Some(p) => i + p,
                None => break,
            };
            let close = skip_block(b, open);
            let prelude = &css[i..open];
            let body_end = if close > open + 1 && b[close - 1] == b'}' {
                close - 1
            } else {
                close
            };
            let body = &css[open + 1..body_end.min(css.len()).max(open + 1)];
            let selectors: Vec<Selector> = prelude
                .split(',')
                .filter_map(|s| parse_selector(s.trim()))
                .collect();
            if !selectors.is_empty() {
                rules.push(Rule {
                    selectors,
                    decls: parse_declarations(body),
                });
            }
            i = close;
        }
        Stylesheet { rules }
    }
}

/// Given the index of `{`, return the index just after its matching `}`.
fn skip_block(b: &[u8], open: usize) -> usize {
    let mut depth = 0;
    let mut j = open;
    while j < b.len() {
        match b[j] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    b.len()
}

pub fn parse_declarations(s: &str) -> Vec<Decl> {
    let s = strip_comments(s);
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    let bytes = s.as_bytes();
    let mut pieces: Vec<&str> = Vec::new();
    for (i, &c) in bytes.iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b';' if depth <= 0 => {
                pieces.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&s[start..]);
    for p in pieces {
        if let Some(c) = p.find(':') {
            let name = p[..c].trim().to_ascii_lowercase();
            let mut value = p[c + 1..].trim().to_string();
            let mut important = false;
            if let Some(idx) = value.to_ascii_lowercase().rfind("!important") {
                value.truncate(idx);
                value = value.trim().to_string();
                important = true;
            }
            if !name.is_empty() && !value.is_empty() && !name.starts_with("--") {
                out.push(Decl {
                    name,
                    value,
                    important,
                });
            }
        }
    }
    out
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

pub fn parse_selector(s: &str) -> Option<Selector> {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut parts: Vec<(Comb, Compound)> = Vec::new();
    let mut never = false;
    let mut comb = Comb::Descendant;
    let mut cur = Compound::default();
    let mut has_cur = false;

    macro_rules! ident {
        () => {{
            let mut id = String::new();
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    id.push(chars[i + 1]);
                    i += 2;
                } else if is_ident_char(chars[i]) {
                    id.push(chars[i]);
                    i += 1;
                } else {
                    break;
                }
            }
            id
        }};
    }

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == '>' || c == '+' || c == '~' {
            if has_cur {
                parts.push((comb, core::mem::take(&mut cur)));
                has_cur = false;
                comb = Comb::Descendant;
            }
            while i < chars.len()
                && (chars[i].is_whitespace() || matches!(chars[i], '>' | '+' | '~'))
            {
                match chars[i] {
                    '>' => comb = Comb::Child,
                    '+' | '~' => never = true,
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        has_cur = true;
        match c {
            '*' => i += 1,
            '#' => {
                i += 1;
                cur.id = Some(ident!());
            }
            '.' => {
                i += 1;
                let id = ident!();
                cur.classes.push(id);
            }
            '[' => {
                i += 1;
                let name = ident!().to_ascii_lowercase();
                while i < chars.len() && chars[i].is_whitespace() {
                    i += 1;
                }
                let mut op = AttrOp::Exists;
                let mut val = String::new();
                if i < chars.len() && chars[i] != ']' {
                    op = match chars[i] {
                        '=' => {
                            i += 1;
                            AttrOp::Eq
                        }
                        '^' => {
                            i += 2;
                            AttrOp::Prefix
                        }
                        '$' => {
                            i += 2;
                            AttrOp::Suffix
                        }
                        '*' => {
                            i += 2;
                            AttrOp::Contains
                        }
                        '~' => {
                            i += 2;
                            AttrOp::Word
                        }
                        _ => {
                            never = true;
                            i += 2;
                            AttrOp::Exists
                        }
                    };
                    if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                        let q = chars[i];
                        i += 1;
                        while i < chars.len() && chars[i] != q {
                            val.push(chars[i]);
                            i += 1;
                        }
                        i += 1;
                    } else {
                        while i < chars.len() && chars[i] != ']' && !chars[i].is_whitespace() {
                            val.push(chars[i]);
                            i += 1;
                        }
                    }
                    while i < chars.len() && chars[i] != ']' {
                        i += 1; // flags like `i`
                    }
                }
                i += 1;
                cur.attrs.push((name, op, val));
            }
            ':' => {
                i += 1;
                if i < chars.len() && chars[i] == ':' {
                    never = true;
                    i += 1;
                }
                let name = ident!().to_ascii_lowercase();
                if i < chars.len() && chars[i] == '(' {
                    let mut depth = 0;
                    while i < chars.len() {
                        if chars[i] == '(' {
                            depth += 1;
                        } else if chars[i] == ')' {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        i += 1;
                    }
                    never = true;
                } else {
                    match name.as_str() {
                        "first-child" => cur.first_child = true,
                        "last-child" => cur.last_child = true,
                        "root" => cur.root = true,
                        "link" | "any-link" => cur.link = true,
                        "hover" => cur.hover = true,
                        _ => never = true,
                    }
                }
            }
            c if is_ident_char(c) || c == '\\' => {
                cur.tag = Some(ident!().to_ascii_lowercase());
            }
            _ => return None,
        }
    }
    if has_cur {
        parts.push((comb, cur));
    }
    if parts.is_empty() {
        return None;
    }
    Some(Selector { parts, never })
}

impl Selector {
    /// Specificity packed as `ids << 16 | classes << 8 | tags`.
    pub fn specificity(&self) -> u32 {
        let (mut a, mut b, mut c) = (0u32, 0u32, 0u32);
        for (_, p) in &self.parts {
            if p.id.is_some() {
                a += 1;
            }
            b += (p.classes.len() + p.attrs.len()) as u32;
            b += (p.first_child as u32)
                + (p.last_child as u32)
                + (p.link as u32)
                + (p.root as u32)
                + (p.hover as u32);
            if p.tag.is_some() {
                c += 1;
            }
        }
        (a.min(255) << 16) | (b.min(255) << 8) | c.min(255)
    }

    pub fn matches(&self, doc: &Document, node: NodeId) -> bool {
        self.matches_with_hover(doc, node, None)
    }

    /// Match with an optional hovered element. Only the hovered node's own
    /// compound can satisfy a `:hover` pseudo-class; an ancestor hovered rule
    /// still works because its compound is checked against the same node.
    pub fn matches_with_hover(
        &self,
        doc: &Document,
        node: NodeId,
        hovered: Option<NodeId>,
    ) -> bool {
        if self.never {
            return false;
        }
        self.match_from(doc, self.parts.len() - 1, node, hovered)
    }

    fn match_from(
        &self,
        doc: &Document,
        idx: usize,
        node: NodeId,
        hovered: Option<NodeId>,
    ) -> bool {
        if !compound_matches(&self.parts[idx].1, doc, node, hovered) {
            return false;
        }
        if idx == 0 {
            return true;
        }
        match self.parts[idx].0 {
            Comb::Child => match doc.parent(node) {
                Some(p) if doc.tag(p).is_some() => self.match_from(doc, idx - 1, p, hovered),
                _ => false,
            },
            Comb::Descendant => {
                let mut cur = doc.parent(node);
                while let Some(p) = cur {
                    if doc.tag(p).is_some() && self.match_from(doc, idx - 1, p, hovered) {
                        return true;
                    }
                    cur = doc.parent(p);
                }
                false
            }
        }
    }
}

fn compound_matches(c: &Compound, doc: &Document, node: NodeId, hovered: Option<NodeId>) -> bool {
    let tag = match doc.tag(node) {
        Some(t) => t,
        None => return false,
    };
    if let Some(t) = &c.tag {
        if t != tag {
            return false;
        }
    }
    if let Some(id) = &c.id {
        if doc.attr(node, "id") != Some(id.as_str()) {
            return false;
        }
    }
    if !c.classes.is_empty() {
        let cls = doc.attr(node, "class").unwrap_or("");
        for want in &c.classes {
            if !cls.split_whitespace().any(|x| x == want) {
                return false;
            }
        }
    }
    for (name, op, val) in &c.attrs {
        let v = match doc.attr(node, name) {
            Some(v) => v,
            None => return false,
        };
        let ok = match op {
            AttrOp::Exists => true,
            AttrOp::Eq => v == val,
            AttrOp::Prefix => !val.is_empty() && v.starts_with(val.as_str()),
            AttrOp::Suffix => !val.is_empty() && v.ends_with(val.as_str()),
            AttrOp::Contains => !val.is_empty() && v.contains(val.as_str()),
            AttrOp::Word => v.split_whitespace().any(|x| x == val),
        };
        if !ok {
            return false;
        }
    }
    let element_siblings = |p: NodeId| -> Vec<NodeId> {
        doc.nodes[p]
            .children
            .iter()
            .copied()
            .filter(|&k| doc.tag(k).is_some())
            .collect()
    };
    if c.first_child || c.last_child {
        match doc.parent(node) {
            Some(p) => {
                let sib = element_siblings(p);
                if c.first_child && sib.first() != Some(&node) {
                    return false;
                }
                if c.last_child && sib.last() != Some(&node) {
                    return false;
                }
            }
            None => return false,
        }
    }
    if c.root && doc.parent(node) != Some(0) {
        return false;
    }
    if c.link && !(tag == "a" && doc.attr(node, "href").is_some()) {
        return false;
    }
    if c.hover && hovered != Some(node) {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rules_and_skips_at_rules() {
        let s = Stylesheet::parse(
            "/* c */ @import url(x.css); @media (max-width:1px){a{color:red}} p, .x > b {color: red; margin:0 !important} h1{}",
        );
        assert_eq!(s.rules.len(), 2);
        assert_eq!(s.rules[0].selectors.len(), 2);
        assert_eq!(s.rules[0].decls[1].name, "margin");
        assert!(s.rules[0].decls[1].important);
    }

    #[test]
    fn declarations_with_urls() {
        let d = parse_declarations(
            "background: url(data:image/png;base64,AA==) red; --x: 1; color:blue",
        );
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].value, "blue");
    }

    #[test]
    fn selector_matching() {
        let doc = Document::parse(
            "<div id=main class='a b'><ul><li class=x>1</li><li>2</li></ul><a href=u>l</a></div><a>no</a>",
        );
        let lis = doc.find_all("li");
        let as_ = doc.find_all("a");
        let m = |s: &str, n: NodeId| parse_selector(s).unwrap().matches(&doc, n);
        assert!(m("li", lis[0]));
        assert!(m("div li", lis[0]));
        assert!(m("div > ul > li.x", lis[0]));
        assert!(!m("div > li", lis[0]));
        assert!(m("#main ul", doc.find_all("ul")[0]) && m("div.a.b ul", doc.find_all("ul")[0]));
        assert!(m("li:first-child", lis[0]));
        assert!(!m("li:first-child", lis[1]));
        assert!(m("li:last-child", lis[1]));
        assert!(m("a[href]", as_[0]));
        assert!(!m("a[href]", as_[1]));
        assert!(m("a:link", as_[0]));
        assert!(m("[href=u]", as_[0]));
        assert!(m("[href^=u]", as_[0]));
        assert!(!m("a:hover", as_[0]));
        assert!(!m("a::before", as_[0]));
        assert!(!m("li + li", lis[1]));
        assert!(m("*", lis[0]));
    }

    #[test]
    fn hover_matches_only_the_hovered_node() {
        let doc = Document::parse("<div><a href=u>l</a><a href=v>m</a></div>");
        let links = doc.find_all("a");
        let div = doc.find_all("div")[0];
        let hover = parse_selector("a:hover").unwrap();
        assert!(!hover.matches(&doc, links[0]));
        assert!(hover.matches_with_hover(&doc, links[0], Some(links[0])));
        assert!(!hover.matches_with_hover(&doc, links[1], Some(links[0])));
        let nested = parse_selector("div:hover a").unwrap();
        assert!(nested.matches_with_hover(&doc, links[0], Some(div)));
        assert!(!nested.matches_with_hover(&doc, links[0], Some(links[0])));
        assert!(hover.specificity() > parse_selector("a").unwrap().specificity());
    }

    #[test]
    fn specificity_order() {
        let sp = |s: &str| parse_selector(s).unwrap().specificity();
        assert!(sp("#a") > sp(".a.b.c"));
        assert!(sp(".a") > sp("div p span"));
        assert!(sp("div p") > sp("p"));
    }
}
