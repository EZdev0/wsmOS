# Animations

The Rust core owns every animation. The host supplies a monotonic millisecond
clock through `desktop_tick(ms)`. The core computes each pose from elapsed
time, so motion is independent of frame rate. All short desktop motion uses a
quadratic ease-out curve: it moves fast at the start and settles slowly.

## Durations and easing

| Animation | Duration | Easing | What moves |
| --- | --- | --- | --- |
| Boot to desktop | 260 ms | Ease-out slide | The boot screen slides up. A cream veil fades to the desktop. |
| Window open | 180 ms | Quadratic ease-out | The window grows from 90% of its size and lifts into place. |
| Window close | 160 ms | Quadratic ease-out | A ghost card shrinks to the centre and fades. |
| Window minimise | 180 ms | Quadratic ease-out | A ghost card shrinks to the app's dock slot and fades. |
| Window maximise | 170 ms | Quadratic ease-out | The window rectangle interpolates from the old rect to the full bounds. Restore uses the same motion. |
| Focus raise | 160 ms | Quadratic ease-out | The focused window's shadow grows. The window manager raises its z-order at once. |
| Launcher open | 170 ms | Quadratic ease-out | The panel rises and becomes near-opaque. The dim goes from 40 to 120. An 8 px block backdrop blur appears under the panel. |
| Launcher close | 170 ms | Quadratic ease-out reversed | The panel drops and fades. The dim and blur fall back to zero. |
| Dock hover | 120 ms | Quadratic ease-out | The hovered dock tile lifts up to 5 px. A label tooltip fades in above the dock. |
| Running-app dot | Colour pulse over the 500 ms idle repaint | None | A dot sits under each dock icon with an open window. |
| Toast | 180 ms in, 1400 ms hold, 200 ms out | Ease-out in | A card slides in from the right edge, holds, then fades. `Ctrl+S` in the Editor shows **Note saved**. |
| Terminal caret | 530 ms cycle | Square wave | The terminal prompt caret blinks. |
| Browser address caret | 530 ms cycle | Square wave | The caret in the focused address field blinks. |

The launcher dim uses a dark wash. The blur is real: the compositor averages
8x8 pixel blocks of the backdrop before it paints the panel. The panel is
slightly translucent, so the blurred backdrop shows through. The launcher
reuses the desktop frame captured before it opened, so each animation frame
rasterizes the dim, blur, and panel only, not the wallpaper and every window.
A 256-entry channel table makes the large dim wash one lookup per channel.

`desktop_animating()` also reports the dock hover ramp, so the lift finishes
before the host returns to its idle repaint cadence.

The dock tooltip uses the app's short name. The label only appears while the
pointer is over a dock slot and the launcher is closed.

## Timing source

`desktop_tick(ms)` sets the clock. The session computes progress as
`elapsed / duration` and clamps it to 100%. It uses integer math only. The host
does not step an animation by a fixed amount per frame, so a slow frame does not
slow the animation.

`desktop_animating()` returns true while the boot screen, a window, a ghost, a
maximise animation, the launcher, or a toast needs another frame. The host
draws while it is true and returns to its idle cadence when it is false.

## Reduced motion

Reduced motion is a theme setting. Turn it off in Settings, or run:

```sh
theme motion off
```

When motion is off:

- The boot screen goes straight to the desktop. There is no slide or veil.
- Window open, close, minimise, maximise, and focus raise are instant. No ghost
  card is kept.
- The launcher opens and closes at once. There is no dim ramp and no blur.
- Toasts do not appear.
- The terminal caret and browser address caret stay visible and do not blink.
- The wallpaper is static.

The core checks the motion flag before it starts each animation. It does not
run an animation and hide it later.

## Proof

`make wasm` runs the Rust ABI under Wasmtime. It checks that the desktop clock
advances, that a window opens, and that the animation flag returns to idle. It
also checks the browser fetch, CSS, image, and error states.

`make preview-browser` drives the real host in Chromium. It measures the Rust
frame cost (render plus canvas copy) during window open, window drag, launcher
open, and minimise, and reports p95 and max frame cost. The smooth-motion target
is p95 under 30 ms; a single frame above 33 ms at 1x CPU fails the run. The
wider p95 allowance covers scheduling noise on the shared two-CPU test VM. It also writes 5-frame strips for one window opening and one launcher
opening, so the easing is visible in the committed images. The suite checks that
reduced motion stops the boot slide, window motion, and launcher motion, and
that the animation flag stays idle. The Rust unit tests cover the ghost, toast,
hover, and caret paths under reduced motion.

`make verify` runs the host unit and integration tests. Those tests cover the
ease-out function, the window opening rect, the launcher close reversal, the
ghost lifetime, the toast timeline, and the reduced-motion path.

The animation constants live in `os/crates/aurora/src/desktop_session.rs`. The
paint code lives in `os/crates/aurora/src/desktop.rs`.


## Native UI motion (2026-12)

`ui.rs` adds cubic and quartic ease-out, overshoot, and staggered reveal
helpers. Boot, launcher, windows, and toasts keep the millisecond clock so
motion is frame-rate independent. Reduced motion snaps transitions and stops
wallpaper drift. The Field wallpaper draws drifting particles and faint
connective lines; the soft glow uses 28 stacked low-alpha discs to avoid
banding without a per-pixel blur.
