# Native Rust UI

The desktop is painted by the `aurora` crate into one RGBA framebuffer. The host
only presents the canvas and forwards pointer, keyboard, clock, and network
events. There is no React, HTML, CSS, or canvas drawing for OS chrome or app
UI.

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

No new crate was added. Round 3 stays well below the 12 MB WASM limit and the
64 MB peak-memory limit; the measured values are in the round-3 report and in
`STATUS.md`.

## Native app surfaces

`os/crates/aurora/src/native_apps.rs` paints every app from live session state,
focused or unfocused:

- **Overview**: dark hero with orbit rings, two-line wordmark, wrapped subtitle,
  stat cards, and feature cards.
- **Settings**: grouped cards with inset labels, accent chips that reflow inside
  narrow cards, wallpaper previews, motion and relay toggles, and a shortcut
  footer.
- **Monitor**: metric cards, a live activity graph, a responsive allocator bar
  whose value wraps instead of clipping, a process table that stops at clean row
  edges, and an activity log.
- **Files**: location sidebar with hover state, breadcrumb and UP control,
  scrollable file list with icons and selection tied to the open preview,
  quick-look card, preview card, compact STORAGE summary on phones, and an empty
  state. Lists longer than twelve rows scroll instead of hiding entries.
- **Editor**: toolbar with Save and Preview/Edit, the file path laid out beside
  the file name (no overlap), line numbers, caret, status bar, and a markdown
  preview mode.
- **Terminal**: styled prompt, coloured scrollback with wrapping, and caret.
- **Calculator**: display card and a four-by-five key grid with hover feedback.
- **Docs**: dark library sidebar, hoverable card grid, formatted markdown pages
  with tinted blockquote cards, one dark rounded card per code block, wrapped
  code lines, and a fixed Prev/Index/Next footer that is always reachable.
  `markdown_height` mirrors the paint pass so the scroll cap reveals the last
  line on desktop and phone widths.
- **Render Lab**: wrapped subtitle, responsive feature cards, and palette
  swatches whose spacing adapts so every dot stays inside the card.
- **Browser**: the start page, loading view, and error view are fully native
  Rust graphics with their own hero, orbit mark, site cards, vector icons, and
  reflowing error buttons. Real loaded pages keep the Rust HTML/CSS engine, and
  the toolbar around them stays native Rust with a vector Back/Forward/Reload,
  external button, lock/globe address pill with focus ring and selection, and a
  native Go button.

Unfocused windows and many-window layouts keep painting native app surfaces;
they never fall back to legacy text pages while native data is available. The
kernel's focus-local page path stays intact for hosts that pass no native data.

## Round 3 gap list (from the round-2 screenshots and Axiom references)

These gaps were recorded before the round-3 code changes:

- **Browser start page**: still a legacy engine text page; toolbar used ASCII
  `<`, `>`, `R` glyphs and a plain field. Needed native hero, site cards,
  quick links, empty/loading/error states, lock icon, and a phone toolbar that
  fits Back, Forward, Reload, address, external, and Go.
- **Settings**: accent chips overflowed the card on phones, labels crowded the
  card top, and wallpaper previews needed inset spacing.
- **Files**: sparse mobile layout, selection highlight shown before a preview
  existed, rows capped at twelve with no scrolling, and no hover/selection
  feedback.
- **Docs**: code blocks were one tiny pill per line, blockquotes had no card
  treatment, the mobile header consumed most of the page, the footer could be
  clipped by the markdown clip region, and the scroll cap was a rough estimate.
- **Render Lab**: subtitle clipped on phones and palette dots overflowed the
  card.
- **Monitor**: allocator value clipped on phones and process rows cut mid-row.
- **Editor**: path drawn under the title and lost behind the editor surface.
- **Window chrome**: unfocused native windows fell back to legacy text pages.
- **Interaction**: global Escape blurred Docs before its own key handler, Docs
  library had no keyboard path, Files arrows did not move selection/preview, and
  Escape/app hover feedback was partial.
- **Adversarial**: narrow browser error buttons left the window, launcher footer
  clipped on phones, and >12 file entries were unreachable.

## Desktop chrome

Boot, wallpaper (Field, Grid, Noir), top bar, desktop tiles, dock, launcher,
windows, and toasts are painted in `desktop.rs`. Wallpaper Field uses a soft
glow, drifting particles, and faint connective lines. The launcher supports
search, arrow keys, Home/End, Enter on the selected card, and a no-results
state. Windows support traffic lights, drag, resize, double-click titlebar
maximize, and compact phone layouts. The phone launcher footer hides the
secondary counter line so help text stays inside the rounded panel.

## Keyboard and pointer

- Files: Up/Down move the selection and preview files, Enter opens the selected
  folder or file, Backspace goes to the parent folder.
- Docs: Enter opens the first manual from the library, ArrowLeft/ArrowRight move
  between manuals, Escape returns to the library.
- Browser: Escape leaves the address field; Back/Forward/Reload/Go and site
  cards route through native hit boxes.
- Hover feedback is painted from `AppData.pointer` (content-local) for Files
  rows, UP, Docs sidebar/cards/footer, Settings accent chips, Calculator keys,
  Render Lab, Browser cards/error buttons, and the browser toolbar field.

## Screenshots

Round-3 captures at 1024x768 and 412x915 are stored under
`docs/images/ui/round3/` with stable `<size>-<screen>.png` names:

- `boot`, `desktop`, `launcher`, `chrome` (Settings unfocused behind Calculator)
- `settings`, `browser-start`, `browser-error`, `files`, `files-preview`
- `editor`, `monitor`, `terminal`, `calculator`, `docs`, `docs-page`
- `renderlab`, `overview`

Round-1 and round-2 captures remain under `docs/images/ui/before/` and
`docs/images/ui/after/`.

## Panel scores (round 3)

Four independent read-only reviewers scored the real round-3 screenshots and
ran the checks. Scores are only recorded for screenshots in
`docs/images/ui/round3/`.

### Panel before and after

| Review role | Round 2 | Round 3 | Gate |
| --- | --- | --- | --- |
| Visual design critic | 6.0-8.5 (no screen >= 9) | 9.0-9.5 every screen at both sizes | >= 9, pass |
| Rust / performance critic | 9 / 8 / 8 | 9.0, no blockers | >= 9, pass |
| Interaction and mobile critic | 7.5 | 9.0, no blockers | >= 9, pass |
| Adversarial tester | 7.0 | 9.0, no blockers | >= 9, pass |

### Visual critic per screen (round 3)

| Screen | 1024x768 | 412x915 | Evidence |
| --- | ---: | ---: | --- |
| Boot | 9.5 | 9.5 | `round3/1024x768-boot.png`, `round3/412x915-boot.png` |
| Desktop | 9.0 | 9.0 | `round3/*-desktop.png` |
| Launcher | 9.0 | 9.5 | `round3/*-launcher.png` |
| Window chrome | 9.0 | 9.0 | `round3/*-chrome.png` |
| Settings | 9.0 | 9.0 | `round3/*-settings.png` |
| Browser start page | 9.0 | 9.0 | `round3/*-browser-start.png` |
| Browser error state | 9.0 | 9.0 | `round3/*-browser-error.png` |
| Files | 9.0 | 9.0 | `round3/*-files.png` |
| Files with preview | 9.0 | 9.0 | `round3/*-files-preview.png` |
| Editor | 9.0 | 9.0 | `round3/*-editor.png` |
| Monitor | 9.0 | 9.0 | `round3/*-monitor.png` |
| Terminal | 9.0 | 9.0 | `round3/*-terminal.png` |
| Calculator | 9.5 | 9.5 | `round3/*-calculator.png` |
| Docs library | 9.0 | 9.0 | `round3/*-docs.png` |
| Docs page | 9.0 | 9.0 | `round3/*-docs-page.png` |
| Render Lab | 9.0 | 9.0 | `round3/*-renderlab.png` |
| Overview | 9.0 | 9.0 | `round3/*-overview.png` |

### Measured round-3 budgets

- WASM module: 9,357,242 bytes (limit 12 MB).
- Peak WASM memory: 44,367,872 bytes (limit 64 MB); JS heap peak 11,900,000 bytes.
- Frames at 1x CPU: slowest 27.5 ms, 0 slow frames over 33 ms, p95 under 25 ms.
- Tests: 185 aurora lib tests, 61 Wasmtime smoke checks, 154 preview browser
  checks, 48 QEMU ELF boot checks.
- No new `unsafe` in `aurora`; no new crate.
