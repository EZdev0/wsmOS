# Claim audit

Independent review of the merged result: every claim in [STATUS.md](STATUS.md), [TESTING.md](TESTING.md), and [README.md](../README.md) must be backed by code and recorded output. This file lists the claim, the evidence, the result, and the fix. "PASS" means the evidence was reproduced in this round.

Audit date: 11 December 2026. Commands run from the repository root with the local Rust/QEMU toolchain.

## Findings

| ID | Claim | Evidence | Result |
| --- | --- | --- | --- |
| A1 | Three archives exist and were reviewed | `git ls-tree -r --name-only bec8cd8059f71d89d738cb8213dd32cbdf2f656a \| grep -i '\.zip$'` lists the three archives; `unzip -Z1` lists their trees; sizes 363,138 / 207,373 / 400,872 bytes | PASS |
| A2 | Every candidate piece has a keep/port/drop decision with a reason | [MERGE.md](MERGE.md) decision table, 18 rows, each naming the archive piece and the Rust target or the reason to drop | PASS |
| A3 | The merge is one desktop session, not two projects | `os/crates/aurora-kernel/src/main.rs` owns one `Ui` and one `Framebuffer`; `desktop.rs:224` renders one frame from one `Session`; the shell, VFS, and windows share `Os` | PASS |
| A4 | Floating windows with focus, minimize, close, maximize, move, resize, cycle | `wm.rs:117` (`open`), `:157` (`focus`), `:171` (`close`), `:190` (`minimize`), `:209` (`toggle_maximize`), `:281` (`resize_focused`), `:235` (`cycle`); unit tests in `wm.rs`; QEMU checks at `qemu-test.py:334-363` | PASS |
| A5 | Launcher ranks "files" above Terminal | `apps.rs:96` `launch_filter` scores name > short/keywords > description; unit test asserts Files first; QEMU checks at `qemu-test.py:344-351`; screenshots `launcher.png`, `launcher-filter.png` | PASS |
| A6 | Themes are real and reachable | `theme.rs:10-140` accents/wallpapers/motion; `theme.rs:131` `set`; `shell.rs` `theme` command; QEMU check at `qemu-test.py:355` (`theme=2`) and `theme-cyan.png` | PASS |
| A7 | Terminal history and line kill work | `terminal.rs:66-92` `kill_line`, `recall_up`, `recall_down`; unit tests in `terminal.rs`; QEMU typed-command checks | PASS |
| A8 | Tab completion exists | `shell.rs:466` `complete`; unit tests in `shell.rs`; QEMU launcher/terminal input path | PASS |
| A9 | `tree`, `stat`, `storage` read real VFS entries | `shell.rs:437` tree walker; test `tree_stat_and_storage_read_real_entries` at `shell.rs:857`; QEMU `tree /etc` and `stat /etc/hostname` at `qemu-test.py:365-366` | PASS |
| A10 | Bookmarks are stored and listed | `shell.rs:837` test `theme_and_bookmark_commands_are_stateful`; Browser page bookmark strip; QEMU checks at `qemu-test.py:370-371` | PASS |
| A11 | The focused page is clipped to its window, and every frame is fully cleared | `desktop.rs:228` clears the frame; `raster.rs` clip rectangle; `browser.rs` `paint_clipped`; unit tests in `raster.rs`/`browser.rs`; screenshot crop at 2x showed no page pixels outside the window | PASS |
| A12 | The committed preview module still answers the current ABI | `make preview` copies `os/dist/aurora.wasm` and runs `python os/tests/wasm_smoke.py --module docs/preview/aurora.wasm`; 41 checks pass on the 508,677-byte module; CI repeats it at `.github/workflows/ci.yml:64` | PASS |
| A13 | The preview opens as the shared desktop, not a tabbed demo | A live Chromium session at 1400 and 400 px: a boot tap enters without a key, the Terminal icon focuses a window, `calc 42` returns `42`, `Ctrl+K` opens the launcher, reduced motion enters instantly, and a phone-size tap reaches the desktop; compositor snapshots are in [TESTING.md](TESTING.md) | PASS (live browser + compositor) |
| A14 | The preview loads no remote asset and no second script | `scripts/check_repo.py:221-247` `check_preview_host` requires exactly one local `host.js?v=N` tag, the local `aurora.wasm`, and no `http(s)://` in the host; run via `python scripts/check_repo.py`. It loads those own-origin files; it makes no third-party request | PASS |
| A15 | Test and gate counts in the docs match the run (134 unit, 19 integration, 41 Wasmtime, 48 QEMU by default, 21 browser) | `make verify` output quoted in [TESTING.md](TESTING.md) covers the 132/48 baseline; the page-surface follow-up adds two core tests (134 unit, reproduced with `cargo test -p aurora`) and an optional 19-check kernel capture stage (67 QEMU total, reproduced on 12 December 2026); the 21-check preview browser test runs in CI | PASS |
| A16 | The docs did not drift after the merge | Found stale numbers (78 unit, 35 QEMU) and "workspace" wording in STATUS/TESTING/README while the code had windows and 48 checks | **FIXED**: counts and terminology updated in README, STATUS, TESTING, CI; kernel log `[ui] window=` and `kinfo ui_opens=` now match |
| A17 | The preview host was syntactically valid | The first inline host had an unterminated string (mixed quotes), so the page showed "Loading..." forever with no output. `node --check docs/preview/host.js` reproduced `SyntaxError: Invalid or unexpected token` | **FIXED**: quote corrected, probes removed, `node --check` passes, browser run passes |
| A18 | The launcher opens the best match, not any match | Earlier, typing `files` opened Terminal because Terminal's description contains "files". The ranked filter was added and the unit test asserts Files first | **FIXED**: ranking + regression test in `apps.rs` |
| A19 | The suspected page-pixel leak outside the launcher window was real | A 2x pixel crop of `launcher-filter.png` showed the window border and only in-window glyphs; the "fragments" were a downscaled-view artifact. The full-frame clear and clipping are correct | **PASS** (suspicion disproved; the full-screen dim was also removed because the opaque panel does not need it) |
| A20 | Physical hardware, other QEMU/VGA implementations, kernel mouse input, and live networking | Not testable here; the kernel has no PS/2 mouse driver and no NIC. The browser session does have pointer and touch input, tested in Playwright | **NOT CHECKED** for hardware/kernel input; browser pointer/touch **PASS** |
| A21 | The landing page does not overstate its screenshots | `docs/index.html` now says kernel screenshots come from QEMU, preview snapshots from the shared Rust compositor, and the browser host is tested in CI | **FIXED** (2026-12-12 wording) |
| A22 | "No network request" is exact | The page fetches its own `host.js` and `aurora.wasm` at load; the old text said no request leaves the page | **FIXED**: README, the preview note, and A14 now say it loads only its own files and makes no third-party request |
| A23 | App identity cannot drift between the manifest and the UI | `apps.rs` tests check digit, F-key, scancode, shortcut, title, address, and dock label for the six shortcut apps, and that all seven desktop icons have a manifest entry; the suite is 132 tests | **FIXED** (guards added) |
| A24 | No dead window-manager surface | Removed unused `Window::title`, `WindowManager::is_open`, and `WindowManager::visible_count`; Clippy stays clean | **FIXED** |
| A25 | The preview's browser wiring is covered | `os/tests/preview_browser.py` loads `host.js` in Chromium, waits for boot readiness, presses `Enter`, uses keyboard-first `Ctrl+K`, clicks an icon, types into the terminal, reloads, and drags by touch; CI runs it. The compositor example writes the five committed images | **FIXED** (automated browser check) |
| A26 | The kernel's Overview, Browser, Editor, Settings, and Calculator pages keep the cream sans document look | Real QEMU screenshots in `docs/images/kernel-pages/` from `qemu-test.py --app-screenshots`; the clean run passed 67 checks with paper coverage 0.938-0.991 and luminance 235.1-244.8; `pages::tests::kernel_page_set_stays_cream_and_sans` asserts `#f6f7f4` and no `MONO` layout item | PASS |

## Honesty corrections made in this round

- "There are no JavaScript or TypeScript runtime sources" became "the only browser JavaScript is `docs/preview/host.js`". The old absolute claim is no longer true, so the README, AGENTS, and `check_repo.py` now name the exception and enforce its boundary.
- "This repository does not hide one behind a JavaScript website" was removed. The preview is a JavaScript host, and the docs say so.
- "Workspace" language in the kernel log and QEMU checks became "window" language, because the merged desktop is a floating window manager, not six full-screen workspaces.
- The C-ABI smoke test now also runs against the committed preview module, so a stale `docs/preview/aurora.wasm` fails CI.

## Reproduce

```sh
python scripts/check_repo.py
node --check docs/preview/host.js
make preview
make verify
python os/scripts/qemu-test.py --session-dir /tmp/session
```

`make verify` is the gate; it prints the exact counts quoted in [TESTING.md](TESTING.md). The browser evidence was produced with Playwright against the local preview served by `python3 -m http.server -d docs`.
