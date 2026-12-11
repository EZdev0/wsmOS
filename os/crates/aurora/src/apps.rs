//! Application manifest and launcher filtering.
//!
//! The manifest is data only. The desktop dock, the top bar, the window titles,
//! the launcher, and the tests read the same table, so an app cannot appear in
//! one place and be missing in another.

use crate::desktop::DesktopApp;
use alloc::string::String;
use alloc::vec::Vec;

pub struct AppEntry {
    pub app: DesktopApp,
    pub name: &'static str,
    pub short: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    /// Extra words the launcher matches, kept separate from the description.
    pub keywords: &'static str,
}

pub const APPS: [AppEntry; 10] = [
    AppEntry {
        app: DesktopApp::Overview,
        name: "System Overview",
        short: "Overview",
        category: "system",
        description: "Architecture, capabilities, and system scope.",
        keywords: "home about start welcome",
    },
    AppEntry {
        app: DesktopApp::Browser,
        name: "Horizon Browser",
        short: "Horizon",
        category: "network",
        description: "Built-in documents rendered by the Rust engine.",
        keywords: "web html css page bookmarks",
    },
    AppEntry {
        app: DesktopApp::Terminal,
        name: "Terminal",
        short: "Terminal",
        category: "developer",
        description: "The live shell: files, processes, calculator.",
        keywords: "shell cli command console",
    },
    AppEntry {
        app: DesktopApp::Files,
        name: "Files",
        short: "Files",
        category: "system",
        description: "The in-memory VFS with real file operations.",
        keywords: "vfs directory folder storage ls",
    },
    AppEntry {
        app: DesktopApp::Monitor,
        name: "System Monitor",
        short: "Monitor",
        category: "system",
        description: "Windows, kernel threads, ticks, and memory.",
        keywords: "process cpu stats threads ps free",
    },
    AppEntry {
        app: DesktopApp::RenderLab,
        name: "Render Lab",
        short: "Render",
        category: "developer",
        description: "HTML, CSS, layout, and raster test page.",
        keywords: "html css layout raster paint test",
    },
    AppEntry {
        app: DesktopApp::Editor,
        name: "Editor",
        short: "Editor",
        category: "developer",
        description: "Edit a text note and save it into the VFS.",
        keywords: "write text note save",
    },
    AppEntry {
        app: DesktopApp::Settings,
        name: "Settings",
        short: "Settings",
        category: "system",
        description: "Accent, wallpaper, and motion, saved in this browser.",
        keywords: "theme colour color wallpaper motion preferences",
    },
    AppEntry {
        app: DesktopApp::Calculator,
        name: "Calculator",
        short: "Calc",
        category: "tools",
        description: "Integer calculator with clickable keys.",
        keywords: "math arithmetic numbers",
    },
    AppEntry {
        app: DesktopApp::Docs,
        name: "Documents",
        short: "Docs",
        category: "system",
        description: "Built-in notes on the merge, architecture, and tests.",
        keywords: "manual guide readme help notes",
    },
];

pub fn entry(app: DesktopApp) -> &'static AppEntry {
    APPS.iter()
        .find(|entry| entry.app == app)
        .unwrap_or(&APPS[0])
}

/// Stable number shown in the dock and used by the F-keys.
pub fn shortcut(app: DesktopApp) -> u8 {
    match app {
        DesktopApp::Overview => 1,
        DesktopApp::Browser => 2,
        DesktopApp::Terminal => 3,
        DesktopApp::Files => 4,
        DesktopApp::Monitor => 5,
        DesktopApp::RenderLab => 6,
        DesktopApp::Editor => 7,
        DesktopApp::Settings => 8,
        DesktopApp::Calculator => 9,
        DesktopApp::Docs => 10,
    }
}

/// Filter and rank the manifest by free text.
///
/// Every whitespace-separated token must match somewhere. Name matches rank
/// above short name and keywords, and those rank above description and
/// category, so typing an app name opens that app and not a program that
/// merely mentions the word in its description.
pub fn launch_filter(query: &str) -> Vec<DesktopApp> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|token| token.to_ascii_lowercase())
        .collect();
    let mut scored: Vec<(u8, usize, DesktopApp)> = APPS
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let name = entry.name.to_ascii_lowercase();
            let short = entry.short.to_ascii_lowercase();
            let keywords = entry.keywords.to_ascii_lowercase();
            let description = entry.description.to_ascii_lowercase();
            let category = entry.category.to_ascii_lowercase();
            let mut score = 0u8;
            for token in &tokens {
                let rank = if name.starts_with(token.as_str()) {
                    4
                } else if name.contains(token.as_str()) {
                    3
                } else if short.contains(token.as_str()) || keywords.contains(token.as_str()) {
                    2
                } else if description.contains(token.as_str()) || category.contains(token.as_str())
                {
                    1
                } else {
                    return None;
                };
                score = score.max(rank);
            }
            Some((score, index, entry.app))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, app)| app).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_manifest_entry_is_reachable() {
        for app in DesktopApp::DOCK {
            let info = entry(app);
            assert_eq!(info.app, app);
            assert!(!info.name.is_empty());
            assert!((1..=6).contains(&shortcut(app)));
        }
    }

    #[test]
    fn identity_surfaces_agree_across_the_app_stack() {
        // One manifest, several lookup surfaces. A wrong digit, scancode, or
        // dock label must fail here instead of surfacing as a UI mismatch.
        for (index, app) in DesktopApp::DOCK.iter().copied().enumerate() {
            let number = (index + 1) as u8;
            assert_eq!(shortcut(app), number);
            assert_eq!(DesktopApp::from_function(number), Some(app));
            let digit = char::from_digit(u32::from(number), 10).unwrap();
            assert_eq!(DesktopApp::from_digit(digit), Some(app));
            assert_eq!(DesktopApp::from_scancode(0x02 + index as u8), Some(app));
            assert!(app.dock_label().starts_with(&alloc::format!("{number} ")));
            assert!(!app.title().is_empty());
            assert!(!app.address().is_empty());
            for other in DesktopApp::DOCK {
                if other != app {
                    assert_ne!(app.title(), other.title());
                    assert_ne!(app.address(), other.address());
                    assert_ne!(app.dock_label(), other.dock_label());
                }
            }
        }
    }

    #[test]
    fn empty_query_lists_every_app() {
        assert_eq!(launch_filter("").len(), APPS.len());
        assert_eq!(launch_filter("   ").len(), APPS.len());
    }

    #[test]
    fn desktop_icons_cover_every_required_app() {
        // The browser desktop grid is data, not a hand-built list. This guard
        // keeps an icon from pointing at an app without a manifest entry.
        assert_eq!(DesktopApp::ICONS.len(), 7);
        for (index, app) in DesktopApp::ICONS.iter().copied().enumerate() {
            assert_eq!(entry(app).app, app);
            assert!(shortcut(app) >= 1);
            for other in &DesktopApp::ICONS[index + 1..] {
                assert_ne!(app, *other);
            }
        }
        for required in [
            DesktopApp::Terminal,
            DesktopApp::Files,
            DesktopApp::Editor,
            DesktopApp::Settings,
            DesktopApp::Monitor,
            DesktopApp::Calculator,
            DesktopApp::Docs,
        ] {
            assert!(DesktopApp::ICONS.contains(&required));
        }
        assert_eq!(launch_filter("calc").first(), Some(&DesktopApp::Calculator));
        assert_eq!(
            launch_filter("settings").first(),
            Some(&DesktopApp::Settings)
        );
        assert_eq!(launch_filter("editor").first(), Some(&DesktopApp::Editor));
        assert_eq!(launch_filter("docs").first(), Some(&DesktopApp::Docs));
    }

    #[test]
    fn filtering_matches_name_and_keywords_case_insensitively() {
        assert_eq!(launch_filter("term"), alloc::vec![DesktopApp::Terminal]);
        assert_eq!(launch_filter("SHELL"), alloc::vec![DesktopApp::Terminal]);
        assert_eq!(launch_filter("web"), alloc::vec![DesktopApp::Browser]);
        let mut system = launch_filter("system");
        assert_eq!(system[0], DesktopApp::Overview);
        assert_eq!(system[1], DesktopApp::Monitor);
        system.sort_by_key(|app| shortcut(*app));
        assert_eq!(
            system,
            alloc::vec![
                DesktopApp::Overview,
                DesktopApp::Files,
                DesktopApp::Monitor,
                DesktopApp::Settings,
                DesktopApp::Docs
            ]
        );
        assert!(launch_filter("nothing-matches-this").is_empty());
    }

    #[test]
    fn all_tokens_must_match() {
        assert_eq!(
            launch_filter("system monitor"),
            alloc::vec![DesktopApp::Monitor]
        );
        assert!(launch_filter("system terminal").is_empty());
    }

    #[test]
    fn name_matches_rank_above_description_matches() {
        // "files" is in the Files name and in the Terminal description.
        let results = launch_filter("files");
        assert_eq!(results.first(), Some(&DesktopApp::Files));
        assert!(results.contains(&DesktopApp::Terminal));
        assert_eq!(
            launch_filter("render").first(),
            Some(&DesktopApp::RenderLab)
        );
        assert_eq!(
            launch_filter("terminal").first(),
            Some(&DesktopApp::Terminal)
        );
    }
}
