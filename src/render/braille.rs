use ratatui::style::Color;

use crate::math::*;
use crate::palette::quantize_rgb;
use crate::render::{OutCell, RenderJob};
use crate::scene::*;

/// Pass 1 of adaptive Braille: trace 1 cone-marched center ray per cell inside `bbox`.
#[inline(always)]
pub(crate) fn render_braille_coarse_row(job: &RenderJob, row: u16, out: &mut Vec<CoarseCell>) {
    let area = job.area;
    let frame = &job.frame;
    let sub_w = area.width as f32 * 2.0;
    let sub_h = area.height as f32 * 4.0;
    let scale = framing_scale(sub_w, sub_h);
    let inv_half_scale = 2.0 / scale;
    let half_w = sub_w * 0.5;
    let half_h = sub_h * 0.5;
    let cone_slope = (10.0_f32.sqrt() / (scale * CAM_FOV)) * 1.15;

    let py0 = row as usize * 4;
    let v_center = (half_h - (py0 as f32 + 2.0)) * inv_half_scale;

    for col in job.bbox.col_start..job.bbox.col_end {
        let px0 = col as usize * 2;
        let u_center = ((px0 as f32 + 1.0) - half_w) * inv_half_scale;
        let rd = frame.ray_dir(u_center, v_center);
        let Some((mut t, t_far)) =
            frame.intersect_box(rd, frame.cone_aabb_min, frame.cone_aabb_max)
        else {
            out.push(CoarseCell::MISS);
            continue;
        };

        let mut t_safe = t;
        let mut exited = false;
        for _ in 0..32 {
            let p = frame.ro.add(rd.mul(t));
            let d = frame.eval_dist(p);
            let cone_r = t * cone_slope + 0.015;
            let step = d - cone_r;
            if step <= 0.02 {
                t_safe = t;
                break;
            }
            t += step;
            t_safe = t;
            if t > t_far {
                exited = true;
                break;
            }
        }

        if exited {
            out.push(CoarseCell::MISS);
            continue;
        }

        // Continue marching this same center ray to classify solid interior cells
        let mut hit_t = 0.0_f32;
        let mut hit_p = Vec3::new(0.0, 0.0, 0.0);
        let mut mat = Material::Body;
        let mut center_hit = false;
        for _ in 0..32 {
            let p = frame.ro.add(rd.mul(t));
            let d = frame.eval_dist(p);
            if d < 0.011 {
                hit_t = t;
                hit_p = p;
                mat = frame.classify_mat(p, d);
                center_hit = true;
                break;
            }
            t += d;
            if t > t_far {
                break;
            }
        }

        out.push(CoarseCell {
            t_safe,
            t_far,
            hit_t,
            hit_p,
            mat,
            center_hit,
        });
    }
}

/// Pass 2 of adaptive Braille:
/// - Empty cells (`t_safe < 0`): 0 rays
/// - Solid interior body cells (3x3 neighborhood all smooth `Material::Body`): 0 extra rays, 1 normal
/// - Silhouette edges, seams, eyes, nose, tongue: full 8-subpixel march warm-started at `t_safe`
#[inline(always)]
pub(crate) fn render_braille_fine_row(
    job: &RenderJob,
    row: u16,
    coarse: &[CoarseCell],
    out: &mut Vec<OutCell>,
) {
    let area = job.area;
    let frame = &job.frame;
    let bbox = job.bbox;
    let cols = (bbox.col_end - bbox.col_start) as usize;
    let rows = (bbox.row_end - bbox.row_start) as usize;
    let local_r = (row - bbox.row_start) as usize;
    let row_base_idx = ((area.y + row - job.buf_y) as usize) * (job.buf_width as usize)
        + (area.x - job.buf_x) as usize;

    let sub_w = area.width as f32 * 2.0;
    let sub_h = area.height as f32 * 4.0;
    let scale = framing_scale(sub_w, sub_h);
    let inv_half_scale = 2.0 / scale;
    let half_w = sub_w * 0.5;
    let half_h = sub_h * 0.5;

    let py0 = row as usize * 4;
    let v_sub = [
        (half_h - (py0 as f32 + 0.5)) * inv_half_scale,
        (half_h - (py0 as f32 + 1.5)) * inv_half_scale,
        (half_h - (py0 as f32 + 2.5)) * inv_half_scale,
        (half_h - (py0 as f32 + 3.5)) * inv_half_scale,
    ];

    let has_v_neighbors = local_r > 0 && local_r + 1 < rows;

    for local_c in 0..cols {
        let cell = coarse[local_r * cols + local_c];
        if cell.t_safe < 0.0 {
            continue;
        }

        let col = bbox.col_start + local_c as u16;
        let px0 = col as usize * 2;

        // Check if this cell is solidly inside a smooth body patch (all 8 neighbors hit smooth Body)
        let is_solid_interior = cell.center_hit
            && cell.mat == Material::Body
            && has_v_neighbors
            && local_c > 0
            && local_c + 1 < cols
            && {
                let t0 = cell.hit_t;
                let mut ok = true;
                'nbr: for dr in [local_r - 1, local_r, local_r + 1] {
                    let base = dr * cols;
                    for dc in [local_c - 1, local_c, local_c + 1] {
                        let n = coarse[base + dc];
                        if !n.center_hit || n.mat != Material::Body || (n.hit_t - t0).abs() >= 0.08
                        {
                            ok = false;
                            break 'nbr;
                        }
                    }
                }
                ok
            };

        if is_solid_interior {
            let s = frame.shade_hit(cell.hit_p, Material::Body);
            let dot_lum = (s.lum * 0.92 + 0.16).clamp(0.0, 1.0);
            let mut mask: u32 = 0;
            for sy in 0..4usize {
                let bayer_row = &BAYER_4X4[(py0 + sy) & 3];
                if dot_lum > bayer_row[px0 & 3] {
                    mask |= BRAILLE_BITS[sy][0];
                }
                if dot_lum > bayer_row[(px0 + 1) & 3] {
                    mask |= BRAILLE_BITS[sy][1];
                }
            }
            if mask != 0 {
                let ch = char::from_u32(0x2800 + mask).unwrap_or(' ');
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch,
                    fg: quantize_rgb(s.r, s.g, s.b),
                    bg: Color::Reset,
                    bold: s.bold,
                });
            }
            continue;
        }

        // Edge, silhouette, depth seam, or facial feature cell: full 8-subpixel precision
        let u_sub = [
            ((px0 as f32 + 0.5) - half_w) * inv_half_scale,
            ((px0 as f32 + 1.5) - half_w) * inv_half_scale,
        ];

        let mut hits: [Option<(Vec3, Material)>; 8] = [None; 8];
        let mut total_hits: u32 = 0;
        let mut eye_hits: u32 = 0;
        let mut glint_hits: u32 = 0;
        let mut glint_mask: u32 = 0;
        let mut all_body = true;
        let mut t_min = f32::INFINITY;
        let mut t_max = f32::NEG_INFINITY;
        let mut p_sum = Vec3::new(0.0, 0.0, 0.0);

        for (sy, &v) in v_sub.iter().enumerate() {
            for (sx, &u) in u_sub.iter().enumerate() {
                if let Some((t, p, mat)) = frame.march_range(u, v, cell.t_safe, cell.t_far) {
                    let idx = sy * 2 + sx;
                    hits[idx] = Some((p, mat));
                    total_hits += 1;
                    if mat == Material::Glint {
                        glint_hits += 1;
                        glint_mask |= BRAILLE_BITS[sy][sx];
                        all_body = false;
                    } else if mat == Material::Eye {
                        eye_hits += 1;
                        all_body = false;
                    } else {
                        if mat != Material::Body {
                            all_body = false;
                        }
                        t_min = t_min.min(t);
                        t_max = t_max.max(t);
                        p_sum = p_sum.add(p);
                    }
                }
            }
        }

        if total_hits == 0 {
            continue;
        }

        if eye_hits > 0 && eye_hits * 2 >= total_hits {
            if glint_hits > 0 && glint_mask != 0 {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: char::from_u32(0x2800 + glint_mask).unwrap_or(' '),
                    fg: Color::Rgb(255, 246, 255),
                    bg: Color::Reset,
                    bold: true,
                });
            } else {
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch: '⣿',
                    fg: Color::Rgb(8, 8, 10),
                    bg: Color::Reset,
                    bold: false,
                });
            }
            continue;
        }

        if all_body && (t_max - t_min) < 0.06 {
            let inv_n = 1.0 / total_hits as f32;
            let s = frame.shade_hit(p_sum.mul(inv_n), Material::Body);
            let dot_lum = (s.lum * 0.92 + 0.16).clamp(0.0, 1.0);
            let mut mask: u32 = 0;
            for sy in 0..4usize {
                let bayer_row = &BAYER_4X4[(py0 + sy) & 3];
                for sx in 0..2usize {
                    if hits[sy * 2 + sx].is_some() && dot_lum > bayer_row[(px0 + sx) & 3] {
                        mask |= BRAILLE_BITS[sy][sx];
                    }
                }
            }
            if mask != 0 {
                let ch = char::from_u32(0x2800 + mask).unwrap_or(' ');
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch,
                    fg: quantize_rgb(s.r, s.g, s.b),
                    bg: Color::Reset,
                    bold: s.bold,
                });
            }
        } else {
            let mut mask: u32 = 0;
            let mut r_sum: u32 = 0;
            let mut g_sum: u32 = 0;
            let mut b_sum: u32 = 0;
            let mut hit_count: u32 = 0;
            let mut any_bold = false;

            for sy in 0..4usize {
                let bayer_row = &BAYER_4X4[(py0 + sy) & 3];
                for sx in 0..2usize {
                    let Some((p, mat)) = hits[sy * 2 + sx] else {
                        continue;
                    };
                    if mat == Material::Eye {
                        continue;
                    }
                    let s = frame.shade_hit(p, mat);
                    let dot_lum = (s.lum * 0.92 + 0.16).clamp(0.0, 1.0);
                    if dot_lum > bayer_row[(px0 + sx) & 3] {
                        mask |= BRAILLE_BITS[sy][sx];
                        r_sum += s.r as u32;
                        g_sum += s.g as u32;
                        b_sum += s.b as u32;
                        hit_count += 1;
                        any_bold |= s.bold;
                    }
                }
            }

            if mask != 0 && hit_count > 0 {
                let ch = char::from_u32(0x2800 + mask).unwrap_or(' ');
                let fg = quantize_rgb(
                    (r_sum / hit_count) as u8,
                    (g_sum / hit_count) as u8,
                    (b_sum / hit_count) as u8,
                );
                out.push(OutCell {
                    idx: (row_base_idx + col as usize) as u32,
                    ch,
                    fg,
                    bg: Color::Reset,
                    bold: any_bold,
                });
            }
        }
    }
}

/// Direct (non-adaptive) Braille row presenter for small/medium terminals.
#[inline(always)]
pub(crate) fn render_row(job: &RenderJob, row: u16, out: &mut Vec<OutCell>) {
    let area = job.area;
    let frame = &job.frame;
    let row_base_idx = ((area.y + row - job.buf_y) as usize) * (job.buf_width as usize)
        + (area.x - job.buf_x) as usize;
    let sub_w = area.width as f32 * 2.0;
    let sub_h = area.height as f32 * 4.0;
    let scale = framing_scale(sub_w, sub_h);
    let inv_half_scale = 2.0 / scale;
    let half_w = sub_w * 0.5;
    let half_h = sub_h * 0.5;
    // Half-diagonal in (u,v) from cell center to furthest Braille subpixel center:
    // sqrt((0.5 * du)^2 + (1.5 * dv)^2) = sqrt(10) / scale
    let cone_slope = (10.0_f32.sqrt() / (scale * CAM_FOV)) * 1.15;
    let use_cone = scale >= 95.0;

    // On smaller terminals where Braille dots are large relative to the dog, gently raise
    // the Bayer dot-density floor so shadowed areas stay solid and readable without black
    // gaps, while smoothly fading to the exact 0.16 halftone floor on large terminals.
    let small_boost = ((220.0 - scale) / 140.0).clamp(0.0, 1.0);
    let dot_floor = 0.16 + small_boost * 0.26;
    let dot_scale = 1.08 - dot_floor;

    let py0 = row as usize * 4;
    let v_center = (half_h - (py0 as f32 + 2.0)) * inv_half_scale;
    let v_sub = [
        (half_h - (py0 as f32 + 0.5)) * inv_half_scale,
        (half_h - (py0 as f32 + 1.5)) * inv_half_scale,
        (half_h - (py0 as f32 + 2.5)) * inv_half_scale,
        (half_h - (py0 as f32 + 3.5)) * inv_half_scale,
    ];

    for col in job.bbox.col_start..job.bbox.col_end {
        let px0 = col as usize * 2;
        let cone_range = if use_cone {
            let u_center = ((px0 as f32 + 1.0) - half_w) * inv_half_scale;
            let Some(range) = frame.cone_march_cell(u_center, v_center, cone_slope) else {
                continue;
            };
            Some(range)
        } else {
            None
        };

        let u_sub = [
            ((px0 as f32 + 0.5) - half_w) * inv_half_scale,
            ((px0 as f32 + 1.5) - half_w) * inv_half_scale,
        ];

        // Full exact per-subpixel shading for crisp small/medium terminal detail
        let mut mask: u32 = 0;
        let mut r_sum: u32 = 0;
        let mut g_sum: u32 = 0;
        let mut b_sum: u32 = 0;
        let mut hit_count: u32 = 0;
        let mut any_bold = false;
        let mut eye_hits: u32 = 0;
        let mut glint_hits: u32 = 0;
        let mut glint_mask: u32 = 0;
        let mut total_hits: u32 = 0;

        for (sy, &v) in v_sub.iter().enumerate() {
            let bayer_row = &BAYER_4X4[(py0 + sy) & 3];
            for (sx, &u) in u_sub.iter().enumerate() {
                let sample = if let Some((t_safe, t_far)) = cone_range {
                    frame
                        .march_range(u, v, t_safe, t_far)
                        .map(|(_, p, mat)| frame.shade_hit(p, mat))
                } else {
                    frame.shade_ray(u, v)
                };
                if let Some(s) = sample {
                    total_hits += 1;
                    if s.mat == Material::Glint {
                        glint_hits += 1;
                        glint_mask |= BRAILLE_BITS[sy][sx];
                    }
                    if s.mat == Material::Eye {
                        eye_hits += 1;
                        continue;
                    }
                    let dot_lum = (s.lum * dot_scale + dot_floor).clamp(0.0, 1.0);
                    if dot_lum > bayer_row[(px0 + sx) & 3] {
                        mask |= BRAILLE_BITS[sy][sx];
                        r_sum += s.r as u32;
                        g_sum += s.g as u32;
                        b_sum += s.b as u32;
                        hit_count += 1;
                        any_bold |= s.bold;
                    }
                }
            }
        }

        if eye_hits > 0 && eye_hits * 2 >= total_hits && glint_hits > 0 && glint_mask != 0 {
            out.push(OutCell {
                idx: (row_base_idx + col as usize) as u32,
                ch: char::from_u32(0x2800 + glint_mask).unwrap_or(' '),
                fg: Color::Rgb(255, 246, 255),
                bg: Color::Reset,
                bold: true,
            });
        } else if eye_hits > 0 && eye_hits * 2 >= total_hits {
            out.push(OutCell {
                idx: (row_base_idx + col as usize) as u32,
                ch: '⣿',
                fg: Color::Rgb(8, 8, 10),
                bg: Color::Reset,
                bold: false,
            });
        } else if mask != 0 && hit_count > 0 {
            let ch = char::from_u32(0x2800 + mask).unwrap_or(' ');
            let fg = quantize_rgb(
                (r_sum / hit_count) as u8,
                (g_sum / hit_count) as u8,
                (b_sum / hit_count) as u8,
            );
            out.push(OutCell {
                idx: (row_base_idx + col as usize) as u32,
                ch,
                fg,
                bg: Color::Reset,
                bold: any_bold,
            });
        }
    }
}
