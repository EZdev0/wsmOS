//! Cascade and computed style. All lengths are resolved to integer pixels.

use crate::css::{parse_declarations, Decl, Stylesheet};
use crate::html::{Document, NodeId, NodeKind};
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Display {
    None,
    Block,
    Inline,
    /// An inline-level box that establishes its own formatting context.
    InlineBlock,
    Flex,
    Grid,
    ListItem,
    Table,
    TableRow,
    TableCell,
}

/// `flex-direction`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FlexDir {
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

/// `justify-content`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Justify {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// `align-items`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AlignItems {
    Start,
    Center,
    End,
    Stretch,
    Baseline,
}

/// One track of `grid-template-columns`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GridTrack {
    /// 0 = px, 1 = percent, 2 = fr, 3 = auto.
    pub unit: u8,
    pub value: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Length {
    Auto,
    Px(i32),
    /// Whole percent.
    Percent(i32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct ComputedStyle {
    pub display: Display,
    pub color: u32,
    pub bg: Option<u32>,
    pub font_size: i32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub align: Align,
    pub lh_pct: i32,
    /// top, right, bottom, left
    pub margin: [Length; 4],
    pub padding: [i32; 4],
    pub border_w: [i32; 4],
    pub border_color: u32,
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub flex_dir: FlexDir,
    pub flex_wrap: bool,
    pub justify: Justify,
    pub align_items: AlignItems,
    pub gap: i32,
    pub flex_grow: f32,
    pub flex_basis: Length,
    /// 0 = none, 1 = left, 2 = right.
    pub float: u8,
    pub grid_cols: [GridTrack; 6],
    pub grid_col_n: u8,
    /// `grid-column: span N`.
    pub grid_span: u8,
    pub pre: bool,
    pub list_none: bool,
    pub hidden: bool,
    fixed: bool,
}

impl ComputedStyle {
    pub fn root() -> Self {
        ComputedStyle {
            display: Display::Block,
            color: 0x000000,
            bg: None,
            font_size: 16,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            align: Align::Left,
            lh_pct: 140,
            margin: [Length::Px(0); 4],
            padding: [0; 4],
            border_w: [0; 4],
            border_color: 0x000000,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            flex_dir: FlexDir::Row,
            flex_wrap: false,
            justify: Justify::Start,
            align_items: AlignItems::Stretch,
            gap: 0,
            flex_grow: 0.0,
            flex_basis: Length::Auto,
            float: 0,
            grid_cols: [GridTrack { unit: 3, value: 0 }; 6],
            grid_col_n: 0,
            grid_span: 0,
            pre: false,
            list_none: false,
            hidden: false,
            fixed: false,
        }
    }

    /// Start a child style: inherited properties copied, others reset.
    pub fn inherit(&self) -> Self {
        let mut s = ComputedStyle::root();
        s.display = Display::Inline;
        s.color = self.color;
        s.font_size = self.font_size;
        s.bold = self.bold;
        s.italic = self.italic;
        s.underline = self.underline;
        s.strike = self.strike;
        s.align = self.align;
        s.lh_pct = self.lh_pct;
        s.pre = self.pre;
        s.list_none = self.list_none;
        s.hidden = self.hidden;
        s.border_color = self.color;
        s
    }
}

pub const UA_CSS: &str = "
html,body,div,section,article,aside,header,footer,nav,main,form,fieldset,address,figure,figcaption,details,summary,dl,hgroup,menu,dir,thead,tbody,tfoot,caption,legend,optgroup,h1,h2,h3,h4,h5,h6,p,pre,blockquote,ul,ol,center,hr,dd,dt{display:block}
head,script,style,title,meta,link,noscript,template,base,datalist,option,select,textarea,iframe,svg,canvas,video,audio,object,embed,source,track,param,map,area,dialog{display:none}
body{margin:8px}
p,dl{margin:16px 0}
h1{font-size:32px;font-weight:bold;margin:21px 0}
h2{font-size:24px;font-weight:bold;margin:20px 0}
h3{font-size:19px;font-weight:bold;margin:19px 0}
h4{font-size:16px;font-weight:bold;margin:21px 0}
h5{font-size:13px;font-weight:bold;margin:22px 0}
h6{font-size:11px;font-weight:bold;margin:25px 0}
ul,ol{margin:16px 0;padding-left:40px}
ul ul,ul ol,ol ul,ol ol{margin:0}
li{display:list-item}
dd{margin-left:40px}
blockquote{margin:16px 40px}
pre{white-space:pre;margin:13px 0;font-size:14px}
a[href]{color:#0000ee;text-decoration:underline}
b,strong,th{font-weight:bold}
i,em,cite,var,dfn,address{font-style:italic}
u,ins{text-decoration:underline}
s,strike,del{text-decoration:line-through}
small{font-size:13px}
big{font-size:19px}
sub,sup{font-size:12px}
code,kbd,samp,tt{font-size:14px}
center{text-align:center}
th,caption{text-align:center}
hr{border-top:1px solid #888888;margin:8px 0;height:0}
table{display:table;text-align:left}
tr{display:table-row}
td,th{display:table-cell;padding:2px}
fieldset{margin:8px 2px;padding:4px 8px;border:1px solid #888888}
";

// ---------------------------------------------------------------- parsing

/// Parse `[+-]digits[.digits]` into thousandths and return the rest.
fn parse_num(s: &str) -> Option<(i64, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        neg = b[i] == b'-';
        i += 1;
    }
    let ds = i;
    let mut int: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        int = int.saturating_mul(10).saturating_add((b[i] - b'0') as i64);
        i += 1;
    }
    let mut frac: i64 = 0;
    let mut digits_frac = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            if digits_frac < 3 {
                frac = frac * 10 + (b[i] - b'0') as i64;
                digits_frac += 1;
            }
            i += 1;
        }
    }
    if i == ds || (i == ds + 1 && b[ds] == b'.') {
        return None;
    }
    while digits_frac < 3 {
        frac *= 10;
        digits_frac += 1;
    }
    let v = int.saturating_mul(1000) + frac;
    Some((if neg { -v } else { v }, &s[i..]))
}

pub fn parse_len(v: &str, fs: i32) -> Option<Length> {
    let v = v.trim().to_ascii_lowercase();
    if v == "auto" {
        return Some(Length::Auto);
    }
    let (n, unit) = parse_num(&v)?;
    let px = |x: i64| x.clamp(-100_000_000, 100_000_000) as i32;
    Some(match unit {
        "px" | "" if unit == "px" || n == 0 => Length::Px(px(n / 1000)),
        "em" => Length::Px(px(n * fs as i64 / 1000)),
        "rem" => Length::Px(px(n * 16 / 1000)),
        "pt" => Length::Px(px(n * 4 / 3000)),
        "pc" => Length::Px(px(n * 16 / 1000)),
        "%" => Length::Percent(px(n / 1000)),
        "ex" => Length::Px(px(n * fs as i64 / 2000)),
        _ => return None,
    })
}

fn px_only(l: Option<Length>) -> Option<i32> {
    match l? {
        Length::Px(p) => Some(p.max(0)),
        Length::Percent(_) | Length::Auto => Some(0),
    }
}

pub fn parse_color(v: &str) -> Option<u32> {
    let v = v.trim().to_ascii_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        let d: Option<Vec<u32>> = h.chars().map(|c| c.to_digit(16)).collect();
        let d = d?;
        return match d.len() {
            3 | 4 => Some(((d[0] * 17) << 16) | ((d[1] * 17) << 8) | (d[2] * 17)),
            6 | 8 => Some(d[0] << 20 | d[1] << 16 | d[2] << 12 | d[3] << 8 | d[4] << 4 | d[5]),
            _ => None,
        };
    }
    if v.starts_with("rgb") {
        let open = v.find('(')?;
        let close = v.rfind(')')?;
        let inner = &v[open + 1..close];
        let nums: Vec<&str> = inner
            .split([',', ' ', '/'])
            .filter(|s| !s.is_empty())
            .collect();
        if nums.len() < 3 {
            return None;
        }
        let mut c = [0u32; 3];
        for k in 0..3 {
            let (n, unit) = parse_num(nums[k])?;
            let val = if unit == "%" {
                n * 255 / 100_000
            } else {
                n / 1000
            };
            c[k] = val.clamp(0, 255) as u32;
        }
        if nums.len() >= 4 {
            let (a, unit) = parse_num(nums[3])?;
            let a = if unit == "%" { a / 100 } else { a };
            if a == 0 {
                return None;
            }
        }
        return Some(c[0] << 16 | c[1] << 8 | c[2]);
    }
    Some(match v.as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "purple" => 0x800080,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "maroon" => 0x800000,
        "navy" => 0x000080,
        "teal" => 0x008080,
        "lime" => 0x00ff00,
        "aqua" | "cyan" => 0x00ffff,
        "fuchsia" | "magenta" => 0xff00ff,
        "olive" => 0x808000,
        "pink" => 0xffc0cb,
        "brown" => 0xa52a2a,
        "gold" => 0xffd700,
        "indigo" => 0x4b0082,
        "violet" => 0xee82ee,
        "crimson" => 0xdc143c,
        "coral" => 0xff7f50,
        "salmon" => 0xfa8072,
        "tomato" => 0xff6347,
        "khaki" => 0xf0e68c,
        "beige" => 0xf5f5dc,
        "ivory" => 0xfffff0,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "dimgray" | "dimgrey" => 0x696969,
        "gainsboro" => 0xdcdcdc,
        "whitesmoke" => 0xf5f5f5,
        "lightblue" => 0xadd8e6,
        "skyblue" => 0x87ceeb,
        "steelblue" => 0x4682b4,
        "royalblue" => 0x4169e1,
        "darkblue" => 0x00008b,
        "lightgreen" => 0x90ee90,
        "darkgreen" => 0x006400,
        "forestgreen" => 0x228b22,
        "darkred" => 0x8b0000,
        "firebrick" => 0xb22222,
        "orangered" => 0xff4500,
        "lightyellow" => 0xffffe0,
        "lavender" => 0xe6e6fa,
        "tan" => 0xd2b48c,
        "chocolate" => 0xd2691e,
        "slategray" | "slategrey" => 0x708090,
        "darkslategray" | "darkslategrey" => 0x2f4f4f,
        "rebeccapurple" => 0x663399,
        _ => return None,
    })
}

/// Split on whitespace that is not inside parentheses.
fn split_top(v: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start: Option<usize> = None;
    for (i, c) in v.char_indices() {
        match c {
            '(' => {
                depth += 1;
                if start.is_none() {
                    start = Some(i);
                }
            }
            ')' => depth -= 1,
            c if c.is_whitespace() && depth <= 0 => {
                if let Some(s) = start.take() {
                    out.push(&v[s..i]);
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
    }
    if let Some(s) = start {
        out.push(&v[s..]);
    }
    out
}

fn box4<T: Copy>(t: &[T]) -> Option<[T; 4]> {
    match t.len() {
        1 => Some([t[0]; 4]),
        2 => Some([t[0], t[1], t[0], t[1]]),
        3 => Some([t[0], t[1], t[2], t[1]]),
        4 => Some([t[0], t[1], t[2], t[3]]),
        _ => None,
    }
}

fn border_parts(v: &str, fs: i32) -> (Option<i32>, Option<u32>) {
    let mut width = None;
    let mut color = None;
    let mut none = false;
    for t in split_top(v) {
        let l = t.to_ascii_lowercase();
        match l.as_str() {
            "none" | "hidden" => none = true,
            "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => {
                if width.is_none() {
                    width = Some(3);
                }
            }
            "thin" => width = Some(1),
            "medium" => width = Some(3),
            "thick" => width = Some(5),
            _ => {
                if let Some(Length::Px(p)) = parse_len(&l, fs) {
                    width = Some(p.max(0));
                } else if let Some(c) = parse_color(&l) {
                    color = Some(c);
                }
            }
        }
    }
    (if none { Some(0) } else { width }, color)
}

fn font_keyword(v: &str) -> Option<i32> {
    Some(match v {
        "xx-small" => 9,
        "x-small" => 10,
        "small" => 13,
        "medium" => 16,
        "large" => 18,
        "x-large" => 24,
        "xx-large" => 32,
        _ => return None,
    })
}

fn apply(st: &mut ComputedStyle, name: &str, val: &str, parent: &ComputedStyle) {
    let lv = val.trim().to_ascii_lowercase();
    let fs = st.font_size;
    match name {
        "display" => {
            st.display = match lv.as_str() {
                "none" => Display::None,
                "block" | "flow-root" | "table-row-group" | "table-header-group"
                | "table-footer-group" | "table-caption" => Display::Block,
                "flex" => Display::Flex,
                "grid" => Display::Grid,
                "inline" | "contents" | "inline-table" => Display::Inline,
                "inline-block" | "inline-flex" | "inline-grid" => Display::InlineBlock,
                "list-item" => Display::ListItem,
                "table" => Display::Table,
                "table-row" => Display::TableRow,
                "table-cell" => Display::TableCell,
                _ => st.display,
            }
        }
        "color" => match lv.as_str() {
            "inherit" => st.color = parent.color,
            _ => {
                if let Some(c) = parse_color(&lv) {
                    st.color = c;
                }
            }
        },
        "background-color" | "background" => {
            if lv == "none" || lv == "transparent" {
                st.bg = None;
            } else {
                for t in split_top(&lv) {
                    if let Some(c) = parse_color(t) {
                        st.bg = Some(c);
                        return;
                    }
                    if t == "transparent" {
                        st.bg = None;
                    }
                }
                if name == "background"
                    && !lv.contains("gradient")
                    && !lv.contains("url(")
                    && lv.split_whitespace().count() == 1
                    && parse_color(&lv).is_none()
                {
                    // unknown keyword such as `inherit`: ignore
                }
            }
        }
        "font-size" => {
            let nv = if let Some(k) = font_keyword(&lv) {
                Some(k)
            } else if lv == "smaller" {
                Some(parent.font_size * 5 / 6)
            } else if lv == "larger" {
                Some(parent.font_size * 6 / 5)
            } else {
                match parse_len(&lv, parent.font_size) {
                    Some(Length::Px(p)) => Some(p),
                    Some(Length::Percent(p)) => Some(parent.font_size * p / 100),
                    _ => None,
                }
            };
            if let Some(n) = nv {
                st.font_size = n.clamp(6, 200);
            }
        }
        "font-weight" => {
            st.bold = match lv.as_str() {
                "bold" | "bolder" => true,
                "normal" | "lighter" => false,
                n => n.parse::<i32>().map(|w| w >= 600).unwrap_or(st.bold),
            }
        }
        "font-style" => st.italic = lv == "italic" || lv == "oblique",
        "font" => {
            for t in split_top(&lv) {
                let size_part = t.split('/').next().unwrap_or(t);
                if t == "bold" || t == "bolder" {
                    st.bold = true;
                } else if t == "italic" || t == "oblique" {
                    st.italic = true;
                } else if let Some(k) = font_keyword(size_part) {
                    st.font_size = k;
                } else if size_part
                    .as_bytes()
                    .first()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
                {
                    match parse_len(size_part, parent.font_size) {
                        Some(Length::Px(p)) if p >= 6 => st.font_size = p.min(200),
                        Some(Length::Percent(p)) => {
                            st.font_size = (parent.font_size * p / 100).clamp(6, 200)
                        }
                        _ => {}
                    }
                }
            }
        }
        "text-decoration" | "text-decoration-line" => {
            if lv.contains("none") {
                st.underline = false;
                st.strike = false;
            }
            if lv.contains("underline") {
                st.underline = true;
            }
            if lv.contains("line-through") {
                st.strike = true;
            }
        }
        "text-align" => {
            st.align = match lv.as_str() {
                "center" | "-webkit-center" | "-moz-center" => Align::Center,
                "right" | "end" => Align::Right,
                "left" | "start" | "justify" => Align::Left,
                _ => st.align,
            }
        }
        "line-height" => {
            if lv == "normal" {
                st.lh_pct = 140;
            } else if let Some((n, unit)) = parse_num(&lv) {
                match unit {
                    "" => st.lh_pct = (n / 10).clamp(80, 400) as i32,
                    "%" => st.lh_pct = (n / 1000).clamp(80, 400) as i32,
                    _ => {
                        if let Some(Length::Px(p)) = parse_len(&lv, fs) {
                            st.lh_pct = (p * 100 / fs.max(1)).clamp(80, 400);
                        }
                    }
                }
            }
        }
        "margin" => {
            let t: Vec<Length> = split_top(&lv)
                .iter()
                .filter_map(|x| parse_len(x, fs))
                .collect();
            if let Some(b) = box4(&t) {
                st.margin = b;
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            if let Some(l) = parse_len(&lv, fs) {
                st.margin[side(name)] = l;
            }
        }
        "padding" => {
            let t: Vec<i32> = split_top(&lv)
                .iter()
                .filter_map(|x| px_only(parse_len(x, fs)))
                .collect();
            if let Some(b) = box4(&t) {
                st.padding = b;
            }
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            if let Some(p) = px_only(parse_len(&lv, fs)) {
                st.padding[side(name)] = p;
            }
        }
        "border" => {
            let (w, c) = border_parts(&lv, fs);
            if let Some(w) = w {
                st.border_w = [w; 4];
            }
            if let Some(c) = c {
                st.border_color = c;
            }
        }
        "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let (w, c) = border_parts(&lv, fs);
            if let Some(w) = w {
                st.border_w[side(name)] = w;
            }
            if let Some(c) = c {
                st.border_color = c;
            }
        }
        "border-width" => {
            let t: Vec<i32> = split_top(&lv)
                .iter()
                .filter_map(|x| px_only(parse_len(x, fs)))
                .collect();
            if let Some(b) = box4(&t) {
                st.border_w = b;
            }
        }
        "border-style" => {
            if lv == "none" || lv == "hidden" {
                st.border_w = [0; 4];
            }
        }
        "border-color"
        | "border-top-color"
        | "border-bottom-color"
        | "border-left-color"
        | "border-right-color" => {
            if let Some(c) = split_top(&lv).first().and_then(|t| parse_color(t)) {
                st.border_color = c;
            }
        }
        "width" => {
            if let Some(l) = parse_len(&lv, fs) {
                st.width = l;
            }
        }
        "height" => {
            if let Some(l) = parse_len(&lv, fs) {
                st.height = l;
            }
        }
        "max-width" => {
            if let Some(l) = parse_len(&lv, fs) {
                st.max_width = l;
            } else if lv == "none" {
                st.max_width = Length::Auto;
            }
        }
        "min-width" => {
            if let Some(l) = parse_len(&lv, fs) {
                st.min_width = l;
            } else if lv == "none" || lv == "auto" {
                st.min_width = Length::Auto;
            }
        }
        "min-height" => {
            if let Some(l) = parse_len(&lv, fs) {
                st.min_height = l;
            } else if lv == "none" || lv == "auto" {
                st.min_height = Length::Auto;
            }
        }
        "max-height" => {
            if let Some(l) = parse_len(&lv, fs) {
                st.max_height = l;
            } else if lv == "none" {
                st.max_height = Length::Auto;
            }
        }
        "flex-direction" => {
            st.flex_dir = match lv.as_str() {
                "row-reverse" => FlexDir::RowReverse,
                "column" => FlexDir::Column,
                "column-reverse" => FlexDir::ColumnReverse,
                _ => FlexDir::Row,
            }
        }
        "flex-wrap" => st.flex_wrap = lv.starts_with("wrap"),
        "justify-content" => {
            st.justify = match lv.as_str() {
                "center" => Justify::Center,
                "flex-end" | "end" | "right" => Justify::End,
                "space-between" => Justify::SpaceBetween,
                "space-around" => Justify::SpaceAround,
                "space-evenly" => Justify::SpaceEvenly,
                _ => Justify::Start,
            }
        }
        "align-items" => {
            st.align_items = match lv.as_str() {
                "center" => AlignItems::Center,
                "flex-end" | "end" => AlignItems::End,
                "flex-start" | "start" => AlignItems::Start,
                "baseline" => AlignItems::Baseline,
                _ => AlignItems::Stretch,
            }
        }
        "gap" | "row-gap" | "column-gap" => {
            if let Some(Length::Px(p)) = split_top(&lv).first().and_then(|t| parse_len(t, fs)) {
                st.gap = p.max(0);
            }
        }
        "flex-grow" => {
            if let Some((n, _)) = parse_num(&lv) {
                st.flex_grow = (n as f32 / 1000.0).clamp(0.0, 100.0);
            }
        }
        "flex-basis" => {
            if lv != "auto" {
                if let Some(l) = parse_len(&lv, fs) {
                    st.flex_basis = l;
                }
            }
        }
        "flex" => {
            let parts = split_top(&lv);
            if let Some((n, _)) = parts.first().and_then(|t| parse_num(t)) {
                if *parts.first().unwrap_or(&"") != "auto" {
                    st.flex_grow = (n as f32 / 1000.0).clamp(0.0, 100.0);
                }
            }
            if let Some(last) = parts.last() {
                if *last != "auto" && !last.chars().all(|c| c.is_ascii_digit()) {
                    if let Some(l) = parse_len(last, fs) {
                        st.flex_basis = l;
                    }
                }
            }
        }
        "float" => {
            st.float = match lv.as_str() {
                "left" => 1,
                "right" => 2,
                _ => 0,
            }
        }
        "grid-template-columns" => {
            let mut tracks = [GridTrack { unit: 3, value: 0 }; 6];
            let mut n = 0usize;
            let push = |t: GridTrack, tracks: &mut [GridTrack; 6], n: &mut usize| {
                if *n < tracks.len() {
                    tracks[*n] = t;
                    *n += 1;
                }
            };
            for token in split_top(&lv) {
                if let Some(inner) = token
                    .strip_prefix("repeat(")
                    .and_then(|t| t.strip_suffix(')'))
                {
                    let mut parts = inner.splitn(2, ',');
                    let count = parts
                        .next()
                        .and_then(|c| c.trim().parse::<usize>().ok())
                        .unwrap_or(0)
                        .min(6);
                    if let Some(track) = parts.next().and_then(grid_track) {
                        for _ in 0..count {
                            push(track, &mut tracks, &mut n);
                        }
                    }
                } else if let Some(track) = grid_track(token) {
                    push(track, &mut tracks, &mut n);
                }
            }
            st.grid_cols = tracks;
            st.grid_col_n = n as u8;
        }
        "grid-column" => {
            let value = lv.trim();
            if let Some(rest) = value.strip_prefix("span") {
                if let Ok(n) = rest.trim().parse::<u8>() {
                    st.grid_span = n.clamp(1, 6);
                }
            }
        }
        "white-space" => st.pre = lv.starts_with("pre"),
        "list-style" | "list-style-type" => {
            st.list_none = lv.split_whitespace().any(|t| t == "none")
        }
        "position" => st.fixed = lv == "fixed",
        "visibility" => st.hidden = lv == "hidden" || lv == "collapse",
        _ => {}
    }
}

fn grid_track(token: &str) -> Option<GridTrack> {
    let t = token.trim();
    if t == "auto" {
        return Some(GridTrack { unit: 3, value: 0 });
    }
    if let Some(v) = t.strip_suffix("fr") {
        return Some(GridTrack {
            unit: 2,
            value: (v.trim().parse::<f32>().ok()? * 1000.0) as i32,
        });
    }
    if let Some(v) = t.strip_suffix('%') {
        return Some(GridTrack {
            unit: 1,
            value: v.trim().parse::<i32>().ok()?,
        });
    }
    parse_len(t, 16).map(|l| match l {
        Length::Px(p) => GridTrack {
            unit: 0,
            value: p.max(0),
        },
        Length::Percent(p) => GridTrack { unit: 1, value: p },
        Length::Auto => GridTrack { unit: 3, value: 0 },
    })
}

fn side(name: &str) -> usize {
    if name.ends_with("top") {
        0
    } else if name.ends_with("right") {
        1
    } else if name.ends_with("bottom") {
        2
    } else {
        3
    }
}

// ---------------------------------------------------------------- cascade

fn presentational_hints(doc: &Document, id: NodeId) -> Vec<Decl> {
    let mut out = Vec::new();
    let mut push = |n: &str, v: String| {
        out.push(Decl {
            name: n.to_string(),
            value: v,
            important: false,
        })
    };
    let tag = doc.tag(id).unwrap_or("");
    if let Some(c) = doc.attr(id, "bgcolor") {
        push("background-color", fix_legacy_color(c));
    }
    if tag == "body" {
        if let Some(c) = doc.attr(id, "text") {
            push("color", fix_legacy_color(c));
        }
    }
    if tag == "font" {
        if let Some(c) = doc.attr(id, "color") {
            push("color", fix_legacy_color(c));
        }
        if let Some(s) = doc.attr(id, "size") {
            let px = match s.trim() {
                "1" => 10,
                "2" => 13,
                "3" => 16,
                "4" => 18,
                "5" => 24,
                "6" => 32,
                "7" => 48,
                _ => 0,
            };
            if px > 0 {
                push("font-size", alloc::format!("{}px", px));
            }
        }
    }
    if matches!(
        tag,
        "p" | "div" | "td" | "th" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "table"
    ) {
        if let Some(a) = doc.attr(id, "align") {
            push("text-align", a.to_string());
        }
    }
    if matches!(tag, "td" | "th") {
        let mut cur = doc.parent(id);
        while let Some(p) = cur {
            if doc.tag(p) == Some("table") {
                if let Some((n, _)) = doc.attr(p, "border").and_then(parse_num) {
                    if n > 0 {
                        push("border", "1px solid #808080".to_string());
                    }
                }
                if let Some((n, _)) = doc.attr(p, "cellpadding").and_then(parse_num) {
                    push("padding", alloc::format!("{}px", n / 1000));
                }
                break;
            }
            cur = doc.parent(p);
        }
    }
    if matches!(tag, "table" | "td" | "th") {
        if let Some(w) = doc.attr(id, "width") {
            let w = w.trim();
            if w.ends_with('%') {
                push("width", w.to_string());
            } else if let Some((n, _)) = parse_num(w) {
                push("width", alloc::format!("{}px", n / 1000));
            }
        }
    }
    out
}

fn fix_legacy_color(c: &str) -> String {
    let c = c.trim();
    if c.len() == 6 && c.chars().all(|x| x.is_ascii_hexdigit()) {
        alloc::format!("#{}", c)
    } else {
        c.to_string()
    }
}

/// Compute the style of every node. Index = `NodeId`.
pub fn compute_styles(doc: &Document, author: &[&Stylesheet]) -> Vec<ComputedStyle> {
    compute_styles_with_hover(doc, author, None)
}

/// Compute styles with one element treated as hovered. A `:hover` rule can
/// change any property in the cascade; callers re-layout after the pointer
/// moves to a different link.
pub fn compute_styles_with_hover(
    doc: &Document,
    author: &[&Stylesheet],
    hovered: Option<NodeId>,
) -> Vec<ComputedStyle> {
    let ua = Stylesheet::parse(UA_CSS);
    let mut sheets: Vec<&Stylesheet> = Vec::with_capacity(author.len() + 1);
    sheets.push(&ua);
    sheets.extend_from_slice(author);

    let mut out: Vec<ComputedStyle> = vec![ComputedStyle::root(); doc.nodes.len()];
    for id in 0..doc.nodes.len() {
        let parent = doc
            .parent(id)
            .map(|p| out[p])
            .unwrap_or_else(ComputedStyle::root);
        match &doc.nodes[id].kind {
            NodeKind::Document => {}
            NodeKind::Text(_) => out[id] = parent.inherit(),
            NodeKind::Element { .. } => {
                let mut st = parent.inherit();
                let hints = presentational_hints(doc, id);
                let inline = doc
                    .attr(id, "style")
                    .map(parse_declarations)
                    .unwrap_or_default();
                // (important, origin, specificity, order, decl)
                let mut matched: Vec<(u8, u8, u32, u32, &Decl)> = Vec::new();
                for (si, sheet) in sheets.iter().enumerate() {
                    let origin = if si == 0 { 0 } else { 2 };
                    for (ri, rule) in sheet.rules.iter().enumerate() {
                        let mut best: Option<u32> = None;
                        for sel in &rule.selectors {
                            if sel.matches_with_hover(doc, id, hovered) {
                                let sp = sel.specificity();
                                best = Some(best.map_or(sp, |b| b.max(sp)));
                            }
                        }
                        if let Some(sp) = best {
                            for d in &rule.decls {
                                matched.push((
                                    d.important as u8,
                                    origin,
                                    sp,
                                    ((si as u32) << 20) | ri as u32,
                                    d,
                                ));
                            }
                        }
                    }
                }
                for d in &hints {
                    matched.push((0, 1, 0, 0, d));
                }
                for d in &inline {
                    matched.push((d.important as u8, 3, 0, 0, d));
                }
                matched.sort_by_key(|m| (m.0, m.1, m.2, m.3));
                // font-size first so that em units of other properties resolve against it
                for m in matched
                    .iter()
                    .filter(|m| m.4.name == "font-size" || m.4.name == "font")
                {
                    apply(&mut st, &m.4.name, &m.4.value, &parent);
                }
                for m in matched.iter().filter(|m| m.4.name != "font-size") {
                    apply(&mut st, &m.4.name, &m.4.value, &parent);
                }
                if st.fixed {
                    st.display = Display::None;
                }
                out[id] = st;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#fff"), Some(0xffffff));
        assert_eq!(parse_color("#336699"), Some(0x336699));
        assert_eq!(parse_color("rgb(255, 0, 128)"), Some(0xff0080));
        assert_eq!(parse_color("rgba(0 0 255 / 0.5)"), Some(0x0000ff));
        assert_eq!(parse_color("rgba(0,0,0,0)"), None);
        assert_eq!(parse_color("RED"), Some(0xff0000));
        assert_eq!(parse_color("nonsense"), None);
    }

    #[test]
    fn lengths() {
        assert_eq!(parse_len("12px", 16), Some(Length::Px(12)));
        assert_eq!(parse_len("1.5em", 10), Some(Length::Px(15)));
        assert_eq!(parse_len("50%", 10), Some(Length::Percent(50)));
        assert_eq!(parse_len("0", 10), Some(Length::Px(0)));
        assert_eq!(parse_len("12", 10), None);
        assert_eq!(parse_len("auto", 10), Some(Length::Auto));
        assert_eq!(parse_len("12pt", 10), Some(Length::Px(16)));
    }

    fn style_of(html: &str, css: &str, tag: &str) -> ComputedStyle {
        let doc = Document::parse(html);
        let sheet = Stylesheet::parse(css);
        let st = compute_styles(&doc, &[&sheet]);
        st[doc.find_all(tag)[0]]
    }

    #[test]
    fn ua_defaults() {
        let s = style_of("<h1>x</h1>", "", "h1");
        assert_eq!(s.font_size, 32);
        assert!(s.bold);
        assert_eq!(s.display, Display::Block);
        let a = style_of("<a href=x>l</a>", "", "a");
        assert_eq!(a.color, 0x0000ee);
        assert!(a.underline);
        assert_eq!(
            style_of("<script>1</script>", "", "script").display,
            Display::None
        );
    }

    #[test]
    fn cascade_specificity_and_order() {
        let s = style_of(
            "<p id=a class=b>x</p>",
            "p{color:red} .b{color:blue} #a{color:lime} p{color:green}",
            "p",
        );
        assert_eq!(s.color, 0x00ff00);
        let s = style_of(
            "<p class=b style='color:#111'>x</p>",
            ".b{color:blue !important}",
            "p",
        );
        assert_eq!(s.color, 0x0000ff);
        let s = style_of(
            "<p class=b style='color:#111111'>x</p>",
            ".b{color:blue}",
            "p",
        );
        assert_eq!(s.color, 0x111111);
    }

    #[test]
    fn hover_changes_colour_background_and_underline() {
        let doc = Document::parse("<body style='margin:0'><a href=u>link</a></body>");
        let link = doc.find_all("a")[0];
        let sheet = Stylesheet::parse(
            "a{color:#000000;background:#ffffff;text-decoration:none}\n\
             a:hover{color:#ff0000;background:#eeeeee;text-decoration:underline}",
        );
        let normal = compute_styles(&doc, &[&sheet])[link];
        let hovered = compute_styles_with_hover(&doc, &[&sheet], Some(link))[link];
        let other = compute_styles_with_hover(&doc, &[&sheet], None)[link];
        assert_eq!(normal.color, 0x000000);
        assert_eq!(normal.bg, Some(0xffffff));
        assert!(!normal.underline);
        assert_eq!(hovered.color, 0xff0000);
        assert_eq!(hovered.bg, Some(0xeeeeee));
        assert!(hovered.underline);
        assert_eq!(other.color, normal.color);
    }

    #[test]
    fn inheritance() {
        let doc = Document::parse("<div style='color:red;font-size:20px'><span>t</span></div>");
        let st = compute_styles(&doc, &[]);
        let span = doc.find_all("span")[0];
        assert_eq!(st[span].color, 0xff0000);
        assert_eq!(st[span].font_size, 20);
        assert_eq!(st[span].display, Display::Inline);
        assert!(st[span].bg.is_none());
    }

    #[test]
    fn shorthand_box_properties() {
        let s = style_of(
            "<div>x</div>",
            "div{margin:1px 2px 3px;padding:4px 5px;border:2px solid #f00;width:50%}",
            "div",
        );
        assert_eq!(
            s.margin,
            [Length::Px(1), Length::Px(2), Length::Px(3), Length::Px(2)]
        );
        assert_eq!(s.padding, [4, 5, 4, 5]);
        assert_eq!(s.border_w, [2; 4]);
        assert_eq!(s.border_color, 0xff0000);
        assert_eq!(s.width, Length::Percent(50));
    }

    #[test]
    fn em_uses_own_font_size() {
        let s = style_of("<div>x</div>", "div{margin-top:2em;font-size:10px}", "div");
        assert_eq!(s.margin[0], Length::Px(20));
    }

    #[test]
    fn presentational_hints_apply() {
        let s = style_of("<body bgcolor=ff0000 text='#00ff00'>x</body>", "", "body");
        assert_eq!(s.bg, Some(0xff0000));
        assert_eq!(s.color, 0x00ff00);
    }

    #[test]
    fn fixed_is_hidden() {
        assert_eq!(
            style_of("<div>x</div>", "div{position:fixed}", "div").display,
            Display::None
        );
    }
}
