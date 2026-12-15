//! CSS layout engine: a `taffy` box tree for block, flex and grid, with an
//! inline formatting context for text, replaced elements and floats.
//!
//! `taffy` computes the box geometry (margins, padding, borders, widths,
//! heights, min/max sizes, flexbox, grid). This module builds the tree from the
//! styled DOM, measures text through the bitmap font, and turns the final
//! geometry into a flat display list for the rasterizer.

use crate::html::{Document, NodeId, NodeKind};
use crate::style::{
    Align, AlignItems, ComputedStyle, Display, FlexDir, GridTrack, Justify, Length,
};
use crate::ui_text::{self, DISPLAY_KIND, DOC_KIND, DOC_SMALL_KIND, HEAD_KIND, MONO};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use taffy::prelude::TaffyAuto;
use taffy::{
    AlignItems as TAlign, AvailableSpace, Dimension, FlexDirection, Float as TFloat,
    GridTemplateComponent, JustifyContent as TJustify, LengthPercentage, LengthPercentageAuto,
    Size as TSize, Style as TStyle, TaffyTree,
};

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

/// A clickable element that carries a script listener (`data-js`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsBox {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub items: Vec<Item>,
    pub links: Vec<LinkRect>,
    pub hrefs: Vec<String>,
    pub js_boxes: Vec<JsBox>,
    /// Inline replaced boxes (buttons, inputs) with their DOM node, so a real
    /// click can reach a listener on an inline control.
    pub node_boxes: Vec<(NodeId, i32, i32, i32, i32)>,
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

#[derive(Clone)]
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

#[derive(Clone)]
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
        node: NodeId,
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
    node: Option<NodeId>,
}

struct Line {
    y: i32,
    h: i32,
    frags: Vec<Frag>,
}

#[derive(Clone, Copy)]
struct Marker {
    ordered: bool,
    n: i32,
}

/// What a taffy node paints, in addition to its background and border.
#[derive(Clone)]
enum Payload {
    /// The synthetic root box; paints nothing of its own.
    None,
    /// A run of inline content (an anonymous block box) and its alignment.
    Inline(Vec<Atom>, Align),
    /// A replaced element (image, button, input).
    Replaced(BoxKind),
    /// An element box. It carries the DOM node for markers and script hits.
    Element {
        node: NodeId,
        marker: Option<Marker>,
    },
}

struct SceneNode {
    payload: Payload,
    styled: ComputedStyle,
    children: Vec<taffy::NodeId>,
}

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a [ComputedStyle],
    images: &'a [ImageInfo],
    ui_font: bool,
    viewport: i32,
    tree: TaffyTree<Payload>,
    scene: Vec<SceneNode>,
    scene_index: BTreeMap<u64, usize>,
    out: Layout,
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
    let width = viewport_w.max(16);
    let mut b = Builder {
        doc,
        styles,
        images,
        ui_font,
        viewport: width,
        tree: TaffyTree::new(),
        scene: Vec::new(),
        scene_index: BTreeMap::new(),
        out: Layout::default(),
    };
    let root_style = TStyle {
        display: taffy::Display::Block,
        size: TSize {
            width: Dimension::length(width as f32),
            height: Dimension::AUTO,
        },
        ..Default::default()
    };
    let children = b.build_children(0);
    let root = match b.make_node(root_style, Payload::None, ComputedStyle::root(), children) {
        Some(n) => n,
        None => return b.out,
    };
    let measure = |inputs: taffy::LayoutInput,
                   _id: taffy::NodeId,
                   ctx: Option<&mut Payload>,
                   _style: &TStyle|
     -> taffy::LayoutOutput {
        let Some(Payload::Inline(atoms, _)) = ctx else {
            // A leaf such as an empty block or a replaced element has no text
            // content. Its content size is zero, but the style's own width and
            // height must still reach the algorithm: returning a zero outer
            // size here would collapse every empty box to 0x0.
            return taffy::compute_leaf_layout(
                inputs,
                _style,
                |_, _| 0.0,
                |known, _| TSize {
                    width: known.width.unwrap_or(0.0),
                    height: known.height.unwrap_or(0.0),
                },
            );
        };
        taffy::compute_leaf_layout(
            inputs,
            _style,
            |_, _| 0.0,
            |known, avail| {
                let width = known.width.unwrap_or(match avail.width {
                    AvailableSpace::Definite(w) => w,
                    AvailableSpace::MinContent => intrinsic_width(atoms, false),
                    AvailableSpace::MaxContent => intrinsic_width(atoms, true),
                });
                let height = known
                    .height
                    .unwrap_or_else(|| inline_height(atoms, width.max(1.0) as i32) as f32);
                TSize { width, height }
            },
        )
    };
    if b.tree
        .compute_layout_with_measure(
            root,
            TSize {
                width: AvailableSpace::Definite(width as f32),
                height: AvailableSpace::MaxContent,
            },
            measure,
        )
        .is_err()
    {
        return b.out;
    }
    let root_size = b.tree.layout(root).map(|l| l.size).unwrap_or(TSize::ZERO);
    let mut out = core::mem::take(&mut b.out);
    b.paint_node(root, 0, 0, &mut out);
    out.height = root_size.height.max(0.0) as i32;
    out
}

// ------------------------------------------------------------------ helpers

fn parse_px(s: Option<&str>) -> Option<i32> {
    let s = s?.trim().trim_end_matches("px");
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i32>().ok().filter(|&v| v > 0)
}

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

fn resolve(l: Length, basis: i32) -> Option<i32> {
    match l {
        Length::Px(p) => Some(p),
        Length::Percent(p) => Some(basis * p / 100),
        Length::Auto => None,
    }
}

fn dim(l: Length) -> Dimension {
    match l {
        Length::Auto => Dimension::AUTO,
        Length::Px(p) => Dimension::length(p.max(0) as f32),
        Length::Percent(p) => Dimension::percent(p as f32 / 100.0),
    }
}

fn lpa(l: Length) -> LengthPercentageAuto {
    match l {
        Length::Auto => LengthPercentageAuto::AUTO,
        Length::Px(p) => LengthPercentageAuto::length(p as f32),
        Length::Percent(p) => LengthPercentageAuto::percent(p as f32 / 100.0),
    }
}

fn lp(p: i32) -> LengthPercentage {
    LengthPercentage::length(p.max(0) as f32)
}

fn minmax(l: Length) -> LengthPercentageAuto {
    match l {
        Length::Auto => LengthPercentageAuto::AUTO,
        Length::Px(p) => LengthPercentageAuto::length(p.max(0) as f32),
        Length::Percent(p) => LengthPercentageAuto::percent(p as f32 / 100.0),
    }
}

fn taffy_display(d: Display) -> taffy::Display {
    match d {
        Display::Flex => taffy::Display::Flex,
        Display::Grid => taffy::Display::Grid,
        _ => taffy::Display::Block,
    }
}

fn grid_track(t: GridTrack) -> GridTemplateComponent<String> {
    use taffy::style_helpers::{auto, fr, length, percent};
    let sizing = match t.unit {
        0 => length(t.value as f32),
        1 => percent(t.value as f32 / 100.0),
        2 => fr((t.value.max(1) as f32) / 1000.0),
        _ => auto(),
    };
    GridTemplateComponent::Single(sizing)
}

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

// ------------------------------------------------------------------ builder

impl<'a> Builder<'a> {
    fn style_for(&self, id: NodeId, avail: i32) -> TStyle {
        let st = self.styles[id];
        let mut s = TStyle {
            display: taffy_display(st.display),
            box_sizing: taffy::BoxSizing::ContentBox,
            size: TSize {
                width: dim(st.width),
                height: dim(st.height),
            },
            min_size: TSize {
                width: minmax(st.min_width),
                height: minmax(st.min_height),
            },
            max_size: TSize {
                width: minmax(st.max_width),
                height: minmax(st.max_height),
            },
            margin: taffy::Rect {
                left: lpa(st.margin[3]),
                right: lpa(st.margin[1]),
                top: lpa(st.margin[0]),
                bottom: lpa(st.margin[2]),
            },
            padding: taffy::Rect {
                left: lp(st.padding[3]),
                right: lp(st.padding[1]),
                top: lp(st.padding[0]),
                bottom: lp(st.padding[2]),
            },
            border: taffy::Rect {
                left: lp(st.border_w[3]),
                right: lp(st.border_w[1]),
                top: lp(st.border_w[0]),
                bottom: lp(st.border_w[2]),
            },
            gap: TSize {
                width: lp(st.gap),
                height: lp(st.gap),
            },
            flex_direction: match st.flex_dir {
                FlexDir::Row => FlexDirection::Row,
                FlexDir::RowReverse => FlexDirection::RowReverse,
                FlexDir::Column => FlexDirection::Column,
                FlexDir::ColumnReverse => FlexDirection::ColumnReverse,
            },
            flex_wrap: if st.flex_wrap {
                taffy::FlexWrap::Wrap
            } else {
                taffy::FlexWrap::NoWrap
            },
            justify_content: match st.justify {
                Justify::Start => TJustify::START,
                Justify::Center => TJustify::CENTER,
                Justify::End => TJustify::END,
                Justify::SpaceBetween => TJustify::SPACE_BETWEEN,
                Justify::SpaceAround => TJustify::SPACE_AROUND,
                Justify::SpaceEvenly => TJustify::SPACE_EVENLY,
            },
            align_items: match st.align_items {
                AlignItems::Start => TAlign::START,
                AlignItems::Center => TAlign::CENTER,
                AlignItems::End => TAlign::END,
                AlignItems::Baseline => TAlign::BASELINE,
                AlignItems::Stretch => TAlign::STRETCH,
            },
            flex_grow: st.flex_grow,
            flex_basis: dim(st.flex_basis),
            float: match st.float {
                1 => TFloat::Left,
                2 => TFloat::Right,
                _ => TFloat::None,
            },
            ..Default::default()
        };
        if st.display == Display::Grid {
            let tracks: Vec<GridTemplateComponent<String>> = st.grid_cols[..st.grid_col_n as usize]
                .iter()
                .copied()
                .map(grid_track)
                .collect();
            s.grid_template_columns = tracks;
        }
        if st.grid_span > 1 {
            s.grid_column = taffy::Line {
                start: taffy::GridPlacement::Span(st.grid_span.min(6) as u16),
                end: taffy::GridPlacement::Auto,
            };
        }
        let _ = avail;
        s
    }

    fn push_scene_with(
        &mut self,
        node: taffy::NodeId,
        payload: Payload,
        styled: ComputedStyle,
        children: Vec<taffy::NodeId>,
    ) -> usize {
        self.scene.push(SceneNode {
            payload,
            styled,
            children,
        });
        let index = self.scene.len() - 1;
        self.scene_index.insert(u64::from(node), index);
        index
    }

    /// Create a taffy node and remember what it paints.
    fn make_node(
        &mut self,
        style: TStyle,
        payload: Payload,
        styled: ComputedStyle,
        children: Vec<taffy::NodeId>,
    ) -> Option<taffy::NodeId> {
        let node = self.tree.new_with_children(style, &children).ok()?;
        let _ = self.tree.set_node_context(node, Some(payload.clone()));
        self.push_scene_with(node, payload, styled, children);
        Some(node)
    }

    fn leaf(
        &mut self,
        style: TStyle,
        payload: Payload,
        styled: ComputedStyle,
    ) -> Option<taffy::NodeId> {
        let node = self
            .tree
            .new_leaf_with_context(style, payload.clone())
            .ok()?;
        self.push_scene_with(node, payload, styled, Vec::new());
        Some(node)
    }

    fn build_children(&mut self, parent: NodeId) -> Vec<taffy::NodeId> {
        let mut kids = Vec::new();
        let mut run: Vec<Atom> = Vec::new();
        let mut href = None;
        let inline_bg = None;
        let ordered = self.doc.tag(parent) == Some("ol");
        let mut li = 0;
        let mut prev_bottom = 0;
        let mut prev_node: Option<taffy::NodeId> = None;
        let align = self.styles[parent].align;
        let children = self.doc.nodes[parent].children.clone();
        for id in children {
            if self.is_inline(id) {
                self.collect_inline(id, &mut run, &mut href, inline_bg);
                continue;
            }
            self.flush_run(&mut run, &mut kids, align);
            let Some(node) = self.build_element(id, &mut li) else {
                continue;
            };
            // Collapse adjacent vertical margins the way block flow does.
            let mt = resolve(self.styles[id].margin[0], 1000).unwrap_or(0).max(0);
            let mb = resolve(self.styles[id].margin[2], 1000).unwrap_or(0).max(0);
            let top = if prev_node.is_some() {
                mt.max(prev_bottom)
            } else {
                mt
            };
            if let Some(prev) = prev_node {
                if let Ok(mut st) = self.tree.style(prev).cloned() {
                    st.margin.bottom = lpa(Length::Px(0));
                    let _ = self.tree.set_style(prev, st);
                }
            }
            if let Ok(mut st) = self.tree.style(node).cloned() {
                st.margin.top = lpa(Length::Px(top));
                let _ = self.tree.set_style(node, st);
            }
            prev_bottom = mb;
            prev_node = Some(node);
            kids.push(node);
            let _ = ordered;
            let _ = inline_bg;
        }
        if ordered {
            let _ = li;
        }
        self.flush_run(&mut run, &mut kids, align);
        kids
    }

    fn flush_run(&mut self, run: &mut Vec<Atom>, kids: &mut Vec<taffy::NodeId>, align: Align) {
        if run.is_empty() {
            return;
        }
        let atoms = core::mem::take(run);
        let style = TStyle {
            display: taffy::Display::Block,
            size: TSize {
                width: Dimension::percent(1.0),
                height: Dimension::AUTO,
            },
            ..Default::default()
        };
        if let Some(n) = self.leaf(style, Payload::Inline(atoms, align), ComputedStyle::root()) {
            kids.push(n);
        }
    }

    fn is_inline(&self, id: NodeId) -> bool {
        match &self.doc.nodes[id].kind {
            NodeKind::Text(_) => true,
            NodeKind::Document => false,
            NodeKind::Element { tag, .. } => {
                let st = self.styles[id];
                if st.display == Display::None || st.hidden {
                    return true;
                }
                if st.float != 0 {
                    return false;
                }
                match st.display {
                    Display::Inline | Display::InlineBlock => true,
                    _ if tag == "img" || tag == "input" || tag == "button" => true,
                    _ => false,
                }
            }
        }
    }

    fn build_element(&mut self, id: NodeId, li: &mut i32) -> Option<taffy::NodeId> {
        let st = self.styles[id];
        if st.display == Display::None || st.hidden {
            return None;
        }
        let tag = self.doc.tag(id).unwrap_or("").to_string();
        if st.display == Display::Table {
            return self.build_table(id);
        }
        if tag == "img" || tag == "input" || tag == "button" {
            let ts = ts_of(&st, self.ui_font);
            if let Some((kind, w, h)) = self.replaced_box(id, &tag, &st, ts, self.viewport) {
                let style = TStyle {
                    display: taffy::Display::Block,
                    size: TSize {
                        width: Dimension::length(w as f32),
                        height: Dimension::length(h as f32),
                    },
                    margin: taffy::Rect {
                        left: lpa(st.margin[3]),
                        right: lpa(st.margin[1]),
                        top: lpa(st.margin[0]),
                        bottom: lpa(st.margin[2]),
                    },
                    padding: taffy::Rect {
                        left: lp(st.padding[3]),
                        right: lp(st.padding[1]),
                        top: lp(st.padding[0]),
                        bottom: lp(st.padding[2]),
                    },
                    float: match st.float {
                        1 => TFloat::Left,
                        2 => TFloat::Right,
                        _ => TFloat::None,
                    },
                    ..Default::default()
                };
                return self.leaf(style, Payload::Replaced(kind), st);
            }
        }
        let avail = self.viewport;
        let markers = if st.display == Display::ListItem && !st.list_none {
            *li += 1;
            let ordered = self
                .doc
                .parent(id)
                .map(|p| self.doc.tag(p) == Some("ol"))
                .unwrap_or(false);
            Some(Marker { ordered, n: *li })
        } else {
            None
        };
        let mut style = self.style_for(id, avail);
        if st.display == Display::Flex || st.display == Display::Grid {
            // A flex/grid container has no anonymous inline flow of its own.
        }
        let children = if st.display == Display::Flex || st.display == Display::Grid {
            self.build_children_boxes(id)
        } else {
            self.build_children(id)
        };
        let mut node = self.make_node(
            style.clone(),
            Payload::Element {
                node: id,
                marker: markers,
            },
            st,
            children,
        );
        if node.is_none() && st.display == Display::ListItem {
            // Fall back to a block box rather than dropping the item.
            style.display = taffy::Display::Block;
            node = self.make_node(
                style,
                Payload::Element {
                    node: id,
                    marker: markers,
                },
                st,
                Vec::new(),
            );
        }
        node
    }

    /// Children of a flex or grid container: no anonymous inline boxes, every
    /// text node and inline element becomes its own item.
    fn build_children_boxes(&mut self, parent: NodeId) -> Vec<taffy::NodeId> {
        let mut kids = Vec::new();
        for id in self.doc.nodes[parent].children.clone() {
            match &self.doc.nodes[id].kind {
                NodeKind::Text(t) => {
                    let st = self.styles[id];
                    if st.display == Display::None || t.trim().is_empty() {
                        continue;
                    }
                    let mut run = Vec::new();
                    self.text_atoms(t, &st, None, &mut run);
                    let style = TStyle {
                        display: taffy::Display::Block,
                        ..Default::default()
                    };
                    if let Some(n) = self.leaf(style, Payload::Inline(run, st.align), st) {
                        kids.push(n);
                    }
                }
                _ => {
                    if self.is_inline(id) {
                        let st = self.styles[id];
                        let tag = self.doc.tag(id).unwrap_or("");
                        if let Some((kind, w, h)) =
                            self.replaced_box(id, tag, &st, ts_of(&st, self.ui_font), self.viewport)
                        {
                            let style = TStyle {
                                display: taffy::Display::Block,
                                size: TSize {
                                    width: Dimension::length(w as f32),
                                    height: Dimension::length(h as f32),
                                },
                                ..Default::default()
                            };
                            if let Some(n) = self.leaf(style, Payload::Replaced(kind), st) {
                                kids.push(n);
                            }
                        } else {
                            let mut run = Vec::new();
                            let mut href = None;
                            self.collect_inline(id, &mut run, &mut href, None);
                            let style = TStyle {
                                display: taffy::Display::Block,
                                ..Default::default()
                            };
                            if let Some(n) = self.leaf(style, Payload::Inline(run, st.align), st) {
                                kids.push(n);
                            }
                        }
                    } else if let Some(n) = self.build_element(id, &mut 0) {
                        kids.push(n);
                    }
                }
            }
        }
        kids
    }

    fn collect_inline(
        &mut self,
        id: NodeId,
        run: &mut Vec<Atom>,
        href: &mut Option<LinkTarget>,
        inline_bg: Option<u32>,
    ) {
        let st = self.styles[id];
        if st.display == Display::None || st.hidden {
            return;
        }
        match self.doc.nodes[id].kind.clone() {
            NodeKind::Text(t) => {
                let mut text_style = st;
                if text_style.bg.is_none() {
                    text_style.bg = inline_bg;
                }
                self.text_atoms(&t, &text_style, *href, run);
            }
            NodeKind::Document => {}
            NodeKind::Element { tag, .. } => {
                let ts = ts_of(&st, self.ui_font);
                let saved = *href;
                let saved_bg = inline_bg;
                if tag == "a" {
                    if let Some(h) = self.doc.attr(id, "href") {
                        let index = self.href_index(h);
                        *href = Some(LinkTarget { index, node: id });
                    }
                }
                let mut bg = inline_bg;
                if let Some(c) = st.bg {
                    bg = Some(c);
                }
                if tag == "br" {
                    run.push(Atom::Break { ts });
                } else if tag == "img" || tag == "input" || tag == "button" {
                    if let Some((kind, w, h)) = self.replaced_box(id, &tag, &st, ts, self.viewport)
                    {
                        run.push(Atom::Box {
                            kind,
                            w,
                            h,
                            ts,
                            href: *href,
                            node: id,
                        });
                    }
                } else {
                    for c in self.doc.nodes[id].children.clone() {
                        self.collect_inline(c, run, href, bg);
                    }
                }
                *href = saved;
                let _ = saved_bg;
            }
        }
    }

    fn href_index(&mut self, h: &str) -> usize {
        if let Some(i) = self.out.hrefs.iter().position(|x| x == h) {
            return i;
        }
        self.out.hrefs.push(h.to_string());
        self.out.hrefs.len() - 1
    }

    fn replaced_box(
        &self,
        id: NodeId,
        tag: &str,
        st: &ComputedStyle,
        ts: Ts,
        avail: i32,
    ) -> Option<(BoxKind, i32, i32)> {
        let doc = self.doc;
        match tag {
            "img" => {
                let src = doc.attr(id, "src").unwrap_or("").trim().to_string();
                let alt = doc.attr(id, "alt").unwrap_or("").to_string();
                let aw = parse_px(doc.attr(id, "width")).or(resolve(st.width, avail));
                let ah = parse_px(doc.attr(id, "height")).or(resolve(st.height, avail));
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
                        if let Some(limit) = resolve(st.max_width, avail) {
                            if limit > 0 && w > limit {
                                w = limit;
                                h = (w * ih / iw).max(1);
                            }
                        }
                        if avail > 0 && w > avail {
                            w = avail;
                            h = (w * ih / iw).max(1);
                        }
                        return Some((BoxKind::Image(src), w.clamp(1, 4000), h.clamp(1, 4000)));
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
                Some((BoxKind::ImagePlaceholder(alt), w, h))
            }
            "button" => {
                let label = crate::html::collapse_ws(&doc.text_content(id));
                let w = label.chars().count() as i32 * 8 * ts.scale + 16;
                Some((BoxKind::Button(label), w, 8 * ts.scale + 10))
            }
            "input" => {
                let ty = doc.attr(id, "type").unwrap_or("text").to_ascii_lowercase();
                match ty.as_str() {
                    "hidden" => None,
                    "checkbox" | "radio" => Some((BoxKind::Check, 14, 14)),
                    "submit" | "button" | "reset" => {
                        let label = doc
                            .attr(id, "value")
                            .unwrap_or(if ty == "reset" { "Reset" } else { "Submit" })
                            .to_string();
                        let w = label.chars().count() as i32 * 8 * ts.scale + 16;
                        Some((BoxKind::Button(label), w, 8 * ts.scale + 10))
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
                        Some((
                            BoxKind::Input(label),
                            chars * 4 * ts.scale + 8,
                            8 * ts.scale + 10,
                        ))
                    }
                }
            }
            _ => None,
        }
    }

    fn text_atoms(
        &self,
        text: &str,
        st: &ComputedStyle,
        href: Option<LinkTarget>,
        run: &mut Vec<Atom>,
    ) {
        let ts = ts_of(st, self.ui_font);
        if st.pre {
            let text = text.strip_suffix('\n').unwrap_or(text);
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    run.push(Atom::Break { ts });
                }
                let line = line.trim_end_matches('\r');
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

    // ------------------------------------------------------------- tables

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

    fn cell_span(&self, id: NodeId) -> usize {
        self.doc
            .attr(id, "colspan")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 64)
    }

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
                    let mut pref = total + extras;
                    let mut min = longest + extras;
                    match st.width {
                        Length::Px(p) => {
                            pref = p.max(pref).max(8);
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

    fn build_table(&mut self, id: NodeId) -> Option<taffy::NodeId> {
        let st = self.styles[id];
        let avail = self.viewport;
        let (prefs, mins) = self.table_columns(id, avail);
        let natural: i32 = prefs.iter().sum();
        let content_w = match st.width {
            Length::Px(p) => p.max(1),
            Length::Percent(p) => (avail * p / 100).max(1),
            Length::Auto => natural.max(1).min(avail.max(1)),
        };
        let widths = fit_columns(&prefs, &mins, content_w);
        let mut rows = Vec::new();
        self.table_rows(id, &mut rows, 0);
        let mut row_nodes = Vec::new();
        for r in rows {
            let mut cells = Vec::new();
            let mut col = 0usize;
            for &c in &self.doc.nodes[r].children.clone() {
                if self.doc.tag(c).is_none() || self.styles[c].display != Display::TableCell {
                    continue;
                }
                let span = self.cell_span(c);
                let mut w = if col < widths.len() { widths[col] } else { 24 };
                if span > 1 {
                    w = widths[col.min(widths.len().saturating_sub(1))..]
                        .iter()
                        .take(span)
                        .sum::<i32>()
                        .max(w);
                }
                col += span;
                let cs = self.styles[c];
                let mut cell_style = self.style_for(c, content_w);
                cell_style.size.width = Dimension::length(w as f32);
                // In CSS, `height` on a table cell is a minimum: the cell grows
                // to hold wrapped lines. A fixed size here clipped the text.
                match cs.height {
                    Length::Px(p) => {
                        cell_style.size.height = Dimension::AUTO;
                        cell_style.min_size.height = LengthPercentageAuto::length(p.max(0) as f32);
                    }
                    Length::Percent(p) => {
                        cell_style.size.height = Dimension::AUTO;
                        cell_style.min_size.height =
                            LengthPercentageAuto::percent(p as f32 / 100.0);
                    }
                    Length::Auto => {}
                }
                cell_style.flex_shrink = 0.0;
                cell_style.flex_grow = 0.0;
                cell_style.display = taffy::Display::Block;
                let kids = self.build_children(c);
                if let Some(n) = self.make_node(
                    cell_style,
                    Payload::Element {
                        node: c,
                        marker: None,
                    },
                    cs,
                    kids,
                ) {
                    cells.push(n);
                }
            }
            let row_style = TStyle {
                display: taffy::Display::Flex,
                flex_direction: FlexDirection::Row,
                align_items: TAlign::STRETCH,
                size: TSize {
                    width: Dimension::length(content_w as f32),
                    height: Dimension::AUTO,
                },
                ..Default::default()
            };
            if let Some(n) = self.make_node(
                row_style,
                Payload::Element {
                    node: r,
                    marker: None,
                },
                self.styles[r],
                cells,
            ) {
                row_nodes.push(n);
            }
        }
        // The obsolete `<center>` element centers a shrink-to-fit table with
        // auto side margins; `text-align` alone only moves the cell text.
        let centered = self
            .doc
            .parent(id)
            .map(|p| self.doc.tag(p) == Some("center"))
            .unwrap_or(false);
        let table_style = TStyle {
            display: taffy::Display::Block,
            box_sizing: taffy::BoxSizing::ContentBox,
            size: TSize {
                width: Dimension::length(content_w as f32),
                height: Dimension::AUTO,
            },
            margin: taffy::Rect {
                // An explicit floor pixel keeps the table on the same pixel
                // grid as the text; Taffy rounds an auto margin up.
                left: if centered {
                    LengthPercentageAuto::length(((avail - content_w) / 2).max(0) as f32)
                } else {
                    lpa(st.margin[3])
                },
                right: if centered {
                    LengthPercentageAuto::length(0.0)
                } else {
                    lpa(st.margin[1])
                },
                top: lpa(st.margin[0]),
                bottom: lpa(st.margin[2]),
            },
            padding: taffy::Rect {
                left: lp(st.padding[3]),
                right: lp(st.padding[1]),
                top: lp(st.padding[0]),
                bottom: lp(st.padding[2]),
            },
            border: taffy::Rect {
                left: lp(st.border_w[3]),
                right: lp(st.border_w[1]),
                top: lp(st.border_w[0]),
                bottom: lp(st.border_w[2]),
            },
            float: match st.float {
                1 => TFloat::Left,
                2 => TFloat::Right,
                _ => TFloat::None,
            },
            ..Default::default()
        };
        let mut node = self.make_node(
            table_style,
            Payload::Element {
                node: id,
                marker: None,
            },
            st,
            row_nodes,
        );
        if node.is_none() {
            node = self.make_node(
                TStyle::default(),
                Payload::Element {
                    node: id,
                    marker: None,
                },
                st,
                Vec::new(),
            );
        }
        node
    }

    // -------------------------------------------------------------- paint

    fn paint_node(&self, node: taffy::NodeId, ax: i32, ay: i32, out: &mut Layout) {
        let layout = match self.tree.layout(node) {
            Ok(l) => *l,
            Err(_) => return,
        };
        let Some(&idx) = self.scene_index.get(&u64::from(node)) else {
            return;
        };
        let Some(entry) = self.scene.get(idx) else {
            return;
        };
        let x = ax;
        let y = ay;
        let w = layout.size.width.max(0.0) as i32;
        let h = layout.size.height.max(0.0) as i32;
        let styled = entry.styled;
        let payload = &entry.payload;
        if let Some(c) = styled.bg {
            if w > 0 && h > 0 {
                out.items.push(Item::Rect {
                    x,
                    y,
                    w,
                    h,
                    color: c,
                });
            }
        }
        let bw = styled.border_w;
        let bc = styled.border_color;
        if bw[0] > 0 {
            out.items.push(Item::Rect {
                x,
                y,
                w,
                h: bw[0],
                color: bc,
            });
        }
        if bw[2] > 0 {
            out.items.push(Item::Rect {
                x,
                y: y + h - bw[2],
                w,
                h: bw[2],
                color: bc,
            });
        }
        if bw[3] > 0 {
            out.items.push(Item::Rect {
                x,
                y,
                w: bw[3],
                h,
                color: bc,
            });
        }
        if bw[1] > 0 {
            out.items.push(Item::Rect {
                x: x + w - bw[1],
                y,
                w: bw[1],
                h,
                color: bc,
            });
        }
        let content_x = x + bw[3] + styled.padding[3];
        let content_y = y + bw[0] + styled.padding[0];
        let content_w = (w - bw[1] - bw[3] - styled.padding[1] - styled.padding[3]).max(0);
        match payload {
            Payload::None => {}
            Payload::Inline(atoms, align) => {
                let (lines, _height) = break_lines(atoms, content_w, *align);
                emit_lines(out, &lines, content_x, content_y);
            }
            Payload::Replaced(kind) => {
                draw_box(
                    out,
                    self.ui_font,
                    content_x,
                    content_y,
                    content_w,
                    h.max(0),
                    kind,
                    &ts_of(&styled, self.ui_font),
                );
            }
            Payload::Element { node: dom, marker } => {
                if let Some(value) = self.doc.attr(*dom, "data-js") {
                    if let Ok(id) = value.trim().parse::<u32>() {
                        out.js_boxes.push(JsBox { id, x, y, w, h });
                    }
                }
                if let Some(m) = marker {
                    draw_marker(out, self.ui_font, content_x, content_y, &styled, *m);
                }
            }
        }
        for child in &entry.children {
            if let Ok(cl) = self.tree.layout(*child) {
                self.paint_node(
                    *child,
                    x + cl.location.x as i32,
                    y + cl.location.y as i32,
                    out,
                );
            }
        }
    }
}

fn emit_lines(out: &mut Layout, lines: &[Line], ox: i32, oy: i32) {
    for line in lines {
        for f in &line.frags {
            let fx = ox + f.x;
            let fy = oy + line.y;
            if let Some(node) = f.node {
                out.node_boxes.push((node, fx, fy, f.w, line.h));
            }
            if let Some(h) = f.href {
                out.links.push(LinkRect {
                    x: fx,
                    y: fy,
                    w: f.w,
                    h: line.h,
                    href: h.index,
                    node: h.node,
                });
            }
            if let Some(bg) = f.ts.bg {
                out.items.push(Item::Rect {
                    x: fx,
                    y: fy,
                    w: f.w,
                    h: line.h,
                    color: bg,
                });
            }
            let fh = f.lh.max(f.h);
            let ybox = fy + line.h - fh;
            let th = f.ts.text_height();
            let gy = ybox + (fh - th) / 2;
            let baseline = if f.ts.font == MONO { gy } else { gy + th };
            let item_y = if f.ts.font == MONO { gy } else { baseline };
            match &f.kind {
                FragKind::Text(t) => {
                    out.items.push(Item::Text {
                        x: fx,
                        y: item_y,
                        text: t.clone(),
                        color: f.ts.color,
                        scale: f.ts.scale,
                        font: f.ts.font,
                        bold: f.ts.bold,
                        italic: f.ts.italic,
                    });
                    decorations(out, fx, baseline, f.w, th, &f.ts);
                }
                FragKind::Space => decorations(out, fx, baseline, f.w, th, &f.ts),
                FragKind::Box(k) => {
                    draw_box(out, f.ts.font != MONO, fx, ybox, f.w, f.h, k, &f.ts);
                }
            }
        }
    }
}

fn decorations(out: &mut Layout, x: i32, baseline: i32, w: i32, height: i32, ts: &Ts) {
    let th = (height / 14).max(1);
    if ts.underline {
        out.items.push(Item::Rect {
            x,
            y: baseline + 3,
            w,
            h: th,
            color: ts.color,
        });
    }
    if ts.strike {
        out.items.push(Item::Rect {
            x,
            y: baseline - height / 2,
            w,
            h: th,
            color: ts.color,
        });
    }
}

fn frame(out: &mut Layout, x: i32, y: i32, w: i32, h: i32, fill: u32, border: u32) {
    out.items.push(Item::Rect {
        x,
        y,
        w,
        h,
        color: border,
    });
    out.items.push(Item::Rect {
        x: x + 1,
        y: y + 1,
        w: (w - 2).max(0),
        h: (h - 2).max(0),
        color: fill,
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_box(
    out: &mut Layout,
    _ui_font: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    kind: &BoxKind,
    ts: &Ts,
) {
    match kind {
        BoxKind::Image(src) => out.items.push(Item::Image {
            x,
            y,
            w,
            h,
            src: src.clone(),
        }),
        BoxKind::ImagePlaceholder(alt) => {
            frame(out, x, y, w, h, 0xEEEEEE, 0x999999);
            if h >= 12 {
                let text = clip_to_width(DOC_SMALL_KIND, alt, (w - 8).max(0));
                if !text.is_empty() {
                    out.items.push(Item::Text {
                        x: x + 4,
                        y: y + 14,
                        text,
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
            frame(out, x, y, w, h, 0xE0E0E0, 0x707070);
            let th = ts.text_height();
            out.items.push(Item::Text {
                x: x + 8,
                y: y + (h + th) / 2 - 2,
                text: label.clone(),
                color: ts.color,
                scale: ts.scale,
                font: ts.font,
                bold: false,
                italic: false,
            });
        }
        BoxKind::Input(label) => {
            frame(out, x, y, w, h, 0xFFFFFF, 0x767676);
            let clipped = clip_to_width(ts.font, label, (w - 8).max(0));
            let th = ts.text_height();
            let base = if ts.font == MONO {
                y + (h - th) / 2
            } else {
                y + (h + th) / 2 - 2
            };
            out.items.push(Item::Text {
                x: x + 4,
                y: base,
                text: clipped,
                color: 0x555555,
                scale: ts.scale,
                font: ts.font,
                bold: false,
                italic: false,
            });
        }
        BoxKind::Check => frame(out, x, y, w, h, 0xFFFFFF, 0x767676),
    }
}

fn draw_marker(
    out: &mut Layout,
    _ui_font: bool,
    content_x: i32,
    top: i32,
    st: &ComputedStyle,
    m: Marker,
) {
    let ts = ts_of(st, true);
    let lh = ts.lh;
    if m.ordered {
        let label = format!("{}.", m.n);
        let wpx = ts.text_width(&label);
        let th = ts.text_height();
        let y = top + (lh + th) / 2 - 2;
        out.items.push(Item::Text {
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
        out.items.push(Item::Rect {
            x: content_x - s - st.font_size / 2,
            y: top + (lh - s) / 2,
            w: s,
            h: s,
            color: ts.color,
        });
    }
}

// -------------------------------------------------------------- inline flow

/// Longest word (min-content) or the whole unwrapped run (max-content).
fn intrinsic_width(atoms: &[Atom], max: bool) -> f32 {
    let mut total = 0;
    let mut longest = 0;
    for atom in atoms {
        match atom {
            Atom::Word { text, ts, .. } => {
                let w = ts.text_width(text);
                total += w + ts.text_width(" ");
                longest = longest.max(w);
            }
            Atom::Box { w, .. } => {
                total += *w;
                longest = longest.max(*w);
            }
            Atom::Space { ts, .. } => total += ts.text_width(" "),
            Atom::Break { .. } => {
                longest = longest.max(total);
                total = 0;
            }
        }
    }
    longest = longest.max(total);
    (if max { total.max(longest) } else { longest }).max(1) as f32
}

fn inline_height(atoms: &[Atom], width: i32) -> i32 {
    let (lines, height) = break_lines(atoms, width, Align::Left);
    let _ = lines;
    height
}

fn break_lines(atoms: &[Atom], width: i32, align: Align) -> (Vec<Line>, i32) {
    let w = width.max(1);
    let mut lines: Vec<Line> = Vec::new();
    let mut line: Vec<Frag> = Vec::new();
    let mut lx = 0;
    let mut y = 0;
    for a in atoms {
        match a {
            Atom::Space { ts, href } => {
                if line.is_empty() {
                    continue;
                }
                let sw = ts.text_width(" ");
                if lx + sw > w {
                    end_line(&mut lines, &mut line, &mut lx, &mut y, w, align, None);
                    continue;
                }
                line.push(Frag {
                    x: lx,
                    w: sw,
                    h: 0,
                    lh: ts.lh,
                    kind: FragKind::Space,
                    ts: *ts,
                    href: *href,
                    node: None,
                });
                lx += sw;
            }
            Atom::Break { ts } => {
                end_line(
                    &mut lines,
                    &mut line,
                    &mut lx,
                    &mut y,
                    w,
                    align,
                    Some(ts.lh),
                );
            }
            Atom::Word { text, ts, href } => {
                let total = ts.text_width(text);
                if lx + total <= w {
                    line.push(Frag {
                        x: lx,
                        w: total,
                        h: 0,
                        lh: ts.lh,
                        kind: FragKind::Text(text.clone()),
                        ts: *ts,
                        href: *href,
                        node: None,
                    });
                    lx += total;
                } else {
                    if !line.is_empty() {
                        end_line(&mut lines, &mut line, &mut lx, &mut y, w, align, None);
                    }
                    if total <= w {
                        line.push(Frag {
                            x: 0,
                            w: total,
                            h: 0,
                            lh: ts.lh,
                            kind: FragKind::Text(text.clone()),
                            ts: *ts,
                            href: *href,
                            node: None,
                        });
                        lx = total;
                    } else {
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
                                ts: *ts,
                                href: *href,
                                node: None,
                            });
                            lx += cwid;
                            if index + 1 < count {
                                end_line(&mut lines, &mut line, &mut lx, &mut y, w, align, None);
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
                node,
            } => {
                if lx + bw > w && !line.is_empty() {
                    end_line(&mut lines, &mut line, &mut lx, &mut y, w, align, None);
                }
                line.push(Frag {
                    x: lx,
                    w: *bw,
                    h: *bh,
                    lh: *bh,
                    kind: FragKind::Box(clone_kind(kind)),
                    ts: *ts,
                    href: *href,
                    node: Some(*node),
                });
                lx += bw;
            }
        }
    }
    end_line(&mut lines, &mut line, &mut lx, &mut y, w, align, None);
    (lines, y)
}

fn clone_kind(kind: &BoxKind) -> BoxKind {
    match kind {
        BoxKind::Image(s) => BoxKind::Image(s.clone()),
        BoxKind::ImagePlaceholder(s) => BoxKind::ImagePlaceholder(s.clone()),
        BoxKind::Button(s) => BoxKind::Button(s.clone()),
        BoxKind::Input(s) => BoxKind::Input(s.clone()),
        BoxKind::Check => BoxKind::Check,
    }
}

#[allow(clippy::too_many_arguments)]
fn end_line(
    lines: &mut Vec<Line>,
    line: &mut Vec<Frag>,
    lx: &mut i32,
    y: &mut i32,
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
            *y += lh;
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
    let mut frags = core::mem::take(line);
    if off > 0 {
        for f in &mut frags {
            f.x += off;
        }
    }
    lines.push(Line {
        y: *y,
        h: lh,
        frags,
    });
    *y += lh;
    *lx = 0;
}
