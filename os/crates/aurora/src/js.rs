//! A JavaScript page sandbox for the browser target.
//!
//! The engine is Boa 0.22, a pure-Rust interpreter. It initialises a live DOM
//! from the fetched document, exposes a small browser API (`window`,
//! `document`, `console`, timers, events), runs the page's inline scripts, and
//! serialises the resulting DOM back to HTML for the Taffy layout engine.
//!
//! The feature is enabled only by the WebAssembly build. The kernel has no
//! `std` and no script engine, and reports that limit in the documentation.

use crate::html::{Document, NodeId, NodeKind};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use boa_engine::context::time::{Clock, JsInstant};
use boa_engine::{js_string, Context, JsResult, JsValue, NativeFunction, Source};
use core::cell::{Cell, RefCell};
use std::rc::Rc;

/// Deterministic step budget for every script entry. A loop that exceeds it
/// throws a normal JavaScript error and returns control to the desktop.
pub const LOOP_LIMIT: u64 = 500_000;
/// Stack and recursion limits for the sandbox.
pub const STACK_BYTES: usize = 256 * 1024;
pub const RECURSION_LIMIT: usize = 256;
/// The sandbox refuses to grow the DOM past this many nodes.
pub const MAX_NODES: usize = 20_000;
/// One string handed to `textContent` or `innerHTML` is capped here.
pub const MAX_STRING: usize = 64 * 1024;

// ---------------------------------------------------------------- live DOM

#[derive(Clone)]
struct DNode {
    tag: Option<String>,
    attrs: Vec<(String, String)>,
    text: String,
    parent: Option<usize>,
    children: Vec<usize>,
    listener: bool,
}

impl DNode {
    fn element(tag: &str) -> DNode {
        DNode {
            tag: Some(tag.to_string()),
            attrs: Vec::new(),
            text: String::new(),
            parent: None,
            children: Vec::new(),
            listener: false,
        }
    }

    fn text(value: &str) -> DNode {
        DNode {
            tag: None,
            attrs: Vec::new(),
            text: value.to_string(),
            parent: None,
            children: Vec::new(),
            listener: false,
        }
    }
}

/// Characters that end a tag name or an id/class token in a selector.
fn selector_separator(c: char) -> bool {
    matches!(c, '.' | '#' | '[' | ':')
}

struct Dom {
    nodes: Vec<DNode>,
    url: String,
}

thread_local! {
    static DOM: RefCell<Dom> = RefCell::new(Dom {
        nodes: vec![DNode::element("document")],
        url: String::new(),
    });
    static LOGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static CLOCK: Cell<u64> = const { Cell::new(0) };
}

/// Boa's default clock calls `Instant::now`, which panics on
/// wasm32-unknown-unknown. The sandbox clock follows the page clock instead:
/// monotonic, and never the host wall clock.
struct HostClock;

impl Clock for HostClock {
    fn now(&self) -> JsInstant {
        let ms = CLOCK.with(|clock| clock.get());
        JsInstant::new(ms / 1000, ((ms % 1000) * 1_000_000) as u32)
    }

    fn system_time_millis(&self) -> i64 {
        CLOCK.with(|clock| clock.get()) as i64
    }
}

fn log(line: impl Into<String>) {
    LOGS.with(|l| {
        let mut logs = l.borrow_mut();
        if logs.len() < 200 {
            logs.push(line.into());
        }
    });
}

fn from_document(doc: &Document) -> Dom {
    let mut dom = Dom {
        nodes: vec![DNode::element("document")],
        url: String::new(),
    };
    for &child in &doc.nodes[0].children {
        copy_node(doc, child, 0, &mut dom);
    }
    dom
}

fn copy_node(doc: &Document, id: NodeId, parent: usize, dom: &mut Dom) {
    if dom.nodes.len() >= MAX_NODES {
        return;
    }
    let index = dom.nodes.len();
    match &doc.nodes[id].kind {
        NodeKind::Document => {}
        NodeKind::Text(text) => dom.nodes.push(DNode::text(text)),
        NodeKind::Element { tag, attrs } => {
            let mut node = DNode::element(tag);
            node.attrs = attrs.clone();
            dom.nodes.push(node);
        }
    }
    dom.nodes[index].parent = Some(parent);
    dom.nodes[parent].children.push(index);
    for &child in &doc.nodes[id].children {
        copy_node(doc, child, index, dom);
    }
}

fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

fn escape_attr(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn serialize_dom(dom: &Dom) -> String {
    let mut out = String::with_capacity(4096);
    for &child in &dom.nodes[0].children {
        serialize_node(dom, child, &mut out, 0);
    }
    out
}

fn serialize_node(dom: &Dom, id: usize, out: &mut String, depth: usize) {
    if depth > 200 {
        return;
    }
    let Some(node) = dom.nodes.get(id) else {
        return;
    };
    let Some(tag) = &node.tag else {
        escape_text(&node.text, out);
        return;
    };
    if tag == "script" {
        return;
    }
    out.push('<');
    out.push_str(tag);
    for (name, value) in &node.attrs {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape_attr(value, out);
        out.push('"');
    }
    if node.listener {
        out.push_str(" data-js=\"");
        out.push_str(&id.to_string());
        out.push('"');
    }
    out.push('>');
    if VOID.contains(&tag.as_str()) {
        return;
    }
    for &child in &node.children {
        serialize_node(dom, child, out, depth + 1);
    }
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

// -------------------------------------------------------------- selectors

fn attr<'a>(node: &'a DNode, name: &str) -> Option<&'a str> {
    node.attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn classes(node: &DNode) -> Vec<&str> {
    attr(node, "class")
        .unwrap_or("")
        .split_whitespace()
        .collect()
}

fn matches_compound(dom: &Dom, id: usize, part: &str) -> bool {
    let Some(node) = dom.nodes.get(id) else {
        return false;
    };
    if node.tag.is_none() {
        return false;
    }
    let mut rest = part;
    // tag name
    let tag_len = rest.find(selector_separator).unwrap_or(rest.len());
    if tag_len > 0 {
        let tag = &rest[..tag_len];
        if !tag.eq_ignore_ascii_case("any") && node.tag.as_deref() != Some(tag) {
            return false;
        }
        rest = &rest[tag_len..];
    }
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('#') {
            let end = after.find(selector_separator).unwrap_or(after.len());
            if attr(node, "id") != Some(&after[..end]) {
                return false;
            }
            rest = &after[end..];
        } else if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(selector_separator).unwrap_or(after.len());
            if !classes(node).contains(&&after[..end]) {
                return false;
            }
            rest = &after[end..];
        } else if let Some(after) = rest.strip_prefix('[') {
            let Some(end) = after.find(']') else {
                return false;
            };
            let inner = &after[..end];
            let (name, want) = match inner.split_once('=') {
                Some((n, v)) => (n, Some(v.trim_matches('"'))),
                None => (inner, None),
            };
            match (attr(node, name.trim()), want) {
                (None, _) => return false,
                (Some(_), Some(v)) if attr(node, name.trim()) != Some(v) => return false,
                _ => {}
            }
            rest = &after[end + 1..];
        } else {
            // Unsupported pseudo class: does not match.
            return false;
        }
    }
    true
}

fn selector_parts(selector: &str) -> Vec<(bool, String)> {
    // true = direct child combinator, false = descendant.
    let mut out = Vec::new();
    let mut child = false;
    for token in selector.split_whitespace() {
        if token == ">" {
            child = true;
            continue;
        }
        out.push((child, token.to_string()));
        child = false;
    }
    out
}

fn matches_selector(dom: &Dom, id: usize, selector: &str) -> bool {
    let parts = selector_parts(selector);
    let Some((child, last)) = parts.last() else {
        return false;
    };
    if !matches_compound(dom, id, last) {
        return false;
    }
    let mut current = id;
    let mut index = parts.len() as isize - 2;
    let mut direct = *child;
    while index >= 0 {
        let (next_direct, part) = &parts[index as usize];
        if direct {
            let Some(parent) = dom.nodes[current].parent else {
                return false;
            };
            if parent == 0 || !matches_compound(dom, parent, part) {
                return false;
            }
            current = parent;
        } else {
            let mut found = None;
            let mut cur = dom.nodes[current].parent;
            while let Some(p) = cur {
                if p == 0 {
                    break;
                }
                if matches_compound(dom, p, part) {
                    found = Some(p);
                    break;
                }
                cur = dom.nodes[p].parent;
            }
            let Some(p) = found else {
                return false;
            };
            current = p;
        }
        direct = *next_direct;
        index -= 1;
    }
    true
}

fn find_all(dom: &Dom, selector: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for id in 0..dom.nodes.len() {
        if dom.nodes[id].tag.is_some() && id != 0 && matches_selector(dom, id, selector) {
            out.push(id);
        }
    }
    out
}

/// Walk every open node in document order (pre-order by tree, not by id).
fn walk(dom: &Dom, id: usize, out: &mut Vec<usize>, depth: usize) {
    if depth > 200 {
        return;
    }
    out.push(id);
    for &child in &dom.nodes[id].children {
        walk(dom, child, out, depth + 1);
    }
}

fn find_in_order(dom: &Dom, selector: &str, scope: Option<usize>) -> Option<usize> {
    let mut order = Vec::new();
    if let Some(scope_id) = scope {
        for &child in &dom.nodes[scope_id].children {
            walk(dom, child, &mut order, 0);
        }
    } else {
        walk(dom, 0, &mut order, 0);
    }
    order
        .into_iter()
        .find(|&id| dom.nodes[id].tag.is_some() && id != 0 && matches_selector(dom, id, selector))
}

// ------------------------------------------------------------ JS bridge

fn arg_string(value: &JsValue, ctx: &mut Context) -> String {
    value
        .to_string(ctx)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default()
}

fn arg_usize(value: &JsValue, ctx: &mut Context) -> usize {
    value
        .to_number(ctx)
        .map(|n| n as usize)
        .unwrap_or(usize::MAX)
}

fn js_str(value: &str) -> JsValue {
    JsValue::from(js_string!(value))
}

fn native_sel(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let selector = args.first().map(|v| arg_string(v, ctx)).unwrap_or_default();
    if selector.is_empty() {
        return Ok(JsValue::from(-1));
    }
    Ok(DOM.with(|d| {
        let dom = d.borrow();
        match find_in_order(&dom, &selector, None) {
            Some(id) => JsValue::from(id as i32),
            None => JsValue::from(-1),
        }
    }))
}

fn native_sel_all(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let selector = args.first().map(|v| arg_string(v, ctx)).unwrap_or_default();
    let mut out = String::from("[");
    DOM.with(|d| {
        let dom = d.borrow();
        for (i, id) in find_all(&dom, &selector).into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&id.to_string());
        }
    });
    out.push(']');
    Ok(js_str(&out))
}

fn native_sel_scoped(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let scope = args.first().map(|v| arg_usize(v, ctx)).unwrap_or(0);
    let selector = args.get(1).map(|v| arg_string(v, ctx)).unwrap_or_default();
    Ok(DOM.with(|d| {
        let dom = d.borrow();
        match find_in_order(&dom, &selector, Some(scope)) {
            Some(id) => JsValue::from(id as i32),
            None => JsValue::from(-1),
        }
    }))
}

fn native_text(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    Ok(DOM.with(|d| {
        let dom = d.borrow();
        match dom.nodes.get(id) {
            Some(node) => js_str(&node.text),
            None => js_str(""),
        }
    }))
}

fn native_set_text(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let mut text = args.get(1).map(|v| arg_string(v, ctx)).unwrap_or_default();
    if text.chars().count() > MAX_STRING {
        text = text.chars().take(MAX_STRING).collect();
    }
    DOM.with(|d| {
        let mut dom = d.borrow_mut();
        if let Some(node) = dom.nodes.get_mut(id) {
            if node.tag.is_some() {
                let children = core::mem::take(&mut node.children);
                for c in children {
                    dom.nodes[c].parent = None;
                }
                if dom.nodes.len() < MAX_NODES && !text.is_empty() {
                    let child = dom.nodes.len();
                    dom.nodes.push(DNode::text(&text));
                    dom.nodes[child].parent = Some(id);
                    dom.nodes[id].children.push(child);
                }
            } else {
                node.text = text;
            }
        }
    });
    Ok(JsValue::undefined())
}

fn native_html_get(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let mut out = String::new();
    DOM.with(|d| {
        let dom = d.borrow();
        if let Some(node) = dom.nodes.get(id) {
            for &child in &node.children {
                serialize_node(&dom, child, &mut out, 0);
            }
        }
    });
    Ok(js_str(&out))
}

fn native_style(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let prop = args.get(1).map(|v| arg_string(v, ctx)).unwrap_or_default();
    let value = args.get(2).map(|v| arg_string(v, ctx)).unwrap_or_default();
    if !prop.is_empty() {
        set_inline_style(id, &prop, &value);
    }
    Ok(JsValue::undefined())
}

fn set_inline_style(id: usize, prop: &str, value: &str) {
    let css_prop = match prop {
        "backgroundColor" => "background-color",
        "fontSize" => "font-size",
        "fontWeight" => "font-weight",
        "textAlign" => "text-align",
        "marginTop" => "margin-top",
        "marginBottom" => "margin-bottom",
        "paddingTop" => "padding-top",
        "paddingLeft" => "padding-left",
        other => other,
    };
    let allowed = [
        "color",
        "background-color",
        "background",
        "display",
        "font-size",
        "font-weight",
        "text-align",
        "width",
        "height",
        "margin",
        "margin-top",
        "margin-bottom",
        "padding",
        "padding-top",
        "padding-left",
        "border",
    ];
    if value.len() > 200 || !allowed.contains(&css_prop) {
        return;
    }
    DOM.with(|d| {
        let mut dom = d.borrow_mut();
        let Some(node) = dom.nodes.get_mut(id) else {
            return;
        };
        if node.tag.is_none() {
            return;
        }
        let mut style = attr(node, "style").unwrap_or("").to_string();
        if !style.is_empty() && !style.trim_end().ends_with(';') {
            style.push(';');
        }
        style.push_str(css_prop);
        style.push(':');
        style.push_str(value);
        if style.len() > 4000 {
            return;
        }
        if let Some(slot) = node.attrs.iter_mut().find(|(k, _)| k == "style") {
            slot.1 = style;
        } else {
            node.attrs.push(("style".to_string(), style));
        }
    });
}

fn native_attr_get(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let name = args.get(1).map(|v| arg_string(v, ctx)).unwrap_or_default();
    Ok(DOM.with(|d| {
        let dom = d.borrow();
        match dom.nodes.get(id).and_then(|n| attr(n, &name)) {
            Some(v) => js_str(v),
            None => JsValue::null(),
        }
    }))
}

fn native_attr_set(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let name = args.get(1).map(|v| arg_string(v, ctx)).unwrap_or_default();
    let value = args.get(2).map(|v| arg_string(v, ctx)).unwrap_or_default();
    if name.len() < 64 && value.len() < 4096 {
        DOM.with(|d| {
            let mut dom = d.borrow_mut();
            if let Some(node) = dom.nodes.get_mut(id) {
                if node.tag.is_some() {
                    if let Some(slot) = node.attrs.iter_mut().find(|(k, _)| *k == name) {
                        slot.1 = value;
                    } else {
                        node.attrs.push((name, value));
                    }
                }
            }
        });
    }
    Ok(JsValue::undefined())
}

fn native_class(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let name = args.get(1).map(|v| arg_string(v, ctx)).unwrap_or_default();
    let op = args.get(2).map(|v| arg_usize(v, ctx)).unwrap_or(0);
    let mut result = false;
    DOM.with(|d| {
        let mut dom = d.borrow_mut();
        let Some(node) = dom.nodes.get_mut(id) else {
            return;
        };
        if node.tag.is_none() || name.is_empty() {
            return;
        }
        let mut list: Vec<String> = attr(node, "class")
            .unwrap_or("")
            .split_whitespace()
            .map(String::from)
            .collect();
        let has = list.iter().any(|c| c == &name);
        match op {
            0 => {
                if !has {
                    list.push(name);
                }
            }
            1 => list.retain(|c| c != &name),
            2 => {
                if has {
                    list.retain(|c| c != &name);
                } else {
                    result = true;
                    list.push(name);
                }
            }
            _ => result = has,
        }
        let joined = list.join(" ");
        if let Some(slot) = node.attrs.iter_mut().find(|(k, _)| k == "class") {
            slot.1 = joined;
        } else {
            node.attrs.push(("class".to_string(), joined));
        }
    });
    Ok(JsValue::from(result))
}

fn node_tag(dom: &Dom, id: usize) -> String {
    dom.nodes
        .get(id)
        .and_then(|n| n.tag.clone())
        .unwrap_or_default()
}

fn native_create(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let tag = args
        .first()
        .map(|v| arg_string(v, ctx))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if tag.is_empty() || tag.len() > 32 {
        return Ok(JsValue::from(-1));
    }
    Ok(DOM.with(|d| {
        let mut dom = d.borrow_mut();
        if dom.nodes.len() >= MAX_NODES {
            return JsValue::from(-1);
        }
        let id = dom.nodes.len();
        dom.nodes.push(DNode::element(&tag));
        JsValue::from(id as i32)
    }))
}

fn native_create_text(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let mut text = args.first().map(|v| arg_string(v, ctx)).unwrap_or_default();
    if text.chars().count() > MAX_STRING {
        text = text.chars().take(MAX_STRING).collect();
    }
    Ok(DOM.with(|d| {
        let mut dom = d.borrow_mut();
        if dom.nodes.len() >= MAX_NODES {
            return JsValue::from(-1);
        }
        let id = dom.nodes.len();
        dom.nodes.push(DNode::text(&text));
        JsValue::from(id as i32)
    }))
}

fn native_append(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let parent = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let child = args.get(1).map(|v| arg_usize(v, ctx)).unwrap_or(usize::MAX);
    DOM.with(|d| {
        let mut dom = d.borrow_mut();
        if parent >= dom.nodes.len() || child >= dom.nodes.len() || parent == child {
            return;
        }
        // Reject a cycle.
        let mut cur = Some(parent);
        let mut guard = 0;
        while let Some(p) = cur {
            if p == child || guard > 300 {
                return;
            }
            cur = dom.nodes[p].parent;
            guard += 1;
        }
        if let Some(old) = dom.nodes[child].parent {
            dom.nodes[old].children.retain(|c| *c != child);
        }
        dom.nodes[child].parent = Some(parent);
        dom.nodes[parent].children.push(child);
    });
    Ok(JsValue::undefined())
}

fn native_remove(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    DOM.with(|d| {
        let mut dom = d.borrow_mut();
        let Some(parent) = dom.nodes.get(id).and_then(|n| n.parent) else {
            return;
        };
        dom.nodes[parent].children.retain(|c| *c != id);
        dom.nodes[id].parent = None;
    });
    Ok(JsValue::undefined())
}

fn native_on(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    DOM.with(|d| {
        let mut dom = d.borrow_mut();
        if let Some(node) = dom.nodes.get_mut(id) {
            if node.tag.is_some() {
                node.listener = true;
            }
        }
    });
    Ok(JsValue::from(true))
}

fn native_log(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let level = args.first().map(|v| arg_string(v, ctx)).unwrap_or_default();
    let text = args.get(1).map(|v| arg_string(v, ctx)).unwrap_or_default();
    log(format!("js {level}: {text}"));
    Ok(JsValue::undefined())
}

fn native_now(_this: &JsValue, _args: &[JsValue], _ctx: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(CLOCK.with(|c| c.get()) as f64))
}

fn native_location(_this: &JsValue, _args: &[JsValue], _ctx: &mut Context) -> JsResult<JsValue> {
    Ok(DOM.with(|d| js_str(&d.borrow().url)))
}

fn native_parent(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    Ok(DOM.with(|d| {
        let dom = d.borrow();
        match dom.nodes.get(id).and_then(|n| n.parent) {
            Some(p) if p != 0 => JsValue::from(p as i32),
            _ => JsValue::from(-1),
        }
    }))
}

fn native_children(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    let mut out = String::from("[");
    DOM.with(|d| {
        let dom = d.borrow();
        if let Some(node) = dom.nodes.get(id) {
            for (i, child) in node.children.iter().enumerate() {
                if dom.nodes[*child].tag.is_none() {
                    continue;
                }
                if out.len() > 1 {
                    out.push(',');
                }
                out.push_str(&child.to_string());
                let _ = i;
            }
        }
    });
    out.push(']');
    Ok(js_str(&out))
}

fn native_tag(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let id = args
        .first()
        .map(|v| arg_usize(v, ctx))
        .unwrap_or(usize::MAX);
    Ok(DOM.with(|d| {
        let dom = d.borrow();
        js_str(&node_tag(&dom, id).to_ascii_uppercase())
    }))
}

fn register_natives(ctx: &mut Context) -> JsResult<()> {
    type F = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;
    let list: [(&str, F); 19] = [
        ("__a_sel", native_sel),
        ("__a_sel_all", native_sel_all),
        ("__a_sel_scoped", native_sel_scoped),
        ("__a_text", native_text),
        ("__a_set_text", native_set_text),
        ("__a_html_get", native_html_get),
        ("__a_style", native_style),
        ("__a_attr_get", native_attr_get),
        ("__a_attr_set", native_attr_set),
        ("__a_class", native_class),
        ("__a_create", native_create),
        ("__a_create_text", native_create_text),
        ("__a_append", native_append),
        ("__a_remove", native_remove),
        ("__a_on", native_on),
        ("__a_log", native_log),
        ("__a_now", native_now),
        ("__a_location", native_location),
        ("__a_parent", native_parent),
    ];
    for (name, function) in list {
        ctx.register_global_callable(js_string!(name), 0, NativeFunction::from_fn_ptr(function))?;
    }
    ctx.register_global_callable(
        js_string!("__a_children"),
        0,
        NativeFunction::from_fn_ptr(native_children as F),
    )?;
    ctx.register_global_callable(
        js_string!("__a_tag"),
        0,
        NativeFunction::from_fn_ptr(native_tag as F),
    )?;
    Ok(())
}

// --------------------------------------------------------------- bootstrap

const BOOTSTRAP: &str = r##"
(function () {
  var listeners = {};
  var timers = [];
  var nextTimer = 1;
  var lastRun = 0;

  function Element(id) { this.__id = id; }
  function el(id) { return id < 0 ? null : new Element(id); }

  Object.defineProperties(Element.prototype, {
    id: {
      get: function () { return __a_attr_get(this.__id, 'id') || ''; },
      set: function (v) { __a_attr_set(this.__id, 'id', String(v)); }
    },
    tagName: { get: function () { return __a_tag(this.__id); } },
    textContent: {
      get: function () { return __a_text(this.__id); },
      set: function (v) { __a_set_text(this.__id, String(v)); }
    },
    innerHTML: {
      get: function () { return __a_html_get(this.__id); },
      set: function (v) { __a_set_text(this.__id, String(v)); }
    },
    innerText: {
      get: function () { return __a_text(this.__id); },
      set: function (v) { __a_set_text(this.__id, String(v)); }
    },
    value: {
      get: function () { return __a_attr_get(this.__id, 'value') || ''; },
      set: function (v) { __a_attr_set(this.__id, 'value', String(v)); }
    },
    children: {
      get: function () {
        var ids = JSON.parse(__a_children(this.__id));
        var out = [];
        for (var i = 0; i < ids.length; i++) out.push(new Element(ids[i]));
        return out;
      }
    },
    parentElement: {
      get: function () { return el(__a_parent(this.__id)); }
    }
  });

  Element.prototype.getAttribute = function (name) { return __a_attr_get(this.__id, name); };
  Element.prototype.setAttribute = function (name, value) { __a_attr_set(this.__id, name, String(value)); };
  Element.prototype.appendChild = function (child) { __a_append(this.__id, child.__id); return child; };
  Element.prototype.removeChild = function (child) { __a_remove(child.__id); return child; };
  Element.prototype.remove = function () { __a_remove(this.__id); };
  Element.prototype.addEventListener = function (type, fn) {
    if (typeof fn !== 'function') return;
    __a_on(this.__id, String(type));
    var key = this.__id + '|' + type;
    (listeners[key] || (listeners[key] = [])).push(fn);
  };
  Element.prototype.removeEventListener = function (type, fn) {
    var key = this.__id + '|' + type;
    var list = listeners[key];
    if (!list) return;
    var i = list.indexOf(fn);
    if (i >= 0) list.splice(i, 1);
  };
  Element.prototype.dispatchEvent = function (event) {
    __a_dispatch(this.__id, event && event.type ? String(event.type) : 'click');
    return true;
  };
  Element.prototype.click = function () { __a_dispatch(this.__id, 'click'); };
  Element.prototype.querySelector = function (sel) { return el(__a_sel_scoped(this.__id, String(sel))); };
  Element.prototype.querySelectorAll = function (sel) {
    var all = JSON.parse(__a_sel_all(String(sel)));
    var out = [];
    for (var i = 0; i < all.length; i++) out.push(new Element(all[i]));
    return out;
  };
  Element.prototype.getBoundingClientRect = function () {
    return { x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0 };
  };

  function ClassList(id) { this.__id = id; }
  ClassList.prototype.add = function (name) { __a_class(this.__id, String(name), 0); };
  ClassList.prototype.remove = function (name) { __a_class(this.__id, String(name), 1); };
  ClassList.prototype.toggle = function (name) { return __a_class(this.__id, String(name), 2); };
  ClassList.prototype.contains = function (name) { return __a_class(this.__id, String(name), 3); };
  ClassList.prototype.toString = function () { return __a_attr_get(this.__id, 'class') || ''; };

  function Style(id) { this.__id = id; }
  Style.prototype.setProperty = function (name, value) { __a_style(this.__id, String(name), String(value)); };
  Style.prototype.getPropertyValue = function () { return ''; };

  Object.defineProperties(Element.prototype, {
    classList: { get: function () { return new ClassList(this.__id); } },
    className: {
      get: function () { return __a_attr_get(this.__id, 'class') || ''; },
      set: function (v) { __a_attr_set(this.__id, 'class', String(v)); }
    },
    style: { get: function () {
      var s = new Style(this.__id);
      ['color','background','backgroundColor','display','fontSize','fontWeight','textAlign','width','height','margin','padding','border'].forEach(function (p) {
        Object.defineProperty(s, p, {
          get: function () { return ''; },
          set: function (v) { __a_style(this.__id, p, String(v)); }
        });
      }, this);
      return s;
    } }
  });

  var document = {
    querySelector: function (sel) { return el(__a_sel(String(sel))); },
    querySelectorAll: function (sel) {
      var all = JSON.parse(__a_sel_all(String(sel)));
      var out = [];
      for (var i = 0; i < all.length; i++) out.push(new Element(all[i]));
      return out;
    },
    getElementById: function (id) { return el(__a_sel('#' + String(id))); },
    getElementsByTagName: function (tag) { return document.querySelectorAll(String(tag)); },
    getElementsByClassName: function (name) { return document.querySelectorAll('.' + String(name)); },
    createElement: function (tag) { return el(__a_create(String(tag))); },
    createTextNode: function (text) { return el(__a_create_text(String(text))); },
    addEventListener: function (type, fn) {
      if (typeof fn !== 'function') return;
      __a_on(0, String(type));
      (listeners['0|' + type] || (listeners['0|' + type] = [])).push(fn);
    },
    body: null,
    head: null,
    documentElement: null,
    readyState: 'complete'
  };
  Object.defineProperty(document, 'title', {
    get: function () { var t = __a_sel('title'); return t < 0 ? '' : __a_text(t); },
    set: function (v) { var t = __a_sel('title'); if (t >= 0) __a_set_text(t, String(v)); }
  });

  var location = {
    href: __a_location(),
    pathname: '',
    hash: '',
    search: '',
    assign: function () {},
    replace: function () {},
    reload: function () {}
  };
  try {
    var u = new URL(location.href);
    location.pathname = u.pathname;
    location.hash = u.hash;
    location.search = u.search;
  } catch (e) {}

  var history = {
    pushState: function () {},
    replaceState: function () {},
    back: function () {},
    forward: function () {},
    length: 1
  };

  function console_log(level) {
    return function () {
      var parts = [];
      for (var i = 0; i < arguments.length; i++) {
        var a = arguments[i];
        parts.push(typeof a === 'object' && a !== null ? JSON.stringify(a) : String(a));
      }
      __a_log(level, parts.join(' '));
    };
  }
  var console = {
    log: console_log('log'),
    info: console_log('info'),
    warn: console_log('warn'),
    error: console_log('error'),
    debug: console_log('log')
  };

  function setTimeout(fn, delay) {
    var id = nextTimer++;
    timers.push({ id: id, due: __a_now() + (Number(delay) || 0), fn: fn });
    return id;
  }
  function clearTimeout(id) {
    for (var i = 0; i < timers.length; i++) {
      if (timers[i].id === id) { timers.splice(i, 1); return; }
    }
  }
  function setInterval(fn, delay) { return setTimeout(fn, delay); }
  function clearInterval(id) { clearTimeout(id); }

  function dispatch_to(id, type) {
    var key = id + '|' + type;
    var list = listeners[key];
    var target = el(id);
    var event = {
      type: type,
      target: target,
      currentTarget: target,
      defaultPrevented: false,
      preventDefault: function () { this.defaultPrevented = true; },
      stopPropagation: function () {}
    };
    if (list) {
      for (var i = 0; i < list.length; i++) {
        try { list[i].call(target, event); }
        catch (e) { __a_log('error', 'listener: ' + String(e && e.message ? e.message : e)); }
      }
    }
    var parent = __a_parent(id);
    while (parent > 0) {
      var pk = parent + '|' + type;
      var pl = listeners[pk];
      if (pl) {
        for (var j = 0; j < pl.length; j++) {
          try { pl[j].call(el(parent), event); }
          catch (e2) { __a_log('error', 'listener: ' + String(e2 && e2.message ? e2.message : e2)); }
        }
      }
      parent = __a_parent(parent);
    }
    var dl = listeners['0|' + type];
    if (dl) {
      for (var k = 0; k < dl.length; k++) {
        try { dl[k].call(document, event); }
        catch (e3) { __a_log('error', 'listener: ' + String(e3 && e3.message ? e3.message : e3)); }
      }
    }
  }

  function tick() {
    var now = __a_now();
    var due = [];
    var keep = [];
    for (var i = 0; i < timers.length; i++) {
      if (timers[i].due <= now) due.push(timers[i]); else keep.push(timers[i]);
    }
    timers = keep;
    for (var j = 0; j < due.length; j++) {
      try { due[j].fn(); }
      catch (e) { __a_log('error', 'timer: ' + String(e && e.message ? e.message : e)); }
    }
    lastRun = now;
    return due.length;
  }

  var window = {
    document: document,
    location: location,
    history: history,
    console: console,
    setTimeout: setTimeout,
    clearTimeout: clearTimeout,
    setInterval: setInterval,
    clearInterval: clearInterval,
    addEventListener: document.addEventListener,
    removeEventListener: function () {},
    innerWidth: 1024,
    innerHeight: 768,
    devicePixelRatio: 1,
    scrollTo: function () {},
    alert: function (message) { __a_log('log', 'alert: ' + String(message)); },
    getComputedStyle: function (node) { return node && node.style ? node.style : {}; },
    requestAnimationFrame: function (fn) { return setTimeout(function () { fn(__a_now()); }, 16); },
    Promise: Promise
  };

  globalThis.window = window;
  globalThis.document = document;
  globalThis.location = location;
  globalThis.history = history;
  globalThis.console = console;
  globalThis.setTimeout = setTimeout;
  globalThis.clearTimeout = clearTimeout;
  globalThis.setInterval = setInterval;
  globalThis.clearInterval = clearInterval;
  globalThis.addEventListener = document.addEventListener;
  globalThis.__a_dispatch = dispatch_to;
  globalThis.__a_run_timers = tick;

  document.body = document.querySelector('body');
  document.head = document.querySelector('head');
  document.documentElement = document.querySelector('html');
  globalThis.DOMContentLoaded = true;
})();
"##;

// ------------------------------------------------------------------- engine

/// One live page with its JavaScript context. Dropped on the next navigation.
pub struct PageEngine {
    ctx: Context,
    logs_seen: usize,
}

impl PageEngine {
    /// Build the DOM, install the browser API, and run the inline scripts.
    pub fn new(html: &str, url: &str, now_ms: u32) -> PageEngine {
        CLOCK.with(|c| c.set(now_ms as u64));
        LOGS.with(|l| l.borrow_mut().clear());
        let doc = Document::parse(html);
        let mut dom = from_document(&doc);
        dom.url = url.to_string();
        DOM.with(|d| *d.borrow_mut() = dom);

        let mut ctx = Context::builder()
            .clock(Rc::new(HostClock))
            .build()
            .expect("boa context");
        let _ = register_natives(&mut ctx);
        let mut engine = PageEngine { ctx, logs_seen: 0 };
        engine.eval(0, BOOTSTRAP, "bootstrap");
        // Inline scripts in document order.
        let scripts: Vec<NodeId> = doc
            .find_all("script")
            .into_iter()
            .filter(|id| doc.attr(*id, "src").is_none())
            .filter(|id| {
                doc.attr(*id, "type")
                    .map(|t| {
                        let t = t.to_ascii_lowercase();
                        t.is_empty() || t.contains("javascript") || t.contains("ecmascript")
                    })
                    .unwrap_or(true)
            })
            .collect();
        for (i, id) in scripts.iter().enumerate() {
            let source = doc.text_content(*id);
            if source.trim().is_empty() {
                continue;
            }
            if source.len() > 512 * 1024 {
                log(format!("js script {i}: skipped, over 512 KiB"));
                continue;
            }
            engine.eval(i + 1, &source, "script");
        }
        engine
    }

    fn eval(&mut self, index: usize, source: &str, kind: &str) {
        self.limit();
        match self.ctx.eval(Source::from_bytes(source)) {
            Ok(_) => {}
            Err(error) => {
                let text = error.to_string();
                let first = text.lines().next().unwrap_or("script error");
                let first = if text.to_ascii_lowercase().contains("iteration") {
                    "stopped by the loop budget"
                } else {
                    first
                };
                if kind == "bootstrap" {
                    log(format!("js bootstrap failed: {first}"));
                } else {
                    log(format!("js {kind} {index}: {first}"));
                }
            }
        }
    }

    fn limit(&mut self) {
        let limits = self.ctx.runtime_limits_mut();
        limits.set_loop_iteration_limit(LOOP_LIMIT);
        limits.set_stack_size_limit(STACK_BYTES);
        limits.set_recursion_limit(RECURSION_LIMIT);
    }

    /// Serialised DOM after the scripts ran.
    pub fn html(&self) -> String {
        DOM.with(|d| serialize_dom(&d.borrow()))
    }

    /// Fire the listeners of one element. Returns true when the DOM can change.
    pub fn dispatch_click(&mut self, id: u32, now_ms: u32) -> bool {
        CLOCK.with(|c| c.set(now_ms as u64));
        self.limit();
        let source = format!("__a_dispatch({id}, 'click');");
        match self.ctx.eval(Source::from_bytes(&source)) {
            Ok(_) => true,
            Err(error) => {
                let text = error.to_string();
                log(format!(
                    "js click {id}: {}",
                    text.lines().next().unwrap_or("listener error")
                ));
                false
            }
        }
    }

    /// Run due timers. Returns the number of callbacks that ran.
    pub fn tick(&mut self, now_ms: u32) -> usize {
        CLOCK.with(|c| c.set(now_ms as u64));
        self.limit();
        match self.ctx.eval(Source::from_bytes("__a_run_timers();")) {
            Ok(value) => value.to_number(&mut self.ctx).unwrap_or(0.0) as usize,
            Err(error) => {
                let text = error.to_string();
                log(format!(
                    "js timer: {}",
                    text.lines().next().unwrap_or("timer error")
                ));
                0
            }
        }
    }

    /// New log lines since the previous call.
    pub fn take_logs(&mut self) -> Vec<String> {
        LOGS.with(|l| {
            let mut logs = l.borrow_mut();
            let at = self.logs_seen.min(logs.len());
            let fresh = logs.split_off(at);
            self.logs_seen = logs.len();
            fresh
        })
    }
}

/// Run a document without keeping the engine. Used by unit tests and by the
/// first paint path when timers are not needed yet.
pub fn render_once(html: &str, url: &str, now_ms: u32) -> (String, Vec<String>) {
    let mut engine = PageEngine::new(html, url, now_ms);
    let out = engine.html();
    (out, engine.take_logs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_list_from_script() {
        let html = r#"<body><ul id="list"></ul><script>
          var ul = document.getElementById('list');
          for (var i = 1; i <= 3; i++) {
            var li = document.createElement('li');
            li.textContent = 'Item ' + i;
            ul.appendChild(li);
          }
        </script></body>"#;
        let (out, logs) = render_once(html, "http://test/", 0);
        assert!(out.contains("<li>Item 1</li>"), "{out}");
        assert!(out.contains("<li>Item 3</li>"), "{out}");
        assert!(logs.is_empty(), "{logs:?}");
    }

    #[test]
    fn click_updates_text_and_class() {
        let html = r#"<body><p id="out">before</p><button id="b">Go</button><script>
          document.getElementById('b').addEventListener('click', function () {
            document.getElementById('out').textContent = 'after';
            document.getElementById('out').classList.add('hit');
          });
        </script></body>"#;
        let mut engine = PageEngine::new(html, "http://test/", 0);
        let id = DOM.with(|d| find_in_order(&d.borrow(), "#b", None).unwrap() as u32);
        assert!(engine.dispatch_click(id, 10));
        let out = engine.html();
        assert!(out.contains("after"), "{out}");
        assert!(out.contains("class=\"hit\""), "{out}");
        assert!(out.contains(&format!("data-js=\"{id}\"")), "{out}");
    }

    #[test]
    fn timers_wait_for_their_deadline() {
        let html = r#"<body><p id="t">0</p><script>
          setTimeout(function () { document.getElementById('t').textContent = 'late'; }, 50);
        </script></body>"#;
        let mut engine = PageEngine::new(html, "http://test/", 0);
        assert!(engine.html().contains(">0<"));
        assert_eq!(engine.tick(10), 0);
        assert_eq!(engine.tick(60), 1);
        assert!(engine.html().contains("late"));
    }

    #[test]
    fn a_runaway_loop_is_stopped() {
        let html = r#"<body><p>safe</p><script>while (true) {}</script></body>"#;
        let start = std::time::Instant::now();
        let (out, logs) = render_once(html, "http://test/", 0);
        let elapsed = start.elapsed();
        assert!(out.contains("safe"));
        assert!(logs.iter().any(|l| l.contains("js script 1")), "{logs:?}");
        assert!(elapsed.as_millis() < 1000, "{elapsed:?}");
    }

    #[test]
    fn selector_subset_and_inner_html_are_plain_text() {
        let html = r#"<body><div class="a b" id="box"><p>one</p><p class="x">two</p></div><script>
          var box = document.querySelector('div.a.b');
          var x = document.querySelectorAll('#box .x');
          box.innerHTML = '<b>not markup</b>';
          box.setAttribute('data-count', String(x.length));
        </script></body>"#;
        let (out, _) = render_once(html, "http://test/", 0);
        assert!(out.contains("&lt;b&gt;not markup&lt;/b&gt;"), "{out}");
        assert!(out.contains("data-count=\"1\""), "{out}");
        assert!(!out.contains("<b>not markup</b>"));
    }

    #[test]
    fn style_and_attributes_reach_the_document() {
        let html = r#"<body><p id="p">x</p><script>
          var p = document.getElementById('p');
          p.style.color = '#ff0000';
          p.style.fontSize = '20px';
          p.setAttribute('title', 'hi');
          document.title = 'Changed';
        </script></body>"#;
        let (out, _) = render_once(html, "http://test/", 0);
        assert!(out.contains("color:#ff0000"), "{out}");
        assert!(out.contains("font-size:20px"), "{out}");
        assert!(out.contains("title=\"hi\""), "{out}");
    }

    #[test]
    fn a_throwing_script_does_not_stop_the_page() {
        let html = r#"<body><p id="ok">ok</p><script>throw new Error('boom')</script>
          <script>document.getElementById('ok').textContent = 'still here';</script></body>"#;
        let (out, logs) = render_once(html, "http://test/", 0);
        assert!(out.contains("still here"), "{out}");
        assert!(
            logs.iter()
                .any(|l| l.contains("boom") || l.contains("script")),
            "{logs:?}"
        );
    }
}
