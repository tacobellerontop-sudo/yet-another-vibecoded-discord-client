//! Unread badge derived from the page title.
//!
//! Discord's web app puts the mention count in the document title, e.g.
//! `(3) Discord | #general`, and a `•` prefix when there are unread messages
//! without mentions. Only that prefix is parsed; the rest of the title is
//! ignored.

use tauri::image::Image;
use tauri::{AppHandle, Runtime, WebviewWindow};

use crate::tray;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Unread {
    /// Number of mentions / DMs, from the `(N)` prefix.
    pub mentions: u32,
    /// `true` when the title has the `•` unread marker (or mentions).
    pub any: bool,
}

pub fn parse_title(title: &str) -> Unread {
    let t = title.trim_start();
    if let Some(rest) = t.strip_prefix('(') {
        if let Some(end) = rest.find(')') {
            let num = &rest[..end];
            // Discord may show e.g. "(99+)".
            let digits: String = num.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u32>() {
                let n = if num.ends_with('+') { n.max(100) } else { n };
                return Unread {
                    mentions: n,
                    any: n > 0,
                };
            }
        }
    }
    Unread {
        mentions: 0,
        any: t.starts_with('•'),
    }
}

/// Apply the unread state to the taskbar / launcher and the tray.
pub fn apply<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, unread: Unread) {
    // Linux: launcher badge (Unity launcher API: KDE, Ubuntu dock, …).
    #[cfg(target_os = "linux")]
    {
        let count = (unread.mentions > 0).then_some(unread.mentions as i64);
        let _ = window.set_badge_count(count);
    }
    // Windows has no badge count; use a taskbar overlay icon instead.
    #[cfg(windows)]
    {
        let icon = (unread.mentions > 0).then(|| overlay_icon(unread.mentions));
        let _ = window.set_overlay_icon(icon);
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = window;

    tray::set_unread(app, unread);
}

// ---------------------------------------------------------------------------
// Icon drawing (no image crates needed: plain RGBA buffers).

/// 3x5 bitmap digits, one row per u8 (lowest 3 bits, MSB = left pixel).
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];
const PLUS: [u8; 5] = [0b000, 0b010, 0b111, 0b010, 0b000];
const RED: [u8; 4] = [0xE5, 0x39, 0x35, 0xFF];
const WHITE: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];

fn put(buf: &mut [u8], w: u32, x: i32, y: i32, c: [u8; 4]) {
    if x < 0 || y < 0 || x as u32 >= w || y as u32 >= w {
        return;
    }
    let i = ((y as u32 * w + x as u32) * 4) as usize;
    buf[i..i + 4].copy_from_slice(&c);
}

fn disc(buf: &mut [u8], w: u32, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
    for y in 0..w as i32 {
        for x in 0..w as i32 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx * dx + dy * dy <= r * r {
                put(buf, w, x, y, c);
            }
        }
    }
}

fn glyph(buf: &mut [u8], w: u32, g: &[u8; 5], x0: i32, y0: i32, scale: i32) {
    for (row, bits) in g.iter().enumerate() {
        for col in 0..3 {
            if bits & (0b100 >> col) != 0 {
                for sy in 0..scale {
                    for sx in 0..scale {
                        put(
                            buf,
                            w,
                            x0 + col * scale + sx,
                            y0 + row as i32 * scale + sy,
                            WHITE,
                        );
                    }
                }
            }
        }
    }
}

/// Glyphs for a count: "1".."9", then "9+".
fn count_glyphs(n: u32) -> Vec<&'static [u8; 5]> {
    if n <= 9 {
        vec![&DIGITS[n as usize]]
    } else {
        vec![&DIGITS[9], &PLUS]
    }
}

/// Red disc with the count, filling a `size`x`size` square.
pub fn count_disc(n: u32, size: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    disc(&mut buf, size, s / 2.0, s / 2.0, s / 2.0, RED);
    let glyphs = count_glyphs(n);
    let scale = (size as i32 / 10).max(1);
    let gw = 3 * scale;
    let gap = scale;
    let total = glyphs.len() as i32 * gw + (glyphs.len() as i32 - 1) * gap;
    let x0 = (size as i32 - total) / 2;
    let y0 = (size as i32 - 5 * scale) / 2;
    for (i, g) in glyphs.iter().enumerate() {
        glyph(&mut buf, size, g, x0 + i as i32 * (gw + gap), y0, scale);
    }
    buf
}

#[cfg(windows)]
fn overlay_icon(n: u32) -> Image<'static> {
    const SIZE: u32 = 32;
    Image::new_owned(count_disc(n, SIZE), SIZE, SIZE)
}

/// The app icon with a red dot (and count, if it fits) in the corner.
pub fn tray_icon_with_badge<R: Runtime>(
    app: &AppHandle<R>,
    unread: Unread,
) -> Option<Image<'static>> {
    let base = app.default_window_icon()?;
    let (w, h) = (base.width(), base.height());
    if w != h || w < 16 {
        return None;
    }
    let mut rgba = base.rgba().to_vec();
    if unread.any {
        let size = w / 2;
        let dot = if unread.mentions > 0 {
            count_disc(unread.mentions, size)
        } else {
            let mut b = vec![0u8; (size * size * 4) as usize];
            let s = size as f32;
            disc(&mut b, size, s / 2.0, s / 2.0, s / 2.5, WHITE);
            b
        };
        // Bottom-right corner.
        let off = w - size;
        for y in 0..size {
            for x in 0..size {
                let si = ((y * size + x) * 4) as usize;
                if dot[si + 3] == 0 {
                    continue;
                }
                let di = (((y + off) * w + (x + off)) * 4) as usize;
                rgba[di..di + 4].copy_from_slice(&dot[si..si + 4]);
            }
        }
    }
    Some(Image::new_owned(rgba, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_discord_titles() {
        assert_eq!(
            parse_title("(3) Discord | #general"),
            Unread {
                mentions: 3,
                any: true
            }
        );
        assert_eq!(
            parse_title("• Discord | Friends"),
            Unread {
                mentions: 0,
                any: true
            }
        );
        assert_eq!(parse_title("Discord"), Unread::default());
        assert_eq!(parse_title("(99+) Discord").mentions, 100);
        assert_eq!(parse_title("(general) chat"), Unread::default());
    }

    #[test]
    fn count_disc_has_red_and_white_pixels() {
        let buf = count_disc(7, 32);
        assert_eq!(buf.len(), 32 * 32 * 4);
        assert!(buf.chunks(4).any(|p| p == RED));
        assert!(buf.chunks(4).any(|p| p == WHITE));
    }
}
