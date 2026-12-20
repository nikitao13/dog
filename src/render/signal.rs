use ratatui::style::Color;

use crate::math::*;
use crate::palette::quantize_rgb;
use crate::render::{OutCell, RenderJob};
use crate::scene::*;

const SIGNAL_DOTS: &[char] = &[' ', '·', '•', '●', '◉'];

#[inline(always)]
pub(crate) fn render_row(job: &RenderJob, row: u16, out: &mut Vec<OutCell>) {
    let area = job.area;
    let frame = &job.frame;
    let row_base_idx = ((area.y + row - job.buf_y) as usize) * (job.buf_width as usize)
        + (area.x - job.buf_x) as usize;
    let w = area.width as f32;
    let h = area.height as f32;
    let scale = framing_scale(w / CELL_ASPECT, h);
    let inv_half_scale_v = 2.0 / scale;
    let inv_half_scale_u = 2.0 / (scale * CELL_ASPECT);
    let half_w = w * 0.5;
    let half_h = h * 0.5;

    let dim = frame.palette.field_dim;
    let dim_fg = Color::Rgb(dim.0, dim.1, dim.2);
    let boost_fg = Color::Rgb(
        (dim.0 as f32 * 1.85).min(255.0) as u8,
        (dim.1 as f32 * 1.85).min(255.0) as u8,
        (dim.2 as f32 * 1.85).min(255.0) as u8,
    );

    let v = (half_h - (row as f32 + 0.5)) * inv_half_scale_v;
    let v2 = v * v;
    let in_row_bbox = row >= job.bbox.row_start && row < job.bbox.row_end;
    let ripple_phase = frame.anim_t * 2.6;
    let check_bark_ring = frame.bark.amount > 0.78;
    let bark_ring_offset = (1.0 - frame.bark.amount) * 1.8;

    for col in 0..area.width {
        let u = ((col as f32 + 0.5) - half_w) * inv_half_scale_u;
        let hit = if in_row_bbox && col >= job.bbox.col_start && col < job.bbox.col_end {
            frame.shade_ray(u, v)
        } else {
            None
        };

        if let Some(s) = hit {
            if s.mat == Material::Eye {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '●',
                    fg: Color::Rgb(6, 6, 8),
                    bg: Color::Reset,
                    bold: false,
                });
                continue;
            }
            if s.mat == Material::Glint {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '◉',
                    fg: Color::Rgb(255, 246, 255),
                    bg: Color::Reset,
                    bold: true,
                });
                continue;
            }

            let wave = ((s.pos.x * 2.8 - frame.anim_t * 4.2).sin() * 0.5 + 0.5) * 0.28;
            let intensity = (s.lum * 0.85 + wave + frame.bark.amount * 0.14).clamp(0.0, 1.0);
            let idx = ((intensity * (SIGNAL_DOTS.len() - 1) as f32).round() as usize)
                .clamp(1, SIGNAL_DOTS.len() - 1);
            let ch = SIGNAL_DOTS[idx];

            let (r, g, b) = if s.mat == Material::Tongue || s.mat == Material::Nose {
                (s.r, s.g, s.b)
            } else {
                frame
                    .palette
                    .surface_rgb(s.pos, frame.anim_t, intensity, wave * 0.9)
            };
            out.push(OutCell {
                idx: (row_base_idx + col as usize) as u32,
                ch,
                fg: quantize_rgb(r, g, b),
                bg: Color::Reset,
                bold: intensity > 0.76,
            });
        } else {
            let dist = (u * u * 0.75 + v2).sqrt();
            let bark_hit = check_bark_ring
                && ((dist - bark_ring_offset) * 12.0).cos() * frame.bark.amount > 0.78;
            if bark_hit {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '•',
                    fg: boost_fg,
                    bg: Color::Reset,
                    bold: false,
                });
            } else if (dist * 5.2 - ripple_phase).sin() > 0.62 {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '·',
                    fg: dim_fg,
                    bg: Color::Reset,
                    bold: false,
                });
            }
        }
    }
}
