use std::fmt::Write as FmtWrite;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::math::*;
use crate::palette::Palette;
use crate::render::RenderMode;
use crate::scene::PreparedFrame;

// Compact 2-row and 3-row half-block pixel fonts for scaling bark text on larger terminals
// (capped at 3 rows tall so the bark bubble always stays proportional and never dominates).
const WOOF_MED: &[&str] = &["█   █ ▄▀▄ ▄▀▄ █▀▀ █", "▀▄▀▄▀ ▀▄▀ ▀▄▀ █▀  ▄"];
const ARF_MED: &[&str] = &["▄▀▄ █▀▀▄ █▀▀ █", "█▀█ █▀█  █▀  ▄"];

const WOOF_LG: &[&str] = &[
    "█   █ ▄▀▀▄ ▄▀▀▄ █▀▀▀ █",
    "█ █ █ █  █ █  █ █▀▀  ▀",
    " ▀ ▀   ▀▀   ▀▀  ▀    ▀",
];
const ARF_LG: &[&str] = &["▄▀▀▄ █▀▀▄ █▀▀▀ █", "█▀▀█ █▀█  █▀▀  ▀", "▀  ▀ ▀  ▀ ▀    ▀"];

/// Render a crisp, head-proportioned "woof!" / "arf!" pop near the snout.
/// Gently scales across 3 discrete tiers (1-row text -> 2-row half-block -> capped 3-row half-block)
/// so it stays balanced with the dog from tiny corner panes up to 4K terminals.
pub(crate) fn render_bark_bubble(frame: &PreparedFrame, area: Rect, buf: &mut Buffer) {
    let bark = frame.bark;
    if bark.text_alpha <= 0.08 || area.width < 16 || area.height < 8 {
        return;
    }
    let anchor = Vec3::new(1.58, 0.72 + bark.hop + (1.0 - bark.text_alpha) * 0.14, 0.0);
    let Some((ax, ay)) = frame.project_point(anchor, area) else {
        return;
    };

    let cell_scale = framing_scale(area.width as f32 / CELL_ASPECT, area.height as f32);
    let lines: &[&str] = if cell_scale >= 56.0 && area.width >= 30 && area.height >= 16 {
        if bark.text_index == 0 {
            WOOF_LG
        } else {
            ARF_LG
        }
    } else if cell_scale >= 34.0 && area.width >= 24 && area.height >= 12 {
        if bark.text_index == 0 {
            WOOF_MED
        } else {
            ARF_MED
        }
    } else if bark.text_index == 0 {
        &["woof!"]
    } else {
        &["arf!"]
    };

    let (r, g, b) = frame.palette.bark_rgb(bark.text_alpha, frame.anim_t);
    let mut style = Style::default().fg(Color::Rgb(r, g, b));
    if bark.text_alpha > 0.45 {
        style = style.add_modifier(Modifier::BOLD);
    }

    let box_w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
    let box_h = lines.len() as u16;

    let max_x = area.x + area.width.saturating_sub(box_w + 1);
    let start_x = ax.saturating_sub(box_w / 2).clamp(area.x, max_x);
    let max_y = area.y + area.height.saturating_sub(box_h + 1);
    let start_y = ay
        .saturating_sub(box_h.saturating_sub(1))
        .clamp(area.y, max_y);

    for (dy, line) in lines.iter().enumerate() {
        let y = start_y + dy as u16;
        for (dx, ch) in line.chars().enumerate() {
            if ch != ' ' {
                buf[(start_x + dx as u16, y)].set_char(ch).set_style(style);
            }
        }
    }
}

pub(crate) fn render_status_hint(
    hint_buf: &mut String,
    area: Rect,
    buf: &mut Buffer,
    paused: bool,
    mode: RenderMode,
    palette: Palette,
) {
    if area.height < 12 || area.width < 42 {
        return;
    }
    hint_buf.clear();
    if paused {
        let _ = write!(
            hint_buf,
            " paused · {} · {} · space · d · q ",
            mode.label(),
            palette.name
        );
    } else {
        let _ = write!(
            hint_buf,
            " ←/→ speed · ↑/↓ {} · d {} · space · q ",
            palette.name,
            mode.label()
        );
    }
    let text_len = hint_buf.chars().count() as u16;
    if text_len <= area.width {
        let x = area.x + (area.width - text_len) / 2;
        let y = area.y + area.height - 1;
        let a = palette.accent;
        let style = Style::default().fg(Color::Rgb(a.0, a.1, a.2));
        for (i, ch) in hint_buf.chars().enumerate() {
            buf[(x + i as u16, y)].set_char(ch).set_style(style);
        }
    }
}
