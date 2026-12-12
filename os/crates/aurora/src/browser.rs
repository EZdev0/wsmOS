//! Page model: parsing, styling, layout, painting, hit testing and history.

use crate::css::Stylesheet;
use crate::html::Document;
use crate::layout::{layout_document_with_font, Item, Layout};
use crate::raster::Framebuffer;
use crate::style::{compute_styles, ComputedStyle};
use crate::ui_text::{self, MONO};
use crate::url::Url;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub struct Page {
    pub url: String,
    pub title: String,
    pub doc: Document,
    sheets: Vec<Stylesheet>,
    /// External style sheets referenced by `<link rel=stylesheet>` (absolute URLs).
    pub stylesheet_urls: Vec<String>,
    styles: Vec<ComputedStyle>,
    layout: Layout,
    layout_w: i32,
    bg: u32,
    dirty: bool,
    /// The Terminal keeps the 8x8 raster face; every other page is sans.
    mono: bool,
}

#[derive(Default)]
pub struct Browser {
    pub page: Option<Page>,
    history: Vec<String>,
    pos: usize,
}

impl Page {
    pub fn new(url: &str, html: &str) -> Page {
        let doc = Document::parse(html);
        let mut sheets = Vec::new();
        for s in doc.find_all("style") {
            sheets.push(Stylesheet::parse(&doc.text_content(s)));
        }
        let base = Url::parse(url).ok();
        let mut stylesheet_urls = Vec::new();
        for l in doc.find_all("link") {
            let rel = doc.attr(l, "rel").unwrap_or("").to_ascii_lowercase();
            if rel.split_whitespace().any(|r| r == "stylesheet") {
                if let (Some(href), Some(b)) = (doc.attr(l, "href"), &base) {
                    if let Ok(u) = b.resolve(href) {
                        stylesheet_urls.push(u.to_string());
                    }
                }
            }
        }
        let title = doc.title().unwrap_or_else(|| url.to_string());
        Page {
            url: url.to_string(),
            title,
            doc,
            sheets,
            stylesheet_urls,
            styles: Vec::new(),
            layout: Layout::default(),
            layout_w: 0,
            bg: 0xFFFFFF,
            dirty: true,
            mono: url.starts_with("aurora://terminal"),
        }
    }

    pub fn add_stylesheet(&mut self, css: &str) {
        self.sheets.push(Stylesheet::parse(css));
        self.dirty = true;
    }

    pub fn relayout(&mut self, width: i32) {
        if !self.dirty && self.layout_w == width {
            return;
        }
        let refs: Vec<&Stylesheet> = self.sheets.iter().collect();
        self.styles = compute_styles(&self.doc, &refs);
        self.layout = layout_document_with_font(&self.doc, &self.styles, width, !self.mono);
        self.layout_w = width;
        self.dirty = false;
        self.bg = 0xFFFFFF;
        for tag in ["html", "body"] {
            if let Some(&id) = self.doc.find_all(tag).first() {
                if let Some(c) = self.styles[id].bg {
                    self.bg = c;
                }
            }
        }
    }

    pub fn content_height(&self) -> i32 {
        self.layout.height
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn background(&self) -> u32 {
        self.bg
    }

    pub fn paint(&self, fb: &mut Framebuffer, scroll_y: i32) {
        fb.reset_clip();
        fb.clear(self.bg);
        for item in &self.layout.items {
            match item {
                Item::Rect { x, y, w, h, color } => fb.fill_rect(*x, *y - scroll_y, *w, *h, *color),
                Item::Text {
                    x,
                    y,
                    text,
                    color,
                    scale,
                    font,
                    bold,
                    italic,
                } => {
                    let sy = *y - scroll_y;
                    if sy + 8 * scale < 0 || sy > fb.height {
                        continue;
                    }
                    if *font == MONO {
                        fb.draw_text(*x, sy, text, *color, *scale, *bold, *italic);
                    } else {
                        ui_text::draw(fb, ui_text::face_for(*font), *x, sy, text, *color, 255);
                    }
                }
            }
        }
    }

    /// Paint this document into a rectangle of another framebuffer.
    ///
    /// The compositor uses this to place the focused window's page inside its
    /// window. The clip keeps every glyph inside the content area, and the
    /// background is painted only inside that area.
    pub fn paint_clipped(
        &self,
        fb: &mut Framebuffer,
        scroll_y: i32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) {
        fb.set_clip(x, y, w, h);
        fb.fill_rect(x, y, w, h, self.bg);
        for item in &self.layout.items {
            match item {
                Item::Rect {
                    x: ix,
                    y: iy,
                    w: iw,
                    h: ih,
                    color,
                } => fb.fill_rect(x + *ix, y + *iy - scroll_y, *iw, *ih, *color),
                Item::Text {
                    x: ix,
                    y: iy,
                    text,
                    color,
                    scale,
                    font,
                    bold,
                    italic,
                } => {
                    let sy = y + *iy - scroll_y;
                    if sy + 8 * scale < y || sy > y + h {
                        continue;
                    }
                    if *font == MONO {
                        fb.draw_text(x + *ix, sy, text, *color, *scale, *bold, *italic);
                    } else {
                        ui_text::draw(fb, ui_text::face_for(*font), x + *ix, sy, text, *color, 255);
                    }
                }
            }
        }
        fb.reset_clip();
    }

    /// Return the (resolved) link target at a document coordinate.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<String> {
        let l = self
            .layout
            .links
            .iter()
            .rev()
            .find(|l| x >= l.x && x < l.x + l.w && y >= l.y && y < l.y + l.h)?;
        let raw = self.layout.hrefs.get(l.href)?;
        let lower = raw.trim().to_ascii_lowercase();
        if lower.starts_with("javascript:") || raw.trim().is_empty() {
            return None;
        }
        if lower.starts_with("about:") || lower.starts_with("file:") {
            return Some(raw.trim().to_string());
        }
        match Url::parse(&self.url) {
            Ok(base) => base.resolve(raw).ok().map(|u| u.to_string()),
            Err(_) => Some(raw.trim().to_string()),
        }
    }
}

impl Browser {
    pub fn new() -> Browser {
        Browser::default()
    }

    pub fn load_html(&mut self, url: &str, html: &str) {
        self.page = Some(Page::new(url, html));
    }

    /// Record a navigation in the history (drops the forward entries).
    pub fn visit(&mut self, url: &str) {
        if !self.history.is_empty() {
            self.history.truncate(self.pos + 1);
        }
        if self.history.last().map(|u| u.as_str()) != Some(url) {
            self.history.push(url.to_string());
        }
        self.pos = self.history.len() - 1;
    }

    /// Replace the current history entry (used for redirects).
    pub fn replace(&mut self, url: &str) {
        if self.history.is_empty() {
            self.visit(url);
        } else {
            self.history[self.pos] = url.to_string();
        }
    }

    pub fn can_back(&self) -> bool {
        self.pos > 0
    }

    pub fn can_forward(&self) -> bool {
        self.pos + 1 < self.history.len()
    }

    pub fn back(&mut self) -> Option<String> {
        if self.can_back() {
            self.pos -= 1;
            Some(self.history[self.pos].clone())
        } else {
            None
        }
    }

    pub fn forward(&mut self) -> Option<String> {
        if self.can_forward() {
            self.pos += 1;
            Some(self.history[self.pos].clone())
        } else {
            None
        }
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_navigation() {
        let mut b = Browser::new();
        b.visit("a");
        b.visit("b");
        b.visit("c");
        assert_eq!(b.back().as_deref(), Some("b"));
        assert_eq!(b.back().as_deref(), Some("a"));
        assert_eq!(b.back(), None);
        assert_eq!(b.forward().as_deref(), Some("b"));
        b.visit("d"); // drops "c"
        assert!(!b.can_forward());
        assert_eq!(b.history_len(), 3);
    }

    #[test]
    fn terminal_pre_text_wraps_whole_words_only() {
        use crate::layout::Item;
        let mut page = Page::new(
            "aurora://terminal",
            "<body style='margin:0'><pre>alpha beta gamma</pre></body>",
        );
        page.relayout(150);
        let mut lines: Vec<(i32, String)> = Vec::new();
        for item in &page.layout().items {
            if let Item::Text { y, x, text, .. } = item {
                if let Some((_, line)) = lines.iter_mut().find(|(line_y, _)| line_y == y) {
                    if *x > 20 {
                        line.push(' ');
                    }
                    line.push_str(text);
                } else {
                    lines.push((*y, text.clone()));
                }
            }
        }
        let texts: Vec<&str> = lines.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(texts, ["alpha", "beta", "gamma"]);

        let mut punctuation = Page::new(
            "aurora://terminal",
            "<body style='margin:0'><pre>alpha .</pre></body>",
        );
        punctuation.relayout(150);
        let first = punctuation
            .layout()
            .items
            .iter()
            .find_map(|item| match item {
                Item::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(first, "alpha.");

        // A long word ending in punctuation may be chunked, but the final
        // chunk must never be a lone punctuation glyph at any width.
        let mut long = Page::new(
            "aurora://terminal",
            "<body style='margin:0'><pre>abcdef.</pre></body>",
        );
        for width in 60..300 {
            long.relayout(width);
            for item in &long.layout().items {
                if let Item::Text { text, .. } = item {
                    assert!(
                        !matches!(text.as_str(), "." | "," | ";" | ":" | "!" | "?"),
                        "lone punctuation at width {width}"
                    );
                }
            }
        }
    }

    #[test]
    fn collects_stylesheet_urls_and_title() {
        let p = Page::new(
            "http://x.org/dir/page.html",
            "<title> Hello  World </title><link rel='stylesheet' href='../s.css'><link rel=icon href=i.png>",
        );
        assert_eq!(p.title, "Hello World");
        assert_eq!(p.stylesheet_urls, ["http://x.org/s.css"]);
    }
}
