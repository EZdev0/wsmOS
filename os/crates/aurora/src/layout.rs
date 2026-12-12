//! Layout engine: turns a styled DOM into a flat display list.
//!
//! Supports block flow with margin collapsing, inline formatting with word
//! wrapping and alignment, lists, tables (row based column sizing), replaced
//! element placeholders (images, buttons, inputs) and hyperlink hit regions.

use crate::html::{Document, NodeId, NodeKind};
use crate::style::{Align, ComputedStyle, Display, Length};
use crate::ui_text::{self, DISPLAY_KIND, DOC_KIND, DOC_SMALL_KIND, HEAD_KIND, MONO};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        color: u32,
    },
    Text {
        x: i32,
        y: i32,
        text: String,
        color: u32,
        scale: i32,
        /// `MONO` for the terminal, otherwise a UI face selector.
        font: u8,
        bold: bool,
        italic: bool,
    },
    Image {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        /// Raw `src` the page stored with `Page::add_image`.
        src: String,
    },
}

/// Size of one decoded image, supplied to layout so an `<img>` can reserve the
/// right box before it paints.
#[derive(Debug, Clone)]
pub struct ImageInfo {
    pub src: String,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Index into `Layout::hrefs`.
    pub href: usize,
    /// Owning `<a>` element, used to apply `:hover` to the real node.
    pub node: NodeId,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub items: Vec<Item>,
    pub links: Vec<LinkRect>,
    pub hrefs: Vec<String>,
    pub height: i32,
}

#[derive(Clone, Copy)]
struct Ts {
    color: u32,
    scale: i32,
    font: u8,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    lh: i32,
    /// Background of the nearest inline element, painted behind its text.
    bg: Option<u32>,
}

impl Ts {
    fn text_width(&self, text: &str) -> i32 {
        if self.font == MONO {
            text.chars().count() as i32 * 8 * self.scale
        } else {
            ui_text::width(ui_text::face_for(self.font), text)
        }
    }

    fn char_width(&self, c: char) -> i32 {
        if self.font == MONO {
            8 * self.scale
        } else {
            ui_text::kind_advance(self.font, c)
        }
    }

    fn text_height(&self) -> i32 {
        if self.font == MONO {
            8 * self.scale
        } else {
            ui_text::kind_height(self.font)
        }
    }
}

fn ui_font_for(size: i32) -> u8 {
    if size >= 32 {
        DISPLAY_KIND
    } else if size >= 19 {
        HEAD_KIND
    } else if size >= 13 {
        DOC_KIND
    } else {
        DOC_SMALL_KIND
    }
}

fn ts_of(st: &ComputedStyle, ui: bool) -> Ts {
    let scale = ((st.font_size + 4) / 8).max(1);
    let font = if ui { ui_font_for(st.font_size) } else { MONO };
    let text_height = if font == MONO {
        8 * scale
    } else {
        ui_text::kind_height(font)
    };
    Ts {
        color: st.color,
        scale,
        font,
        bold: st.bold,
        italic: st.italic,
        underline: st.underline,
        strike: st.strike,
        lh: (st.font_size * st.lh_pct / 100).max(text_height + 4),
        bg: st.bg,
    }
}

enum BoxKind {
    /// A decoded bitmap; the string is the raw `src`.
    Image(String),
    /// The alt-text frame used when no bitmap is available.
    ImagePlaceholder(String),
    Button(String),
    Input(String),
    Check,
}

#[derive(Clone, Copy)]
struct LinkTarget {
    index: usize,
    node: NodeId,
}

enum Atom {
    Word {
        text: String,
        ts: Ts,
        href: Option<LinkTarget>,
    },
    Space {
        ts: Ts,
        href: Option<LinkTarget>,
    },
    Break {
        ts: Ts,
    },
    Box {
        kind: BoxKind,
        w: i32,
        h: i32,
        ts: Ts,
        href: Option<LinkTarget>,
    },
}

enum FragKind {
    Text(String),
    Space,
    Box(BoxKind),
}

struct Frag {
    x: i32,
    w: i32,
    h: i32,
    lh: i32,
    kind: FragKind,
    ts: Ts,
    href: Option<LinkTarget>,
}

#[derive(Clone, Copy)]
struct Marker {
    ordered: bool,
    n: i32,
}

struct Ctx<'a> {
    doc: &'a Document,
    styles: &'a [ComputedStyle],
    out: Layout,
    cy: i32,
    pending: i32,
    href: Option<LinkTarget>,
    /// Use the proportional UI faces for text. The Terminal sets this false.
    ui_font: bool,
    images: &'a [ImageInfo],
    /// Background of the inline element currently being collected.
    inline_bg: Option<u32>,
    /// Column widths of the tables currently being laid out (innermost last).
    tables: Vec<Vec<i32>>,
}

/// Lay out the whole document for the given viewport width.
pub fn layout_document(doc: &Document, styles: &[ComputedStyle], viewport_w: i32) -> Layout {
    layout_document_with_font(doc, styles, viewport_w, true)
}

/// Lay out with an explicit face family. `ui_font = false` keeps the 8x8
/// raster font for the Terminal.
pub fn layout_document_with_font(
    doc: &Document,
    styles: &[ComputedStyle],
    viewport_w: i32,
    ui_font: bool,
) -> Layout {
    layout_document_with_images(doc, styles, viewport_w, ui_font, &[])
}

/// Lay out with the decoded images the page can paint. The slice only carries
/// dimensions; pixels stay in the page and are looked up by `src` at paint.
pub fn layout_document_with_images(
    doc: &Document,
    styles: &[ComputedStyle],
    viewport_w: i32,
    ui_font: bool,
    images: &[ImageInfo],
) -> Layout {
    let mut cx = Ctx {
        doc,
        styles,
        out: Layout::default(),
        cy: 0,
        pending: 0,
        href: None,
        ui_font,
        images,
        inline_bg: None,
        tables: Vec::new(),
    };
    cx.layout_children(0, 0, viewport_w.max(16));
    cx.cy += cx.pending;
    cx.out.height = cx.cy;
    cx.out
}

/// Distribute `target` pixels over columns given preferred and minimum widths.
fn fit_columns(prefs: &[i32], mins: &[i32], target: i32) -> Vec<i32> {
    let total: i32 = prefs.iter().sum();
    let mut out: Vec<i32> = prefs.to_vec();
    if out.is_empty() || total <= 0 {
        return out;
    }
    if total <= target {
        let extra = target - total;
        let mut given = 0;
        for (i, v) in out.iter_mut().enumerate() {
            let add = extra * prefs[i] / total;
            *v += add;
            given += add;
        }
        if let Some(last) = out.last_mut() {
            *last += extra - given;
        }
    } else {
        let min_sum: i32 = mins.iter().sum();
        if min_sum >= target {
            for (i, v) in out.iter_mut().enumerate() {
                *v = (mins[i] * target / min_sum.max(1)).max(4);
            }
        } else {
            let room = target - min_sum;
            let want = total - min_sum;
            for (i, v) in out.iter_mut().enumerate() {
                *v = mins[i] + (prefs[i] - mins[i]) * room / want.max(1);
            }
        }
    }
    out
}

fn parse_px(s: Option<&str>) -> Option<i32> {
    let s = s?.trim().trim_end_matches("px");
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i32>().ok().filter(|&v| v > 0)
}

/// Cut `text` to `max_width`, with a three-dot ellipsis when it does not fit.
fn is_orphan_punctuation(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}'))
}

fn clip_to_width(font: u8, text: &str, max_width: i32) -> String {
    if font == MONO {
        let max = (max_width / 7).max(0) as usize;
        return text.chars().take(max).collect();
    }
    let face = ui_text::face_for(font);
    if ui_text::width(face, text) <= max_width {
        return text.to_string();
    }
    let ellipsis = "...";
    let mut out = String::new();
    let mut used = ui_text::width(face, ellipsis);
    for c in text.chars() {
        let advance = ui_text::advance(face, c);
        if used + advance > max_width {
            break;
        }
        out.push(c);
        used += advance;
    }
    out.push_str(ellipsis);
    out
}

impl<'a> Ctx<'a> {
    fn href_index(&mut self, h: &str) -> usize {
        if let Some(i) = self.out.hrefs.iter().position(|x| x == h) {
            return i;
        }
        self.out.hrefs.push(h.to_string());
        self.out.hrefs.len() - 1
    }

    fn has_block_child(&self, id: NodeId) -> bool {
        for &c in &self.doc.nodes[id].children {
            if self.doc.tag(c).is_none() {
                continue;
            }
            match self.styles[c].display {
                Display::None => {}
                Display::Inline => {
                    if self.has_block_child(c) {
                        return true;
                    }
                }
                _ => return true,
            }
        }
        false
    }

    fn layout_children(&mut self, id: NodeId, x: i32, w: i32) {
        let doc = self.doc;
        let align = self.styles[id].align;
        let ordered = doc.tag(id) == Some("ol");
        let mut run: Vec<Atom> = Vec::new();
        let mut li = 0;
        for &c in &doc.nodes[id].children {
            self.collect(c, x, w, align, &mut run, ordered, &mut li);
        }
        self.flush_run(&mut run, x, w, align);
    }

    #[allow(clippy::too_many_arguments)]
    fn collect(
        &mut self,
        id: NodeId,
        x: i32,
        w: i32,
        align: Align,
        run: &mut Vec<Atom>,
        ordered: bool,
        li: &mut i32,
    ) {
        let doc = self.doc;
        let st = self.styles[id];
        match &doc.nodes[id].kind {
            NodeKind::Text(t) => {
                if !st.hidden {
                    self.text_atoms(t, &st, run);
                }
            }
            NodeKind::Element { tag, .. } => {
                if st.display == Display::None || st.hidden {
                    return;
                }
                let ts = ts_of(&st, self.ui_font);
                let tag = tag.as_str();
                if tag == "br" {
                    run.push(Atom::Break { ts });
                    return;
                }
                // `<img>` is a replaced element even when CSS asks for
                // `display:block`; the site stylesheet does exactly that.
                if tag == "img" {
                    if let Some(atom) = self.replaced(id, tag, &st, ts, w) {
                        run.push(atom);
                        return;
                    }
                }
                if st.display == Display::Inline {
                    if let Some(atom) = self.replaced(id, tag, &st, ts, w) {
                        run.push(atom);
                        return;
                    }
                }
                let saved = self.href;
                let saved_bg = self.inline_bg;
                if tag == "a" {
                    if let Some(h) = doc.attr(id, "href") {
                        self.href = Some(LinkTarget {
                            index: self.href_index(h),
                            node: id,
                        });
                    }
                }
                if st.display == Display::Inline {
                    if let Some(bg) = st.bg {
                        self.inline_bg = Some(bg);
                    }
                }
                let block_like = st.display != Display::Inline || self.has_block_child(id);
                if block_like {
                    self.flush_run(run, x, w, align);
                    let marker = if st.display == Display::ListItem && !st.list_none {
                        *li += 1;
                        Some(Marker { ordered, n: *li })
                    } else {
                        None
                    };
                    self.layout_block(id, x, w, marker, false);
                } else {
                    for &c in &doc.nodes[id].children {
                        self.collect(c, x, w, align, run, ordered, li);
                    }
                }
                self.href = saved;
                self.inline_bg = saved_bg;
            }
            NodeKind::Document => {}
        }
    }

    fn replaced(
        &mut self,
        id: NodeId,
        tag: &str,
        st: &ComputedStyle,
        ts: Ts,
        avail: i32,
    ) -> Option<Atom> {
        let doc = self.doc;
        let href = self.href;
        match tag {
            "img" => {
                let src = doc.attr(id, "src").unwrap_or("").trim().to_string();
                let alt = doc.attr(id, "alt").unwrap_or("").to_string();
                let aw = parse_px(doc.attr(id, "width")).or(match st.width {
                    Length::Px(p) if p > 0 => Some(p),
                    Length::Percent(p) => Some((avail * p / 100).max(1)),
                    _ => None,
                });
                let ah = parse_px(doc.attr(id, "height")).or(match st.height {
                    Length::Px(p) if p > 0 => Some(p),
                    _ => None,
                });
                if !src.is_empty() {
                    if let Some(info) = self.images.iter().find(|info| info.src == src) {
                        let iw = info.width.max(1);
                        let ih = info.height.max(1);
                        let (mut w, mut h) = match (aw, ah) {
                            (Some(w), Some(h)) => (w, h),
                            (Some(w), None) => (w, (w * ih / iw).max(1)),
                            (None, Some(h)) => ((h * iw / ih).max(1), h),
                            (None, None) => (iw, ih),
                        };
                        // `max-width:100%` and the content width cap preserve
                        // the aspect ratio instead of stretching the bitmap.
                        let max_w = match st.max_width {
                            Length::Px(p) => Some(p.max(0)),
                            Length::Percent(p) => Some((avail * p / 100).max(0)),
                            Length::Auto => None,
                        };
                        if let Some(limit) = max_w {
                            if limit > 0 && w > limit {
                                w = limit;
                                h = (w * ih / iw).max(1);
                            }
                        }
                        if avail > 0 && w > avail {
                            w = avail;
                            h = (w * ih / iw).max(1);
                        }
                        return Some(Atom::Box {
                            kind: BoxKind::Image(src),
                            w: w.clamp(1, 4000),
                            h: h.clamp(1, 4000),
                            ts,
                            href,
                        });
                    }
                }
                let dw = if alt.is_empty() {
                    48
                } else {
                    (alt.chars().count() as i32 * 8 + 8).min(320)
                };
                let w = aw.unwrap_or(dw).min(4000).min(avail.max(1));
                let h = ah
                    .unwrap_or(if aw.is_some() {
                        (w * 3 / 4).max(16)
                    } else {
                        24
                    })
                    .min(4000);
                Some(Atom::Box {
                    kind: BoxKind::ImagePlaceholder(alt),
                    w,
                    h,
                    ts,
                    href,
                })
            }
            "button" => {
                let label = crate::html::collapse_ws(&doc.text_content(id));
                let w = label.chars().count() as i32 * 8 * ts.scale + 16;
                Some(Atom::Box {
                    kind: BoxKind::Button(label),
                    w,
                    h: 8 * ts.scale + 10,
                    ts,
                    href,
                })
            }
            "input" => {
                let ty = doc.attr(id, "type").unwrap_or("text").to_ascii_lowercase();
                match ty.as_str() {
                    "hidden" => None,
                    "checkbox" | "radio" => Some(Atom::Box {
                        kind: BoxKind::Check,
                        w: 14,
                        h: 14,
                        ts,
                        href,
                    }),
                    "submit" | "button" | "reset" => {
                        let label = doc
                            .attr(id, "value")
                            .unwrap_or(if ty == "reset" { "Reset" } else { "Submit" })
                            .to_string();
                        let w = label.chars().count() as i32 * 8 * ts.scale + 16;
                        Some(Atom::Box {
                            kind: BoxKind::Button(label),
                            w,
                            h: 8 * ts.scale + 10,
                            ts,
                            href,
                        })
                    }
                    _ => {
                        let label = doc
                            .attr(id, "value")
                            .or(doc.attr(id, "placeholder"))
                            .unwrap_or("")
                            .to_string();
                        let chars = doc
                            .attr(id, "size")
                            .and_then(|s| s.parse::<i32>().ok())
                            .unwrap_or(20)
                            .clamp(4, 60);
                        Some(Atom::Box {
                            kind: BoxKind::Input(label),
                            w: chars * 8 * ts.scale / 2 + 8,
                            h: 8 * ts.scale + 10,
                            ts,
                            href,
                        })
                    }
                }
            }
            _ => None,
        }
    }

    fn text_atoms(&mut self, text: &str, st: &ComputedStyle, run: &mut Vec<Atom>) {
        let mut ts = ts_of(st, self.ui_font);
        ts.bg = ts.bg.or(self.inline_bg);
        let href = self.href;
        if st.pre {
            let text = text.strip_suffix('\n').unwrap_or(text);
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    run.push(Atom::Break { ts });
                }
                let line = line.trim_end_matches('\r');
                if line.is_empty() {
                    continue;
                }
                let mut exp = String::new();
                for ch in line.chars() {
                    if ch == '\t' {
                        let pad = 4 - exp.chars().count() % 4;
                        for _ in 0..pad {
                            exp.push(' ');
                        }
                    } else {
                        exp.push(ch);
                    }
                }
                // Preformatted lines still wrap on words; only a word wider
                // than the line is split, never a whole sentence.
                let mut first = true;
                for token in exp.split(' ') {
                    if token.is_empty() {
                        run.push(Atom::Space { ts, href });
                        first = false;
                        continue;
                    }
                    if is_orphan_punctuation(token)
                        && matches!(run.last(), Some(Atom::Space { .. }))
                    {
                        run.pop();
                    }
                    if is_orphan_punctuation(token) {
                        if let Some(Atom::Word { text, .. }) = run.last_mut() {
                            text.push_str(token);
                            continue;
                        }
                    }
                    if !first {
                        run.push(Atom::Space { ts, href });
                    }
                    run.push(Atom::Word {
                        text: token.to_string(),
                        ts,
                        href,
                    });
                    first = false;
                }
            }
            return;
        }
        let mut word = String::new();
        for ch in text.chars() {
            if ch.is_whitespace() && ch != '\u{a0}' {
                if !word.is_empty() {
                    run.push(Atom::Word {
                        text: core::mem::take(&mut word),
                        ts,
                        href,
                    });
                }
                if !matches!(run.last(), Some(Atom::Space { .. })) {
                    run.push(Atom::Space { ts, href });
                }
            } else if ch != '\u{200b}' && !ch.is_control() {
                word.push(ch);
            }
        }
        if !word.is_empty() {
            // A punctuation-only token must not be pushed onto a new line by
            // itself. Glue it to the previous word and drop the space.
            if is_orphan_punctuation(&word) {
                if matches!(run.last(), Some(Atom::Space { .. })) {
                    run.pop();
                }
                if let Some(Atom::Word { text, .. }) = run.last_mut() {
                    text.push_str(&word);
                    word.clear();
                }
            }
            if !word.is_empty() {
                run.push(Atom::Word {
                    text: word,
                    ts,
                    href,
                });
            }
        }
    }

    fn flush_run(&mut self, run: &mut Vec<Atom>, x: i32, w: i32, align: Align) {
        if run.is_empty() {
            return;
        }
        let atoms = core::mem::take(run);
        if atoms.iter().all(|a| matches!(a, Atom::Space { .. })) {
            return;
        }
        self.cy += self.pending;
        self.pending = 0;
        let mut line: Vec<Frag> = Vec::new();
        let mut lx = 0;
        for a in atoms {
            match a {
                Atom::Space { ts, href } => {
                    if line.is_empty() {
                        continue;
                    }
                    let sw = ts.text_width(" ");
                    if lx + sw > w {
                        self.end_line(&mut line, &mut lx, x, w, align, None);
                        continue;
                    }
                    line.push(Frag {
                        x: lx,
                        w: sw,
                        h: 0,
                        lh: ts.lh,
                        kind: FragKind::Space,
                        ts,
                        href,
                    });
                    lx += sw;
                }
                Atom::Break { ts } => {
                    self.end_line(&mut line, &mut lx, x, w, align, Some(ts.lh));
                }
                Atom::Word { text, ts, href } => {
                    let total = ts.text_width(&text);
                    if lx + total <= w {
                        line.push(Frag {
                            x: lx,
                            w: total,
                            h: 0,
                            lh: ts.lh,
                            kind: FragKind::Text(text),
                            ts,
                            href,
                        });
                        lx += total;
                    } else {
                        if !line.is_empty() {
                            self.end_line(&mut line, &mut lx, x, w, align, None);
                        }
                        if total <= w {
                            line.push(Frag {
                                x: 0,
                                w: total,
                                h: 0,
                                lh: ts.lh,
                                kind: FragKind::Text(text),
                                ts,
                                href,
                            });
                            lx = total;
                        } else {
                            // Only a word wider than the whole line is broken,
                            // and then between characters. A trailing chunk
                            // that is only punctuation is glued to the previous
                            // chunk so a lone "." never occupies its own line.
                            let mut chunks: Vec<String> = Vec::new();
                            let mut chunk = String::new();
                            let mut cwid = 0;
                            for c in text.chars() {
                                let aw = ts.char_width(c);
                                if !chunk.is_empty() && cwid + aw > w {
                                    chunks.push(core::mem::take(&mut chunk));
                                    cwid = 0;
                                }
                                chunk.push(c);
                                cwid += aw;
                            }
                            if !chunk.is_empty() {
                                chunks.push(chunk);
                            }
                            if chunks.len() > 1
                                && chunks
                                    .last()
                                    .map(|last| is_orphan_punctuation(last))
                                    .unwrap_or(false)
                            {
                                let last = chunks.pop().unwrap_or_default();
                                if let Some(previous) = chunks.last_mut() {
                                    previous.push_str(&last);
                                }
                            }
                            let count = chunks.len();
                            for (index, chunk) in chunks.into_iter().enumerate() {
                                let cwid = ts.text_width(&chunk);
                                line.push(Frag {
                                    x: lx,
                                    w: cwid,
                                    h: 0,
                                    lh: ts.lh,
                                    kind: FragKind::Text(chunk),
                                    ts,
                                    href,
                                });
                                lx += cwid;
                                if index + 1 < count {
                                    self.end_line(&mut line, &mut lx, x, w, align, None);
                                }
                            }
                        }
                    }
                }
                Atom::Box {
                    kind,
                    w: bw,
                    h: bh,
                    ts,
                    href,
                } => {
                    if lx + bw > w && !line.is_empty() {
                        self.end_line(&mut line, &mut lx, x, w, align, None);
                    }
                    line.push(Frag {
                        x: lx,
                        w: bw,
                        h: bh,
                        lh: bh,
                        kind: FragKind::Box(kind),
                        ts,
                        href,
                    });
                    lx += bw;
                }
            }
        }
        self.end_line(&mut line, &mut lx, x, w, align, None);
    }

    fn end_line(
        &mut self,
        line: &mut Vec<Frag>,
        lx: &mut i32,
        x: i32,
        w: i32,
        align: Align,
        forced: Option<i32>,
    ) {
        while matches!(
            line.last(),
            Some(Frag {
                kind: FragKind::Space,
                ..
            })
        ) {
            let f = line.pop().unwrap();
            *lx -= f.w;
        }
        if line.is_empty() {
            if let Some(lh) = forced {
                self.cy += lh;
            }
            *lx = 0;
            return;
        }
        let lh = line.iter().map(|f| f.lh.max(f.h)).max().unwrap_or(0);
        let off = match align {
            Align::Left => 0,
            Align::Center => ((w - *lx) / 2).max(0),
            Align::Right => (w - *lx).max(0),
        };
        let top = self.cy;
        for f in line.drain(..) {
            let fx = x + off + f.x;
            let fh = f.lh.max(f.h);
            let ybox = top + lh - fh;
            if let Some(h) = f.href {
                self.out.links.push(LinkRect {
                    x: fx,
                    y: top,
                    w: f.w,
                    h: lh,
                    href: h.index,
                    node: h.node,
                });
            }
            if let Some(bg) = f.ts.bg {
                self.out.items.push(Item::Rect {
                    x: fx,
                    y: ybox,
                    w: f.w,
                    h: fh,
                    color: bg,
                });
            }
            let th = f.ts.text_height();
            let gy = ybox + (fh - th) / 2;
            let baseline = if f.ts.font == MONO { gy } else { gy + th };
            let item_y = if f.ts.font == MONO { gy } else { baseline };
            match f.kind {
                FragKind::Text(t) => {
                    self.out.items.push(Item::Text {
                        x: fx,
                        y: item_y,
                        text: t,
                        color: f.ts.color,
                        scale: f.ts.scale,
                        font: f.ts.font,
                        bold: f.ts.bold,
                        italic: f.ts.italic,
                    });
                    self.decorations(fx, baseline, f.w, th, &f.ts);
                }
                FragKind::Space => self.decorations(fx, baseline, f.w, th, &f.ts),
                FragKind::Box(k) => self.draw_box(fx, top + lh - f.h, f.w, f.h, k, &f.ts),
            }
        }
        self.cy += lh;
        *lx = 0;
    }

    fn decorations(&mut self, x: i32, baseline: i32, w: i32, height: i32, ts: &Ts) {
        let th = (height / 14).max(1);
        if ts.underline {
            self.out.items.push(Item::Rect {
                x,
                y: baseline + 3,
                w,
                h: th,
                color: ts.color,
            });
        }
        if ts.strike {
            self.out.items.push(Item::Rect {
                x,
                y: baseline - height / 2,
                w,
                h: th,
                color: ts.color,
            });
        }
    }

    fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, fill: u32, border: u32) {
        self.out.items.push(Item::Rect {
            x,
            y,
            w,
            h,
            color: border,
        });
        self.out.items.push(Item::Rect {
            x: x + 1,
            y: y + 1,
            w: (w - 2).max(0),
            h: (h - 2).max(0),
            color: fill,
        });
    }

    fn draw_box(&mut self, x: i32, y: i32, w: i32, h: i32, kind: BoxKind, ts: &Ts) {
        match kind {
            BoxKind::Image(src) => {
                self.out.items.push(Item::Image { x, y, w, h, src });
            }
            BoxKind::ImagePlaceholder(alt) => {
                self.frame(x, y, w, h, 0xEEEEEE, 0x999999);
                if h >= 12 {
                    let t = clip_to_width(DOC_SMALL_KIND, &alt, (w - 8).max(0));
                    if !t.is_empty() {
                        self.out.items.push(Item::Text {
                            x: x + 4,
                            y: y + 14,
                            text: t,
                            color: 0x555555,
                            scale: 1,
                            font: DOC_SMALL_KIND,
                            bold: false,
                            italic: false,
                        });
                    }
                }
            }
            BoxKind::Button(label) => {
                self.frame(x, y, w, h, 0xE0E0E0, 0x707070);
                let th = ts.text_height();
                self.out.items.push(Item::Text {
                    x: x + 8,
                    y: y + (h + th) / 2 - 2,
                    text: label,
                    color: ts.color,
                    scale: ts.scale,
                    font: ts.font,
                    bold: false,
                    italic: false,
                });
            }
            BoxKind::Input(label) => {
                self.frame(x, y, w, h, 0xFFFFFF, 0x767676);
                let t = clip_to_width(ts.font, &label, (w - 8).max(0));
                let th = ts.text_height();
                let base = if ts.font == MONO {
                    y + (h - th) / 2
                } else {
                    y + (h + th) / 2 - 2
                };
                self.out.items.push(Item::Text {
                    x: x + 4,
                    y: base,
                    text: t,
                    color: 0x555555,
                    scale: ts.scale,
                    font: ts.font,
                    bold: false,
                    italic: false,
                });
            }
            BoxKind::Check => self.frame(x, y, w, h, 0xFFFFFF, 0x767676),
        }
    }

    fn draw_marker(&mut self, content_x: i32, top: i32, st: &ComputedStyle, m: Marker) {
        let ts = ts_of(st, self.ui_font);
        let lh = ts.lh;
        if m.ordered {
            let label = format!("{}.", m.n);
            let wpx = ts.text_width(&label);
            let th = ts.text_height();
            let y = if ts.font == MONO {
                top + (lh - th) / 2
            } else {
                top + (lh + th) / 2 - 2
            };
            self.out.items.push(Item::Text {
                x: content_x - wpx - 4,
                y,
                text: label,
                color: ts.color,
                scale: ts.scale,
                font: ts.font,
                bold: false,
                italic: false,
            });
        } else {
            let s = (st.font_size / 3).max(4);
            self.out.items.push(Item::Rect {
                x: content_x - s - st.font_size / 2,
                y: top + (lh - s) / 2,
                w: s,
                h: s,
                color: ts.color,
            });
        }
    }

    fn layout_block(&mut self, id: NodeId, x: i32, avail: i32, marker: Option<Marker>, fill: bool) {
        let st = self.styles[id];
        let res = |l: Length| -> Option<i32> {
            match l {
                Length::Px(p) => Some(p),
                Length::Percent(p) => Some(avail * p / 100),
                Length::Auto => None,
            }
        };
        let [mt_l, mr_l, mb_l, ml_l] = st.margin;
        let mt = res(mt_l).unwrap_or(0).max(0);
        let mb = res(mb_l).unwrap_or(0).max(0);
        let mlv = res(ml_l).unwrap_or(0).max(0);
        let mrv = res(mr_l).unwrap_or(0).max(0);
        let [pt, pr, pb, pl] = st.padding;
        let [bt, br, bb, bl] = st.border_w;
        let extras = pl + pr + bl + br;
        let mut content_w = if fill {
            (avail - extras).max(0)
        } else {
            match res(st.width) {
                Some(v) => v.max(0),
                None => (avail - mlv - mrv - extras).max(0),
            }
        };
        if !fill {
            if let Some(m) = res(st.max_width) {
                if content_w > m {
                    content_w = m.max(0);
                }
            }
        }
        let mut table_cols: Option<(Vec<i32>, Vec<i32>)> = None;
        if st.display == Display::Table {
            let (p, m) = self.table_columns(id, content_w);
            if st.width == Length::Auto {
                let tot: i32 = p.iter().sum();
                content_w = content_w.min(tot.max(1));
            }
            table_cols = Some((p, m));
        }
        let box_w = content_w + extras;
        let left_off = if fill {
            0
        } else if ml_l == Length::Auto {
            if mr_l == Length::Auto {
                ((avail - box_w) / 2).max(0)
            } else {
                (avail - box_w - mrv).max(0)
            }
        } else if st.display == Display::Table && box_w < avail {
            // shrink-to-fit tables follow the alignment of their container (<center>, align=...)
            let parent_align = self
                .doc
                .parent(id)
                .map(|p| self.styles[p].align)
                .unwrap_or(Align::Left);
            match parent_align {
                Align::Center => ((avail - box_w) / 2).max(0),
                Align::Right => (avail - box_w - mrv).max(0),
                Align::Left => mlv,
            }
        } else {
            mlv
        };
        let box_x = x + left_off;
        let content_x = box_x + bl + pl;

        self.pending = self.pending.max(mt);
        let has_box = st.bg.is_some() || bt > 0 || bb > 0 || bl > 0 || br > 0;
        if has_box
            || pt > 0
            || bt > 0
            || marker.is_some()
            || matches!(st.height, Length::Px(h) if h > 0)
        {
            self.cy += self.pending;
            self.pending = 0;
        }
        let box_top = self.cy;
        let bg_idx = st.bg.map(|c| {
            self.out.items.push(Item::Rect {
                x: box_x,
                y: box_top,
                w: box_w,
                h: 0,
                color: c,
            });
            self.out.items.len() - 1
        });
        self.cy += bt + pt;
        let content_top = self.cy;
        if let Some(m) = marker {
            self.draw_marker(content_x, content_top, &st, m);
        }
        if st.display == Display::TableRow {
            self.layout_table_row(id, content_x, content_w);
        } else if let Some((p, m)) = table_cols {
            self.tables.push(fit_columns(&p, &m, content_w));
            self.layout_children(id, content_x, content_w);
            self.tables.pop();
        } else {
            self.layout_children(id, content_x, content_w);
        }
        if let Length::Px(h) = st.height {
            let target = content_top + h.max(0);
            if matches!(
                st.display,
                Display::TableCell | Display::TableRow | Display::Table
            ) {
                // `height` on table parts is a minimum, never a clip
                self.cy += self.pending;
                self.pending = 0;
                self.cy = self.cy.max(target);
            } else {
                self.cy = target;
                self.pending = 0;
            }
        } else if pb > 0 || bb > 0 {
            self.cy += self.pending;
            self.pending = 0;
        }
        self.cy += pb + bb;
        let box_h = self.cy - box_top;
        if let Some(i) = bg_idx {
            if let Item::Rect { h, .. } = &mut self.out.items[i] {
                *h = box_h;
            }
        }
        let bc = st.border_color;
        if bt > 0 {
            self.out.items.push(Item::Rect {
                x: box_x,
                y: box_top,
                w: box_w,
                h: bt,
                color: bc,
            });
        }
        if bb > 0 {
            self.out.items.push(Item::Rect {
                x: box_x,
                y: box_top + box_h - bb,
                w: box_w,
                h: bb,
                color: bc,
            });
        }
        if bl > 0 {
            self.out.items.push(Item::Rect {
                x: box_x,
                y: box_top,
                w: bl,
                h: box_h,
                color: bc,
            });
        }
        if br > 0 {
            self.out.items.push(Item::Rect {
                x: box_x + box_w - br,
                y: box_top,
                w: br,
                h: box_h,
                color: bc,
            });
        }
        self.pending = self.pending.max(mb);
    }

    fn cell_span(&self, id: NodeId) -> usize {
        self.doc
            .attr(id, "colspan")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 64)
    }

    fn table_rows(&self, id: NodeId, out: &mut Vec<NodeId>, depth: usize) {
        for &c in &self.doc.nodes[id].children {
            if self.doc.tag(c).is_none() {
                continue;
            }
            match self.styles[c].display {
                Display::TableRow => out.push(c),
                Display::Block
                    if depth < 3
                        && matches!(
                            self.doc.tag(c),
                            Some("tbody") | Some("thead") | Some("tfoot")
                        ) =>
                {
                    self.table_rows(c, out, depth + 1)
                }
                _ => {}
            }
        }
    }

    /// Approximate max-content and longest-word widths (px) of the visible text below `id`.
    fn text_extent(&self, id: NodeId, total: &mut i32, longest: &mut i32) {
        match &self.doc.nodes[id].kind {
            NodeKind::Text(t) => {
                let ts = ts_of(&self.styles[id], self.ui_font);
                let space = ts.text_width(" ");
                let mut words = 0;
                for word in t.split_whitespace() {
                    *total += ts.text_width(word);
                    *longest = (*longest).max(ts.text_width(word));
                    words += 1;
                }
                if words > 1 {
                    *total += (words - 1) * space;
                }
                *total += (t.starts_with(char::is_whitespace) as i32
                    + t.ends_with(char::is_whitespace) as i32)
                    * space;
            }
            NodeKind::Element { tag, .. } => {
                if self.styles[id].display == Display::None {
                    return;
                }
                if tag == "img" {
                    let w = parse_px(self.doc.attr(id, "width")).unwrap_or(48).min(600);
                    *total += w;
                    *longest = (*longest).max(w);
                }
                for &c in &self.doc.nodes[id].children {
                    self.text_extent(c, total, longest);
                }
            }
            NodeKind::Document => {}
        }
    }

    /// Preferred and minimum width of every table column (cells spanning several columns are ignored here).
    fn table_columns(&self, id: NodeId, avail: i32) -> (Vec<i32>, Vec<i32>) {
        let mut rows = Vec::new();
        self.table_rows(id, &mut rows, 0);
        let mut prefs: Vec<i32> = Vec::new();
        let mut mins: Vec<i32> = Vec::new();
        for r in rows {
            let mut col = 0usize;
            for &c in &self.doc.nodes[r].children {
                if self.doc.tag(c).is_none() || self.styles[c].display != Display::TableCell {
                    continue;
                }
                let span = self.cell_span(c);
                while prefs.len() < col + span {
                    prefs.push(0);
                    mins.push(0);
                }
                if span == 1 {
                    let st = &self.styles[c];
                    let extras = st.padding[1] + st.padding[3] + st.border_w[1] + st.border_w[3];
                    let (mut total, mut longest) = (0, 0);
                    self.text_extent(c, &mut total, &mut longest);
                    let (mut pref, mut min) = (total + extras, longest + extras);
                    match st.width {
                        Length::Px(p) => {
                            pref = p.max(min.min(p));
                            min = min.min(pref);
                        }
                        Length::Percent(p) => {
                            pref = avail * p / 100;
                            min = min.min(pref);
                        }
                        Length::Auto => {}
                    }
                    prefs[col] = prefs[col].max(pref.max(8));
                    mins[col] = mins[col].max(min.clamp(8, pref.max(8)));
                }
                col += span;
            }
        }
        (prefs, mins)
    }

    fn layout_table_row(&mut self, id: NodeId, x: i32, w: i32) {
        let doc = self.doc;
        let cells: Vec<NodeId> = doc.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|&c| doc.tag(c).is_some() && self.styles[c].display == Display::TableCell)
            .collect();
        if cells.is_empty() {
            self.layout_children(id, x, w);
            return;
        }
        self.cy += self.pending;
        self.pending = 0;
        let mut widths: Vec<i32>;
        if let Some(cols) = self.tables.last().cloned() {
            widths = Vec::new();
            let mut col = 0usize;
            for &c in &cells {
                let span = self.cell_span(c);
                let end = (col + span).min(cols.len());
                let wsum: i32 = if col < cols.len() {
                    cols[col..end].iter().sum()
                } else {
                    16
                };
                widths.push(wsum.max(8));
                col += span;
            }
            let total: i32 = widths.iter().sum();
            if total > w && total > 0 {
                for v in widths.iter_mut() {
                    *v = *v * w / total;
                }
            }
        } else {
            let hints: Vec<Option<i32>> = cells
                .iter()
                .map(|&c| match self.styles[c].width {
                    Length::Px(p) => Some(p.max(0)),
                    Length::Percent(p) => Some(w * p / 100),
                    Length::Auto => None,
                })
                .collect();
            let fixed: i32 = hints.iter().flatten().sum();
            let autos = hints.iter().filter(|h| h.is_none()).count() as i32;
            let auto_w = if autos > 0 {
                ((w - fixed) / autos).max(16)
            } else {
                0
            };
            widths = hints.iter().map(|h| h.unwrap_or(auto_w)).collect();
            let total: i32 = widths.iter().sum();
            if total > w && total > 0 {
                for v in widths.iter_mut() {
                    *v = *v * w / total;
                }
            }
        }
        let top = self.cy;
        let mut bottom = top;
        let mut cx = x;
        for (i, &c) in cells.iter().enumerate() {
            self.cy = top;
            self.pending = 0;
            self.layout_block(c, cx, widths[i], None, true);
            bottom = bottom.max(self.cy);
            cx += widths[i];
        }
        self.cy = bottom;
        self.pending = 0;
    }
}
