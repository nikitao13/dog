use ratatui::style::Color;

use crate::math::*;
use crate::palette::quantize_rgb;
use crate::render::{OutCell, RenderJob};

#[inline(always)]
pub(crate) fn render_row(job: &RenderJob, row: u16, out: &mut Vec<OutCell>) {
    let area = job.area;
    let frame = &job.frame;
    let row_base_idx = ((area.y + row - job.buf_y) as usize) * (job.buf_width as usize)
        + (area.x - job.buf_x) as usize;
    let w = area.width as f32;
    let h = area.height as f32 * 2.0;
    let scale = framing_scale(w, h);
    let inv_half_scale = 2.0 / scale;
    let half_w = w * 0.5;
    let half_h = h * 0.5;

    let py_top = row as f32 * 2.0;
    let v_top = (half_h - (py_top + 0.5)) * inv_half_scale;
    let v_bot = (half_h - (py_top + 1.5)) * inv_half_scale;

    for col in job.bbox.col_start..job.bbox.col_end {
        let u = ((col as f32 + 0.5) - half_w) * inv_half_scale;
        let top = frame.shade_ray(u, v_top);
        let bot = frame.shade_ray(u, v_bot);

        match (top, bot) {
            (Some(t), Some(b)) => {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '▀',
                    fg: quantize_rgb(t.r, t.g, t.b),
                    bg: quantize_rgb(b.r, b.g, b.b),
                    bold: false,
                });
            }
            (Some(t), None) => {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '▀',
                    fg: quantize_rgb(t.r, t.g, t.b),
                    bg: Color::Reset,
                    bold: false,
                });
            }
            (None, Some(b)) => {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '▄',
                    fg: quantize_rgb(b.r, b.g, b.b),
                    bg: Color::Reset,
                    bold: false,
                });
            }
            (None, None) => {}
        }
    }
}
