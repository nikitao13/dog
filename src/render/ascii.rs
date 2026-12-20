use ratatui::style::Color;

use crate::math::*;
use crate::palette::quantize_rgb;
use crate::render::{OutCell, RenderJob};
use crate::scene::*;

const ASCII_RAMP: &[u8] = b" .:-=+*#%@";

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

    let v = (half_h - (row as f32 + 0.5)) * inv_half_scale_v;
    for col in job.bbox.col_start..job.bbox.col_end {
        let u = ((col as f32 + 0.5) - half_w) * inv_half_scale_u;
        if let Some(s) = frame.shade_ray(u, v) {
            if s.mat == Material::Eye {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '@',
                    fg: Color::Rgb(6, 6, 8),
                    bg: Color::Reset,
                    bold: false,
                });
                continue;
            }
            let idx = ((s.lum * (ASCII_RAMP.len() - 1) as f32).round() as usize)
                .clamp(1, ASCII_RAMP.len() - 1);
            let ch = ASCII_RAMP[idx] as char;
            out.push(OutCell {
                idx: (row_base_idx + col as usize) as u32,
                ch,
                fg: quantize_rgb(s.r, s.g, s.b),
                bg: Color::Reset,
                bold: s.bold,
            });
        }
    }
}
