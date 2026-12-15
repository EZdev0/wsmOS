//! End-to-end engine tests: HTML in, pixels out.

use aurora::browser::Page;
use aurora::http;
use aurora::pages;
use aurora::raster::Framebuffer;
use aurora::ui_text;

fn render(html: &str, w: i32, h: i32) -> (Page, Framebuffer) {
    let mut page = Page::new("http://test.local/", html);
    page.relayout(w);
    let mut fb = Framebuffer::new(w, h);
    page.paint(&mut fb, 0);
    (page, fb)
}

fn count(fb: &Framebuffer, color: u32) -> usize {
    fb.pixels.iter().filter(|&&p| p == color).count()
}

#[test]
fn background_and_text_are_painted() {
    let (_, fb) = render(
        "<body style='background:#112233;color:#ffffff'><p>Hello</p></body>",
        320,
        100,
    );
    assert_eq!(fb.get(319, 99), 0x112233);
    assert!(count(&fb, 0xffffff) > 20, "text pixels expected");
}

#[test]
fn block_box_with_border_is_exact() {
    let html = "<body style='margin:0'><div style='margin:10px;border:2px solid #ff0000;padding:5px;background:#00ff00;height:20px;width:100px'></div></body>";
    let (_, fb) = render(html, 200, 100);
    // border box starts at (10,10): 2px red border
    assert_eq!(fb.get(10, 10), 0xff0000);
    assert_eq!(fb.get(11, 11), 0xff0000);
    // inside the border: green background (padding area)
    assert_eq!(fb.get(12, 12), 0x00ff00);
    // box is 100 + 2*5 + 2*2 = 114 wide, 20 + 10 + 4 = 34 high
    assert_eq!(fb.get(10 + 113, 10), 0xff0000);
    assert_eq!(fb.get(10 + 114, 10), 0xffffff);
    assert_eq!(fb.get(10, 10 + 33), 0xff0000);
    assert_eq!(fb.get(10, 10 + 34), 0xffffff);
}

#[test]
fn vertical_margins_collapse() {
    let html = "<body style='margin:0'><div style='margin:30px 0 20px 0;height:10px'></div><div style='margin:15px 0;height:10px'></div></body>";
    let (page, _) = render(html, 100, 100);
    // 30 (top) + 10 + max(20, 15) + 10 + 15 (trailing) = 85
    assert_eq!(page.content_height(), 85);
}

#[test]
fn text_wraps_to_multiple_lines() {
    let long = "word ".repeat(40);
    let html = alloc_format(&long);
    let (page, _) = render(&html, 200, 100);
    // 200px = 12 chars of 16px; 200 chars need many lines
    assert!(
        page.content_height() > 150,
        "height = {}",
        page.content_height()
    );
    let (page1, _) = render(
        "<body style='margin:0'><p style='margin:0'>one</p></body>",
        400,
        100,
    );
    assert!(page1.content_height() < 40);
}

fn alloc_format(s: &str) -> String {
    format!(
        "<body style='margin:0'><p style='margin:0'>{}</p></body>",
        s
    )
}

#[test]
fn hit_testing_resolves_links() {
    let html = "<body style='margin:0'><p style='margin:0'><a href='/next'>click me</a></p></body>";
    let (page, _) = render(html, 400, 100);
    assert_eq!(
        page.hit_test(5, 5).as_deref(),
        Some("http://test.local/next")
    );
    assert_eq!(page.hit_test(390, 90), None);
    let (page2, _) = render("<a href='javascript:void(0)'>x</a>", 400, 100);
    assert_eq!(page2.hit_test(2, 2), None);
}

#[test]
fn display_none_and_script_are_not_rendered() {
    let (page, _) = render("<body style='margin:0'><div style='display:none'>hidden</div><script>alert(1)</script></body>", 200, 100);
    assert_eq!(page.content_height(), 0);
}

#[test]
fn centered_text_is_centered() {
    let html =
        "<body style='margin:0;color:#000'><p style='margin:0;text-align:center'>I</p></body>";
    let (_, fb) = render(html, 200, 40);
    // find first/last column with ink
    let mut minx = i32::MAX;
    let mut maxx = 0;
    for y in 0..40 {
        for x in 0..200 {
            if fb.get(x, y) == 0 {
                minx = minx.min(x);
                maxx = maxx.max(x);
            }
        }
    }
    let mid = (minx + maxx) / 2;
    assert!((mid - 100).abs() <= 10, "mid = {}", mid);
}

#[test]
fn tables_split_width() {
    let html = "<body style='margin:0'><table style='width:100%'><tr><td style='background:#ff0000'>a</td><td style='background:#0000ff'>b</td></tr></table></body>";
    let (_, fb) = render(html, 200, 60);
    assert_eq!(fb.get(2, 2), 0xff0000);
    assert_eq!(fb.get(150, 2), 0x0000ff);
}

#[test]
fn external_css_can_be_added() {
    let mut page = Page::new(
        "http://a.b/",
        "<body style='margin:0'><p class=x style='margin:0'>t</p></body>",
    );
    page.add_stylesheet(".x{background:#abcdef;height:20px}");
    page.relayout(100);
    let mut fb = Framebuffer::new(100, 30);
    page.paint(&mut fb, 0);
    assert_eq!(fb.get(99, 19), 0xabcdef);
}

#[test]
fn scrolling_moves_content() {
    let html = "<body style='margin:0'><div style='height:100px'></div><div style='height:20px;background:#ff0000'></div></body>";
    let mut page = Page::new("http://a.b/", html);
    page.relayout(50);
    let mut fb = Framebuffer::new(50, 50);
    page.paint(&mut fb, 0);
    assert_eq!(fb.get(5, 5), 0xffffff);
    page.paint(&mut fb, 100);
    assert_eq!(fb.get(5, 5), 0xff0000);
}

#[test]
fn builtin_pages_render_without_panicking() {
    for name in ["home", "features", "kernel"] {
        let html = pages::builtin(name).unwrap();
        let (page, fb) = render(&html, 800, 600);
        assert!(page.content_height() > 100, "{}", name);
        assert!(
            fb.pixels.iter().any(|&p| p != fb.pixels[0]),
            "{} is blank",
            name
        );
    }
}

#[test]
fn http_response_to_page_pipeline() {
    let body = "<html><head><title>Net</title></head><body style='background:#336699'><h1>ok</h1></body></html>";
    let raw = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n", body.len(), body);
    let resp = http::parse_response(raw.as_bytes()).unwrap();
    assert_eq!(resp.status, 200);
    let (page, fb) = render(&resp.body_text(), 200, 100);
    assert_eq!(page.title, "Net");
    assert_eq!(fb.get(199, 99), 0x336699);
}

#[test]
fn hostile_inputs_do_not_panic() {
    let cases = [
        "",
        "<",
        "<<<<>>>>",
        "<div",
        "<div class='",
        "<a href=",
        "<style>{{{{</style><p>x",
        "<style>p{color:}</style><p>x",
        "&#99999999999;&#x;&",
        "<table><tr><td><table><tr><td>deep",
        "<div style='width:99999999px;height:-5px;margin:-99px auto'>x</div>",
        "<p style='font-size:0;line-height:0'>x</p>",
        "<p style='font-size:99999px'>x</p>",
        "\u{0}\u{1}\u{2}<p>\u{feff}x",
    ];
    for c in cases {
        let (_, fb) = render(c, 120, 80);
        assert_eq!(fb.pixels.len(), 120 * 80);
    }
    let deep = "<div>".repeat(2000) + "x";
    let (_, _) = render(&deep, 100, 100);
}

#[test]
fn repeated_layout_is_deterministic() {
    let html = pages::builtin("features").unwrap();
    let (_, a) = render(&html, 640, 480);
    let (_, b) = render(&html, 640, 480);
    assert_eq!(a.pixels, b.pixels);
}

#[test]
fn table_columns_align_across_rows_and_shrink_to_fit() {
    // Row 1 has a long first cell; row 2's first cell must get the same column width,
    // so the second column starts at the same x in both rows.
    let html = "<body style='margin:0'><table cellpadding=0 style='color:#000'>\
        <tr><td>aaaaaaaaaaaa</td><td style='background:#00ff00'>x</td></tr>\
        <tr><td>b</td><td style='background:#0000ff'>y</td></tr></table></body>";
    let (_, fb) = render(html, 600, 120);
    // The first column is as wide as its longest cell in the document face.
    let cell = ui_text::width(ui_text::doc(), "aaaaaaaaaaaa");
    assert_eq!(fb.get(cell, 2), 0x00ff00);
    assert_eq!(fb.get(cell - 1, 2), 0xffffff);
    let blue_y = (0..120)
        .find(|y| fb.get(cell, *y) == 0x0000ff)
        .expect("the second row is painted below the first");
    assert!(blue_y > 20);
    // shrink-to-fit: nothing painted far right of the table
    assert_eq!(fb.get(400, 2), 0xffffff);
}

#[test]
fn colspan_cells_span_columns() {
    let html = "<body style='margin:0'><table cellpadding=0 style='width:200px'>\
        <tr><td style='background:#ff0000' colspan=2>wide</td></tr>\
        <tr><td style='background:#00ff00'>a</td><td style='background:#0000ff'>b</td></tr></table></body>";
    let (_, fb) = render(html, 400, 100);
    assert_eq!(fb.get(0, 2), 0xff0000);
    assert_eq!(fb.get(199, 2), 0xff0000);
    assert_eq!(fb.get(0, 40), 0x00ff00);
    assert_eq!(fb.get(199, 40), 0x0000ff);
}

#[test]
fn table_border_attribute_zero_draws_no_border() {
    let with =
        "<body style='margin:0'><table border=1 cellpadding=0><tr><td>x</td></tr></table></body>";
    let without =
        "<body style='margin:0'><table border=0 cellpadding=0><tr><td>x</td></tr></table></body>";
    let (_, a) = render(with, 100, 60);
    let (_, b) = render(without, 100, 60);
    assert_eq!(a.get(0, 0), 0x808080);
    assert_eq!(b.get(0, 0), 0xffffff);
}

#[test]
fn table_cell_height_is_a_minimum_not_a_clip() {
    // 3 wrapped lines of text in a cell that asks for height:10px must still be fully included.
    let html = "<body style='margin:0'><table cellpadding=0 style='width:100px'><tr><td style='height:10px'>aaaaaa bbbbbb cccccc</td></tr></table><div style='height:5px;background:#ff0000'></div></body>";
    let (page, fb) = render(html, 200, 200);
    assert!(
        page.content_height() > 60,
        "height = {}",
        page.content_height()
    );
    // the red marker comes after the whole cell
    let red_y = (0..200).find(|&y| fb.get(1, y) == 0xff0000).unwrap();
    assert!(red_y >= 60, "red marker at {}", red_y);
}

#[test]
fn center_element_centers_shrink_to_fit_tables_but_not_their_text() {
    let html = "<body style='margin:0'><center><table cellpadding=0><tr><td style='background:#00ff00'>ab</td></tr></table></center></body>";
    let (_, fb) = render(html, 400, 60);
    // The table is as wide as "ab" in the document face and is centered.
    let width = ui_text::width(ui_text::doc(), "ab");
    let start = (400 - width) / 2;
    assert_eq!(fb.get(start - 1, 2), 0xffffff);
    assert_eq!(fb.get(start, 2), 0x00ff00);
    assert_eq!(fb.get(start + width - 1, 2), 0x00ff00);
    assert_eq!(fb.get(start + width, 2), 0xffffff);
}

#[test]
fn a_long_document_is_taller_than_its_viewport() {
    let mut html = String::from("<html><body>");
    for i in 0..300 {
        html.push_str(&format!("<p>row {i}</p>"));
    }
    html.push_str("</body></html>");
    let (page, _) = render(&html, 800, 400);
    assert!(
        page.content_height() > 3000,
        "height {}",
        page.content_height()
    );
}
