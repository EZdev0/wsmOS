# Native Rust UI

The desktop is painted by the `aurora` crate into one RGBA framebuffer. The host
only presents the canvas and forwards pointer, keyboard, clock, and network
events. There is no React, HTML, CSS, or canvas drawing for OS chrome or app UI.

## Paint engine

`os/crates/aurora/src/ui.rs` holds the shared primitives:

- anti-aliased rounded rectangles with per-corner radii, fills, 1 px strokes,
  inner highlights, and soft multi-pass shadows;
- vertical gradients with dithering, radial glows, and a band-free soft glow;
- glass panels that reuse the block blur, dark tint, and hairline border;
- clipping helpers, circles, dashed rings, lines, polygons, and corner restore;
- a hand-built lucide-style vector icon set drawn on a 24-unit grid at 16, 20,
  24, and 32 px with round strokes;
- motion helpers: cubic and quartic ease-out, overshoot, and staggered reveal.

No new crate was added. The measured WebAssembly module grew from 9,126,437 to
about 9.27 MB, well below the 12 MB budget, and peak WebAssembly memory stayed
near 44 MB, below the 64 MB budget.

## Native app surfaces

`os/crates/aurora/src/native_apps.rs` paints every non-Browser app from live
session state:

- **Overview**: dark hero with orbit rings, two-line wordmark, wrapped subtitle,
  stat cards, and feature cards.
- **Settings**: grouped cards, accent chips, wallpaper previews, motion and
  relay toggles, and a shortcut footer.
- **Monitor**: metric cards, a live activity graph, allocator bar, process
  table, and activity log.
- **Files**: location sidebar, breadcrumb, file rows, quick-look card, and file
  preview.
- **Editor**: toolbar with Save and Preview/Edit, line numbers, caret, status
  bar, and a markdown preview mode.
- **Terminal**: styled prompt, coloured scrollback with wrapping, and caret.
- **Calculator**: display card and a four-by-five key grid.
- **Docs**: dark library sidebar, card grid, formatted markdown pages with
  Prev/Index/Next navigation.
- **Render Lab**: responsive feature cards and palette swatches.

Browser keeps the Rust HTML/CSS engine for page content and paints its own
toolbar. Unfocused native windows paint the native vector card, never the old
text page. Native hit boxes are checked before the hidden page fallback.

## Desktop chrome

Boot, wallpaper (Field, Grid, Noir), top bar, desktop tiles, dock, launcher,
windows, and toasts are painted in `desktop.rs`. Wallpaper Field uses a soft
glow, drifting particles, and faint connective lines. The launcher supports
search, arrow keys, Home/End, Enter on the selected card, and a no-results
state. Windows support traffic lights, drag, resize, double-click titlebar
maximize, and compact phone layouts.

## Screenshots

Before and after captures at 1024x768 and 412x915 are stored under
`docs/images/ui/before/` and `docs/images/ui/after/`, including the Docs
markdown page and Editor preview states.
