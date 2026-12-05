// SPDX-License-Identifier: AGPL-3.0-or-later
//! Minimal, read-only INI reader for PCSX2 settings files.
//!
//! PCSX2 uses SimpleIni (`CSimpleIniA`, case-insensitive sections and keys) and writes
//! `key = value` lines. We only need lookups, so this parser is deliberately small:
//! - `[Section]` headers, `key = value` pairs, whitespace trimmed
//! - lines starting with `;` or `#` are comments
//! - section and key lookups are ASCII case-insensitive; the last duplicate wins
//! - a UTF-8 BOM at the start is ignored

use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct Ini {
    sections: HashMap<String, HashMap<String, String>>,
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut ini = Ini::default();
        let mut current = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                current = line[1..line.len() - 1].trim().to_ascii_lowercase();
                ini.sections.entry(current.clone()).or_default();
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                ini.sections
                    .entry(current.clone())
                    .or_default()
                    .insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        ini
    }

    /// Reads and parses a file. A missing file yields `Ok(None)`.
    pub fn load(path: &Path) -> std::io::Result<Option<Self>> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(Self::parse(&String::from_utf8_lossy(&bytes)))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .get(&section.to_ascii_lowercase())
            .and_then(|s| s.get(&key.to_ascii_lowercase()))
            .map(String::as_str)
    }

    /// Boolean parsing compatible with PCSX2's `StringUtil::FromChars<bool>`
    /// (true/yes/on/1 and false/no/off/0, case-insensitive). Unknown values yield `None`.
    pub fn get_bool(&self, section: &str, key: &str) -> Option<bool> {
        match self.get(section, key)?.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pcsx2_style() {
        let ini = Ini::parse(
            "\u{feff}[UI]\nSettingsVersion = 1\n; comment\n[MemoryCards]\nSlot1_Enable = true\nSlot1_Filename = My Card.ps2\n",
        );
        assert_eq!(ini.get("ui", "settingsversion"), Some("1"));
        assert_eq!(ini.get("MemoryCards", "SLOT1_FILENAME"), Some("My Card.ps2"));
        assert_eq!(ini.get_bool("MemoryCards", "Slot1_Enable"), Some(true));
        assert_eq!(ini.get("MemoryCards", "Slot2_Filename"), None);
    }

    #[test]
    fn last_duplicate_wins_and_value_may_contain_equals() {
        let ini = Ini::parse("[A]\nk = 1\nk = x=y\n");
        assert_eq!(ini.get("A", "k"), Some("x=y"));
    }

    #[test]
    fn bool_variants() {
        let ini = Ini::parse("[S]\na=No\nb=ON\nc=maybe\n");
        assert_eq!(ini.get_bool("S", "a"), Some(false));
        assert_eq!(ini.get_bool("S", "b"), Some(true));
        assert_eq!(ini.get_bool("S", "c"), None);
    }
}
