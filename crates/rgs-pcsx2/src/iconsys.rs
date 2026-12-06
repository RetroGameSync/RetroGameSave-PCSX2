// SPDX-License-Identifier: AGPL-3.0-or-later
//! Save title from a PS2 `icon.sys` file (text only; icons and images are deliberately ignored).
//!
//! Layout (publicly documented PS2 save format) [I]: magic `PS2D` at 0x00; u16 at 0x06 = byte
//! offset of the second title line inside the title field; title at 0xC0, 68 bytes, Shift-JIS,
//! NUL-terminated. Games usually write full-width characters, which are folded to ASCII here.

const TITLE_OFFSET: usize = 0xC0;
const TITLE_LEN: usize = 68;

/// Returns the save title, with the two display lines joined by a space.
pub fn title(icon_sys: &[u8]) -> Option<String> {
    if !icon_sys.starts_with(b"PS2D") || icon_sys.len() < TITLE_OFFSET + 2 {
        return None;
    }
    let field = &icon_sys[TITLE_OFFSET..(TITLE_OFFSET + TITLE_LEN).min(icon_sys.len())];
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    let raw = &field[..end];
    let split = u16::from_le_bytes([icon_sys[6], icon_sys[7]]) as usize;
    let (l1, l2) = if split > 0 && split < raw.len() { raw.split_at(split) } else { (raw, &raw[raw.len()..]) };
    let decode = |b: &[u8]| -> String {
        let (s, _, _) = encoding_rs::SHIFT_JIS.decode(b);
        fold_fullwidth(&s).split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let t = [decode(l1), decode(l2)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

/// Full-width ASCII (U+FF01..U+FF5E) and the ideographic space to their ASCII forms.
fn fold_fullwidth(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFF01 + 0x21).unwrap_or(c),
            _ => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon_sys(title_sjis: &[u8], split: u16) -> Vec<u8> {
        let mut v = vec![0u8; 964];
        v[..4].copy_from_slice(b"PS2D");
        v[6..8].copy_from_slice(&split.to_le_bytes());
        v[TITLE_OFFSET..TITLE_OFFSET + title_sjis.len()].copy_from_slice(title_sjis);
        v
    }

    #[test]
    fn fullwidth_two_lines() {
        // "ＳＹＢ" + "２" in Shift-JIS full-width: Ｓ=82 72, Ｙ=82 78, Ｂ=82 61, ２=82 51
        let t = icon_sys(&[0x82, 0x72, 0x82, 0x78, 0x82, 0x61, 0x82, 0x51], 6);
        assert_eq!(title(&t).as_deref(), Some("SYB 2"));
    }

    #[test]
    fn ascii_and_japanese() {
        let t = icon_sys(b"Game Save", 0);
        assert_eq!(title(&t).as_deref(), Some("Game Save"));
        let t = icon_sys(&[0x82, 0xA0], 0); // あ
        assert_eq!(title(&t).as_deref(), Some("あ"));
    }

    #[test]
    fn rejects_non_icon_sys() {
        assert_eq!(title(b"nope"), None);
        assert_eq!(title(&icon_sys(b"", 0)), None);
    }
}
