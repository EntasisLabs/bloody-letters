use grapheme_artifact::mir::MirProgram;
use serde_json::Value as JsonValue;

#[derive(Debug, Clone, Default)]
pub struct ThemeBook {
    pub themes: Vec<AuthorTheme>,
}

#[derive(Debug, Clone)]
pub struct AuthorTheme {
    pub name: String,
    pub tokens: Vec<AuthorToken>,
}

#[derive(Debug, Clone)]
pub struct AuthorToken {
    pub name: String,
    pub light_rgba: Option<u32>,
    pub dark_rgba: Option<u32>,
}

impl ThemeBook {
    pub fn from_mir(mir: &MirProgram) -> Self {
        let themes = mir
            .themes
            .iter()
            .map(|theme| AuthorTheme {
                name: theme.name.clone(),
                tokens: theme
                    .tokens
                    .iter()
                    .map(|tok| {
                        let light_rgba = parse_json_color(&tok.value);
                        let dark_rgba = tok
                            .dark
                            .as_ref()
                            .and_then(parse_json_color)
                            .or(light_rgba);
                        AuthorToken {
                            name: tok.name.clone(),
                            light_rgba,
                            dark_rgba,
                        }
                    })
                    .collect(),
            })
            .collect();
        Self { themes }
    }

    pub fn token_count(&self) -> usize {
        self.themes.iter().map(|t| t.tokens.len()).sum()
    }

    pub fn resolve_color(&self, theme: &str, key: &str, dark_mode: bool) -> Option<u32> {
        let tok = self
            .themes
            .iter()
            .find(|t| t.name == theme)?
            .tokens
            .iter()
            .find(|t| t.name == key)?;
        if dark_mode {
            tok.dark_rgba.or(tok.light_rgba)
        } else {
            tok.light_rgba
        }
    }
}

pub fn parse_json_color(value: &JsonValue) -> Option<u32> {
    value.as_str().and_then(parse_hex_rgba)
}

/// Parse `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` into packed `0xRRGGBBAA`.
pub fn parse_hex_rgba(raw: &str) -> Option<u32> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(pack_rgba(r, g, b, 255))
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            Some(pack_rgba(r, g, b, a))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(pack_rgba(r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(pack_rgba(r, g, b, a))
        }
        _ => None,
    }
}

pub fn pack_rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | (a as u32)
}

/// Resolve semantic color role names (fallback palette when a style uses `$role`).
pub fn resolve_role_color(role: &str, dark_mode: bool) -> Option<u32> {
    let hex = match (role, dark_mode) {
        ("surface" | "background" | "bg", true) => "#14161a",
        ("surface" | "background" | "bg", false) => "#f7f5f2",
        ("panel" | "card" | "elevated", true) => "#1c2026",
        ("panel" | "card" | "elevated", false) => "#ffffff",
        ("ink" | "text" | "primary", true) => "#f2f4f8",
        ("ink" | "text" | "primary", false) => "#18181b",
        ("muted" | "secondary", true) => "#98a2b3",
        ("muted" | "secondary", false) => "#52525b",
        ("accent", true) => "#ef4444",
        ("accent", false) => "#b91c1c",
        ("border" | "line", true) => "#2d333d",
        ("border" | "line", false) => "#e4e4e7",
        ("danger" | "destructive", _) => "#dc2626",
        ("success", _) => "#16a34a",
        ("warning", _) => "#d97706",
        _ => return None,
    };
    parse_hex_rgba(hex)
}
