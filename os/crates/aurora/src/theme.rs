//! Desktop theme: accent colour, wallpaper, and motion.
//!
//! The theme is data, not a stylesheet. The compositor reads the colours from
//! here, and the shell can change the theme at run time, so a screenshot and a
//! command output can show the same value.

use alloc::string::String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Lime,
    Cyan,
    Amber,
    Violet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wallpaper {
    Field,
    Grid,
    Noir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub accent: Accent,
    pub wallpaper: Wallpaper,
    /// When false, the compositor freezes the animated backdrop.
    pub motion: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            accent: Accent::Lime,
            wallpaper: Wallpaper::Field,
            motion: true,
        }
    }
}

impl Accent {
    pub fn name(self) -> &'static str {
        match self {
            Accent::Lime => "lime",
            Accent::Cyan => "cyan",
            Accent::Amber => "amber",
            Accent::Violet => "violet",
        }
    }

    pub fn rgb(self) -> u32 {
        match self {
            Accent::Lime => 0xc9f57a,
            Accent::Cyan => 0x82e6e9,
            Accent::Amber => 0xffd07a,
            Accent::Violet => 0xc6aeff,
        }
    }

    pub fn next(self) -> Accent {
        match self {
            Accent::Lime => Accent::Cyan,
            Accent::Cyan => Accent::Amber,
            Accent::Amber => Accent::Violet,
            Accent::Violet => Accent::Lime,
        }
    }

    pub fn from_name(name: &str) -> Option<Accent> {
        match name {
            "lime" => Some(Accent::Lime),
            "cyan" => Some(Accent::Cyan),
            "amber" => Some(Accent::Amber),
            "violet" => Some(Accent::Violet),
            _ => None,
        }
    }
}

impl Wallpaper {
    pub fn name(self) -> &'static str {
        match self {
            Wallpaper::Field => "field",
            Wallpaper::Grid => "grid",
            Wallpaper::Noir => "noir",
        }
    }

    pub fn top(self) -> u32 {
        match self {
            Wallpaper::Field => 0x20352a,
            Wallpaper::Grid => 0x17271f,
            Wallpaper::Noir => 0x1d2220,
        }
    }

    pub fn bottom(self) -> u32 {
        match self {
            Wallpaper::Field => 0x090f0b,
            Wallpaper::Grid => 0x070d09,
            Wallpaper::Noir => 0x060807,
        }
    }

    pub fn from_name(name: &str) -> Option<Wallpaper> {
        match name {
            "field" => Some(Wallpaper::Field),
            "grid" => Some(Wallpaper::Grid),
            "noir" => Some(Wallpaper::Noir),
            _ => None,
        }
    }
}

impl Theme {
    pub fn accent_rgb(&self) -> u32 {
        self.accent.rgb()
    }

    pub fn describe(&self) -> String {
        alloc::format!(
            "theme: accent={} wallpaper={} motion={}",
            self.accent.name(),
            self.wallpaper.name(),
            if self.motion { "on" } else { "off" }
        )
    }

    /// Apply a `theme` command argument. Returns false for an unknown word.
    pub fn set(&mut self, word: &str) -> bool {
        if let Some(accent) = Accent::from_name(word) {
            self.accent = accent;
            return true;
        }
        if let Some(wallpaper) = Wallpaper::from_name(word) {
            self.wallpaper = wallpaper;
            return true;
        }
        match word {
            "motion" => {
                self.motion = true;
                true
            }
            "still" => {
                self.motion = false;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_cycle_covers_every_value() {
        let mut accent = Accent::Lime;
        let mut seen = alloc::vec::Vec::new();
        for _ in 0..4 {
            seen.push(accent);
            accent = accent.next();
        }
        assert_eq!(seen.len(), 4);
        assert_eq!(accent, Accent::Lime);
        assert_eq!(
            seen,
            [Accent::Lime, Accent::Cyan, Accent::Amber, Accent::Violet]
        );
    }

    #[test]
    fn names_round_trip() {
        for accent in [Accent::Lime, Accent::Cyan, Accent::Amber, Accent::Violet] {
            assert_eq!(Accent::from_name(accent.name()), Some(accent));
        }
        for wallpaper in [Wallpaper::Field, Wallpaper::Grid, Wallpaper::Noir] {
            assert_eq!(Wallpaper::from_name(wallpaper.name()), Some(wallpaper));
        }
    }

    #[test]
    fn set_updates_one_field_at_a_time() {
        let mut theme = Theme::default();
        assert!(theme.set("cyan"));
        assert_eq!(theme.accent, Accent::Cyan);
        assert_eq!(theme.wallpaper, Wallpaper::Field);
        assert!(theme.set("grid"));
        assert_eq!(theme.wallpaper, Wallpaper::Grid);
        assert!(theme.set("still"));
        assert!(!theme.motion);
        assert!(!theme.set("rainbow"));
        assert_eq!(
            theme.describe(),
            "theme: accent=cyan wallpaper=grid motion=off"
        );
    }

    #[test]
    fn wallpapers_are_distinct() {
        assert_ne!(Wallpaper::Field.top(), Wallpaper::Grid.top());
        assert_ne!(Wallpaper::Grid.top(), Wallpaper::Noir.top());
        for accent in [Accent::Lime, Accent::Cyan, Accent::Amber, Accent::Violet] {
            assert_ne!(accent.rgb(), 0);
        }
    }
}
