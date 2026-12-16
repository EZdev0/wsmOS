//! Page model: parsing, styling, layout, painting, hit testing and history.

use crate::css::Stylesheet;
use crate::html::{Document, NodeId};
use crate::image::{self, Bitmap};
use crate::layout::{layout_document_with_images, ImageInfo, Item, Layout};
use crate::raster::Framebuffer;
use crate::style::{compute_styles_with_hover, ComputedStyle};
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
    /// The element under the pointer, matched by `:hover` on the next layout.
    hovered: Option<NodeId>,
    /// Decoded bitmaps, keyed by the raw `src` the document used.
    images: Vec<(String, Bitmap)>,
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
                if let Some(href) = doc.attr(l, "href") {
                    // Relative pages such as the bundled site have no absolute
                    // base URL; keep the raw href so the session can fetch it
                    // against the host origin.
                    let resolved = base
                        .as_ref()
                        .and_then(|b| b.resolve(href).ok())
                        .map(|u| u.to_string())
                        .unwrap_or_else(|| href.trim().to_string());
                    if !resolved.is_empty() && !stylesheet_urls.contains(&resolved) {
                        stylesheet_urls.push(resolved);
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
            hovered: None,
            images: Vec::new(),
            mono: url.starts_with("aurora://terminal"),
        }
    }

    /// Mark the hovered link node. Returns true when the node changed, so the
    /// session can request a fresh layout without repainting every pointer
    /// move. A point outside every link clears the state.
    pub fn set_hover(&mut self, x: i32, y: i32) -> bool {
        let node = self
            .layout
            .links
            .iter()
            .rev()
            .find(|link| x >= link.x && x < link.x + link.w && y >= link.y && y < link.y + link.h)
            .map(|link| link.node);
        if node == self.hovered {
            return false;
        }
        self.hovered = node;
        self.dirty = true;
        true
    }

    pub fn hovered(&self) -> Option<NodeId> {
        self.hovered
    }

    /// The script element under a document coordinate, if any. The layout
    /// records one box for each element that has an event listener.
    pub fn js_target_at(&self, x: i32, y: i32) -> Option<u32> {
        let hit =
            |bx: i32, by: i32, bw: i32, bh: i32| x >= bx && x < bx + bw && y >= by && y < by + bh;
        let id_of = |node| {
            self.doc
                .attr(node, "data-js")
                .and_then(|value| value.trim().parse::<u32>().ok())
        };
        for (node, bx, by, bw, bh) in self.layout.node_boxes.iter().rev() {
            if hit(*bx, *by, *bw, *bh) {
                if let Some(id) = id_of(*node) {
                    return Some(id);
                }
            }
        }
        for link in self.layout.links.iter().rev() {
            if hit(link.x, link.y, link.w, link.h) {
                if let Some(id) = id_of(link.node) {
                    return Some(id);
                }
            }
        }
        self.layout
            .js_boxes
            .iter()
            .rev()
            .find(|b| hit(b.x, b.y, b.w, b.h))
            .map(|b| b.id)
    }

    /// Whether the link at a document coordinate carries `target=_blank`.
    pub fn is_target_blank(&self, x: i32, y: i32) -> bool {
        let Some(link) = self
            .layout
            .links
            .iter()
            .rev()
            .find(|l| x >= l.x && x < l.x + l.w && y >= l.y && y < l.y + l.h)
        else {
            return false;
        };
        matches!(self.doc.attr(link.node, "target"), Some(value) if value.trim().eq_ignore_ascii_case("_blank"))
    }

    /// Vertical scroll offset for a same-page `#id` anchor. The layout keeps
    /// text positions; the first text item after the target element marks the
    /// offset. Unknown ids return the top of the page.
    pub fn anchor_offset(&self, id: &str) -> i32 {
        if id.is_empty() {
            return 0;
        }
        let target = self
            .doc
            .nodes
            .iter()
            .enumerate()
            .find_map(|(index, node)| match &node.kind {
                crate::html::NodeKind::Element { attrs, .. }
                    if attrs
                        .iter()
                        .any(|(name, value)| name == "id" && value == id) =>
                {
                    Some(index)
                }
                _ => None,
            });
        let Some(target) = target else {
            return 0;
        };
        let text = self.doc.text_content(target);
        let needle: String = text.trim().chars().take(24).collect();
        if needle.is_empty() {
            return 0;
        }
        for item in &self.layout.items {
            if let Item::Text { y, text, .. } = item {
                if !text.trim().is_empty() && needle.contains(text.trim()) {
                    return (*y - 16).max(0);
                }
            }
        }
        0
    }

    /// Raw `src` values of every `<img>` in document order, without duplicates.
    pub fn image_sources(&self) -> Vec<String> {
        let mut out = Vec::new();
        for id in self.doc.find_all("img") {
            let src = self.doc.attr(id, "src").unwrap_or("").trim();
            if !src.is_empty() && !out.iter().any(|seen: &String| seen == src) {
                out.push(src.to_string());
            }
        }
        out
    }

    /// Accept the bytes the session fetched for one `<img src>`. BMP, PNG,
    /// and baseline JPEG are decoded; a bad response leaves the alt
    /// placeholder in place.
    pub fn add_image(&mut self, src: &str, bytes: &[u8]) -> bool {
        let Some(bitmap) = image::decode_image(bytes) else {
            return false;
        };
        if let Some(slot) = self.images.iter_mut().find(|(seen, _)| seen == src) {
            slot.1 = bitmap;
        } else {
            self.images.push((src.to_string(), bitmap));
        }
        self.dirty = true;
        true
    }

    fn image(&self, src: &str) -> Option<&Bitmap> {
        self.images
            .iter()
            .find(|(seen, _)| seen == src)
            .map(|(_, bitmap)| bitmap)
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
        self.styles = compute_styles_with_hover(&self.doc, &refs, self.hovered);
        let images: Vec<ImageInfo> = self
            .images
            .iter()
            .map(|(src, bitmap)| ImageInfo {
                src: src.clone(),
                width: bitmap.width,
                height: bitmap.height,
            })
            .collect();
        self.layout =
            layout_document_with_images(&self.doc, &self.styles, width, !self.mono, &images);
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
                Item::Image { x, y, w, h, src } => {
                    if let Some(bitmap) = self.image(src) {
                        image::draw_scaled(fb, bitmap, *x, *y - scroll_y, *w, *h);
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
                Item::Image {
                    x: ix,
                    y: iy,
                    w: iw,
                    h: ih,
                    src,
                } => {
                    if let Some(bitmap) = self.image(src) {
                        image::draw_scaled(fb, bitmap, x + *ix, y + *iy - scroll_y, *iw, *ih);
                    }
                }
            }
        }
        fb.reset_clip();
    }

    /// Link boxes with resolved targets, in document coordinates. The desktop
    /// status exposes these so the host checks can click a real link instead of
    /// guessing at glyph positions.
    pub fn link_boxes(&self) -> Vec<(String, i32, i32, i32, i32)> {
        let mut out: Vec<(String, i32, i32, i32, i32, NodeId)> = Vec::new();
        for link in &self.layout.links {
            let cx = link.x + (link.w / 2).max(0);
            let cy = link.y + (link.h / 2).max(0);
            let Some(href) = self.hit_test(cx, cy) else {
                continue;
            };
            if let Some(entry) = out.iter_mut().find(|entry| entry.5 == link.node) {
                let x = entry.1.min(link.x);
                let y = entry.2.min(link.y);
                let right = (entry.1 + entry.3).max(link.x + link.w);
                let bottom = (entry.2 + entry.4).max(link.y + link.h);
                entry.0 = href;
                entry.1 = x;
                entry.2 = y;
                entry.3 = right - x;
                entry.4 = bottom - y;
            } else {
                out.push((href, link.x, link.y, link.w, link.h, link.node));
            }
        }
        out.into_iter()
            .map(|(href, x, y, w, h, _)| (href, x, y, w, h))
            .collect()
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

    fn solid_bmp(width: i32, height: i32, color: u32) -> Vec<u8> {
        let stride = (width as usize * 3).div_ceil(4) * 4;
        let offset = 54usize;
        let pixel_bytes = stride * height as usize;
        let mut data = Vec::new();
        data.extend_from_slice(b"BM");
        data.extend_from_slice(&((offset + pixel_bytes) as u32).to_le_bytes());
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&(offset as u32).to_le_bytes());
        data.extend_from_slice(&40u32.to_le_bytes());
        data.extend_from_slice(&width.to_le_bytes());
        data.extend_from_slice(&height.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&24u16.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        data.extend_from_slice(&[0; 16]);
        let (red, green, blue) = (
            ((color >> 16) & 0xff) as u8,
            ((color >> 8) & 0xff) as u8,
            (color & 0xff) as u8,
        );
        for _ in 0..height {
            let mut line = Vec::new();
            for _ in 0..width {
                line.extend_from_slice(&[blue, green, red]);
            }
            while line.len() < stride {
                line.push(0);
            }
            data.extend_from_slice(&line);
        }
        data
    }

    #[test]
    fn hover_tracks_the_link_node_and_restyles_it() {
        let html = "<body style='margin:0'><p><a href='u'>link</a></p></body>";
        let mut page = Page::new("aurora://browser", html);
        page.add_stylesheet(
            "a{color:#000000;background:#ffffff}a:hover{color:#ff0000;background:#eeeeee}",
        );
        page.relayout(400);
        let link = page.doc.find_all("a")[0];
        let rect = page.layout().links.first().expect("link rect");
        let (x, y) = (rect.x + 1, rect.y + 1);
        assert!(page.set_hover(x, y));
        assert_eq!(page.hovered(), Some(link));
        page.relayout(400);
        let color = page
            .layout()
            .items
            .iter()
            .find_map(|item| match item {
                Item::Text { text, color, .. } if text == "link" => Some(*color),
                _ => None,
            })
            .expect("link text");
        assert_eq!(color, 0xff0000);
        assert!(page
            .layout()
            .items
            .iter()
            .any(|item| matches!(item, Item::Rect { color, .. } if *color == 0xeeeeee)));
        assert!(page.set_hover(400, 400));
        assert_eq!(page.hovered(), None);
        page.relayout(400);
        let color = page
            .layout()
            .items
            .iter()
            .find_map(|item| match item {
                Item::Text { text, color, .. } if text == "link" => Some(*color),
                _ => None,
            })
            .expect("link text");
        assert_eq!(color, 0x000000);
    }

    #[test]
    fn external_stylesheets_resolve_and_apply() {
        let mut page = Page::new(
            "http://x.org/dir/page.html",
            "<link rel=stylesheet href=style.css><p class=note>Hi</p>",
        );
        assert_eq!(page.stylesheet_urls, ["http://x.org/dir/style.css"]);
        page.add_stylesheet(".note{color:#123456}");
        page.relayout(300);
        let color = page
            .layout()
            .items
            .iter()
            .find_map(|item| match item {
                Item::Text { text, color, .. } if text == "Hi" => Some(*color),
                _ => None,
            })
            .expect("paragraph text");
        assert_eq!(color, 0x123456);

        // The bundled site has a relative URL, so the raw href must survive.
        let relative = Page::new(
            "site/index.html",
            "<link rel=stylesheet href=site.css><p class=note>x</p>",
        );
        assert_eq!(relative.stylesheet_urls, ["site.css"]);
    }

    #[test]
    fn decoded_images_get_real_boxes_and_paint() {
        let bytes = solid_bmp(10, 5, 0x336699);
        let mut page = Page::new(
            "site/page.html",
            "<body style='margin:0'><img src='pic.bmp' width='40' alt='Pic'></body>",
        );
        assert_eq!(page.image_sources(), ["pic.bmp"]);
        assert!(page.add_image("pic.bmp", &bytes));
        page.relayout(600);
        let (w, h, src) = page
            .layout()
            .items
            .iter()
            .find_map(|item| match item {
                Item::Image { w, h, src, .. } => Some((*w, *h, src.clone())),
                _ => None,
            })
            .expect("image item");
        assert_eq!((w, h), (40, 20));
        assert_eq!(src, "pic.bmp");

        let mut fb = Framebuffer::new(60, 30);
        fb.clear(0xffffff);
        page.paint_clipped(&mut fb, 0, 0, 0, 60, 30);
        assert_eq!(fb.get(10, 10), 0x336699);

        let mut wide = Page::new(
            "site/wide.html",
            "<body style='margin:0'><img src='pic.bmp' width='400'></body>",
        );
        wide.add_stylesheet("img{max-width:100%}");
        assert!(wide.add_image("pic.bmp", &bytes));
        wide.relayout(200);
        let (w, h) = wide
            .layout()
            .items
            .iter()
            .find_map(|item| match item {
                Item::Image { w, h, .. } => Some((*w, *h)),
                _ => None,
            })
            .expect("scaled image item");
        assert_eq!((w, h), (200, 100));
    }

    #[test]
    fn the_bundled_site_bitmap_becomes_a_real_image_box() {
        let html = include_str!("../../../../docs/preview/site/index.html");
        let css = include_str!("../../../../docs/preview/site/style.css");
        let mut page = Page::new("site/index.html", html);
        page.add_stylesheet(css);
        assert!(page.add_image(
            "img/coast.bmp",
            include_bytes!("../../../../docs/preview/site/img/coast.bmp")
        ));
        page.relayout(680);
        let image = page.layout().items.iter().find_map(|item| match item {
            Item::Image { w, h, .. } => Some((*w, *h)),
            _ => None,
        });
        assert!(
            image.is_some(),
            "no image item: {:?}",
            page.layout().items.len()
        );
        let (w, h) = image.unwrap();
        assert!(w > 100 && h > 50, "{w}x{h}");
    }

    #[test]
    fn missing_and_malformed_images_keep_the_alt_placeholder() {
        let mut page = Page::new(
            "site/gone.html",
            "<body style='margin:0'><img src='gone.bmp' alt='Missing'></body>",
        );
        assert!(!page.add_image("bad.bmp", b"not a bitmap"));
        page.relayout(300);
        assert!(!page
            .layout()
            .items
            .iter()
            .any(|item| matches!(item, Item::Image { .. })));
        assert!(page
            .layout()
            .items
            .iter()
            .any(|item| matches!(item, Item::Text { text, .. } if text == "Missing")));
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
