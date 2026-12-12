//! Render deterministic compositor snapshots without a browser.
//!
//! This is the visual evidence tool for the shell. It drives the same shared
//! `DesktopSession` the WebAssembly host and the kernel use, then writes PPM
//! files that any image viewer or `PIL` can convert. It performs no network
//! request and paints no browser chrome.
//!
//! ```sh
//! cargo run --manifest-path os/Cargo.toml -p aurora --example snapshot -- /tmp/aurora
//! ```

use aurora::desktop::DesktopApp;
use aurora::desktop_session::DesktopSession;
use aurora::raster::Framebuffer;
use std::io::Write;

fn save(framebuffer: &Framebuffer, path: &str) {
    let mut file = std::fs::File::create(path).expect("create snapshot");
    write!(
        file,
        "P6\n{} {}\n255\n",
        framebuffer.width, framebuffer.height
    )
    .expect("write header");
    let mut rgb = Vec::with_capacity((framebuffer.width * framebuffer.height * 3) as usize);
    for pixel in &framebuffer.pixels {
        rgb.push((pixel >> 16) as u8);
        rgb.push((pixel >> 8) as u8);
        rgb.push(*pixel as u8);
    }
    file.write_all(&rgb).expect("write pixels");
    println!("wrote {path}");
}

fn boot(width: i32, height: i32, frames: u32) -> (DesktopSession, Framebuffer) {
    let mut session = DesktopSession::new(width, height);
    let mut framebuffer = Framebuffer::new(width, height);
    for _ in 0..frames {
        session.render(&mut framebuffer);
    }
    (session, framebuffer)
}

fn enter(session: &mut DesktopSession, framebuffer: &mut Framebuffer) {
    assert!(session.enter_workspace(), "the boot screen was not ready");
    for _ in 0..24 {
        session.render(framebuffer);
    }
    assert_eq!(session.phase_name(), "desktop");
}

fn main() {
    let prefix = std::env::args()
        .nth(1)
        .unwrap_or_else(|| String::from("/tmp/aurora"));

    let (mut session, mut framebuffer) = boot(1400, 900, 26);
    save(&framebuffer, &format!("{prefix}-boot.ppm"));
    session.set_clock("18:19");
    enter(&mut session, &mut framebuffer);
    session.open(DesktopApp::Terminal);
    for _ in 0..12 {
        session.render(&mut framebuffer);
    }
    for c in "ls /".chars() {
        session.key("", Some(c), false, false, false);
    }
    session.key("Enter", None, false, false, false);
    for c in "calc (2+3)*4".chars() {
        session.key("", Some(c), false, false, false);
    }
    session.key("Enter", None, false, false, false);
    for _ in 0..10 {
        session.render(&mut framebuffer);
    }
    save(&framebuffer, &format!("{prefix}-desktop.ppm"));

    session.key("k", None, true, false, false);
    for _ in 0..10 {
        session.render(&mut framebuffer);
    }
    save(&framebuffer, &format!("{prefix}-launcher.ppm"));
    session.key("Escape", None, false, false, false);

    session.close_all();
    session.open(DesktopApp::Docs);
    for _ in 0..14 {
        session.render(&mut framebuffer);
    }
    save(&framebuffer, &format!("{prefix}-docs.ppm"));

    let rect = session.wm.focused().expect("a window").rect;
    session.pointer_down(rect.x + 220, rect.y + 15);
    session.pointer_move(rect.x + 310, rect.y + 55);
    session.pointer_up();
    for _ in 0..6 {
        session.render(&mut framebuffer);
    }
    save(&framebuffer, &format!("{prefix}-drag.ppm"));

    let (mut phone, mut phone_frame) = boot(400, 640, 26);
    save(&phone_frame, &format!("{prefix}-phone-boot.ppm"));
    phone.set_clock("18:19");
    enter(&mut phone, &mut phone_frame);
    for _ in 0..4 {
        phone.render(&mut phone_frame);
    }
    save(&phone_frame, &format!("{prefix}-phone.ppm"));
}
