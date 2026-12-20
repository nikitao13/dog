use ratatui::layout::Rect;

use crate::math::*;
use crate::palette::Palette;

pub(crate) const CAM_PITCH: f32 = -0.18;
pub(crate) const CAM_DIST: f32 = 3.25;
pub(crate) const CAM_FOV: f32 = 2.05;
pub(crate) const CAM_TARGET_Y: f32 = 0.08;

#[derive(Clone, Copy)]
pub(crate) struct BarkState {
    pub(crate) amount: f32,     // 0..1 jaw open / bark impulse
    pub(crate) hop: f32,        // tiny upward hop during bark
    pub(crate) text_alpha: f32, // 0..1 for floating "WOOF!" / "ARF!"
    pub(crate) text_index: u8,  // alternates WOOF! / ARF!
}

/// Cute double-bark rhythm: two quick energetic woofs every ~2.6s.
pub(crate) fn bark_state(anim_t: f32) -> BarkState {
    let cycle = anim_t % 2.6;
    let pulse = |start: f32, dur: f32| -> f32 {
        let x = (cycle - start) / dur;
        if !(0.0..=1.0).contains(&x) {
            return 0.0;
        }
        (x * std::f32::consts::PI).sin().powf(0.75)
    };

    let b1 = pulse(0.25, 0.30);
    let b2 = pulse(0.68, 0.32);
    let amount = b1.max(b2);
    let hop = amount * 0.065;

    let text_fade = |start: f32, dur: f32| -> f32 {
        let x = (cycle - start) / dur;
        if !(0.0..=1.0).contains(&x) {
            return 0.0;
        }
        let fade_in = (x * 5.0).min(1.0);
        let fade_out = ((1.0 - x) * 1.5).clamp(0.0, 1.0);
        fade_in * fade_out
    };

    let t1 = text_fade(0.24, 0.50);
    let t2 = text_fade(0.67, 0.58);
    let (text_alpha, text_index) = if t2 > t1 { (t2, 1) } else { (t1, 0) };

    BarkState {
        amount,
        hop,
        text_alpha,
        text_index,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Material {
    Body,
    Nose,
    Eye,
    Glint,
    Tongue,
}

/// All frame-constant camera, lighting, bounding-volume, and SDF primitive data
/// precomputed once per frame so inner raymarching loops perform zero trig and
/// minimal divisions.
#[derive(Clone, Copy)]
pub(crate) struct PreparedFrame {
    // Camera basis in dog-local space
    pub(crate) ro: Vec3,
    pub(crate) cam_right: Vec3,
    pub(crate) cam_up: Vec3,
    pub(crate) cam_fwd: Vec3, // unit forward vector (camera -Z in local space)
    pub(crate) cam_fwd_fov: Vec3, // cam_fwd * CAM_FOV

    // Lighting vectors transformed into dog-local space (eliminates per-hit normal rotation)
    pub(crate) key_light: Vec3,
    pub(crate) fill_light: Vec3,
    pub(crate) view_dir: Vec3,
    pub(crate) half_vec: Vec3,

    // Tight local-space AABB for ray-box clipping & 2D screen-space projection
    pub(crate) aabb_min: Vec3,
    pub(crate) aabb_max: Vec3,
    // Slightly padded AABB for conservative cell-level cone marching
    pub(crate) cone_aabb_min: Vec3,
    pub(crate) cone_aabb_max: Vec3,

    // Animation / pose constants
    pub(crate) bob: f32,
    pub(crate) bark: BarkState,
    pub(crate) anim_t: f32,
    pub(crate) head_sin: f32,
    pub(crate) head_cos: f32,
    pub(crate) has_tongue: bool,

    // Precomputed SDF primitives
    pub(crate) torso: PreCone,
    pub(crate) chest: PreEllipsoid,
    pub(crate) belly: PreEllipsoid,
    pub(crate) neck: PreCapsule,
    pub(crate) head: PreEllipsoid,
    pub(crate) cheeks: PreEllipsoid,
    pub(crate) snout_top: PreCone,
    pub(crate) jaw: PreEllipsoid,
    pub(crate) ear_a: PreCone,
    pub(crate) ear_b: PreEllipsoid,
    pub(crate) front_leg: PreCone,
    pub(crate) back_leg: PreCone,
    pub(crate) tail: PreCone,
    pub(crate) tail_bound_c: Vec3,
    pub(crate) tongue: PreEllipsoid,
    pub(crate) nose_c: Vec3,
    pub(crate) eye_c: Vec3,
    pub(crate) glint_c: Vec3,

    pub(crate) palette: Palette,
}

impl PreparedFrame {
    pub(crate) fn new(yaw: f32, anim_t: f32, palette: Palette) -> Self {
        let bark = bark_state(anim_t);

        let ro = Vec3::new(0.0, CAM_TARGET_Y, CAM_DIST)
            .rot_x(CAM_PITCH)
            .rot_y(yaw);
        let cam_right = Vec3::new(1.0, 0.0, 0.0).rot_x(CAM_PITCH).rot_y(yaw);
        let cam_up = Vec3::new(0.0, 1.0, 0.0).rot_x(CAM_PITCH).rot_y(yaw);
        let cam_fwd = Vec3::new(0.0, 0.0, -1.0).rot_x(CAM_PITCH).rot_y(yaw);
        let cam_fwd_fov = cam_fwd.mul(CAM_FOV);

        // Transform view-space lights into dog-local space once per frame
        let key_view = Vec3::new(0.55, 0.72, 0.42).normalize();
        let fill_view = Vec3::new(-0.65, 0.15, -0.35).normalize();
        let view_dir_view = Vec3::new(0.0, 0.0, 1.0);
        let half_view = key_view.add(view_dir_view).normalize();

        let key_light = key_view.rot_x(CAM_PITCH).rot_y(yaw);
        let fill_light = fill_view.rot_x(CAM_PITCH).rot_y(yaw);
        let view_dir = view_dir_view.rot_x(CAM_PITCH).rot_y(yaw);
        let half_vec = half_view.rot_x(CAM_PITCH).rot_y(yaw);

        let bob = (anim_t * 4.2).sin() * 0.025 + bark.hop;
        let (head_sin, head_cos) = (bark.amount * 0.16).sin_cos();

        let jaw_drop = bark.amount * 0.16;
        let ear_sway = (anim_t * 4.2 - 0.5).sin() * 0.018;
        let ear_flare = bark.amount * 0.07;
        let ear_lift = bark.amount * 0.055;

        let wag_amp = 0.24 + bark.amount * 0.16;
        let wag = (anim_t * (8.5 + bark.amount * 4.0)).sin() * wag_amp;

        let aabb_min = Vec3::new(-1.24, -0.58 + bob, -0.58);
        let aabb_max = Vec3::new(1.37, 0.87 + bob, 0.58);
        let pad = Vec3::new(0.16, 0.16, 0.16);

        Self {
            ro,
            cam_right,
            cam_up,
            cam_fwd,
            cam_fwd_fov,
            key_light,
            fill_light,
            view_dir,
            half_vec,
            aabb_min,
            aabb_max,
            cone_aabb_min: aabb_min.sub(pad),
            cone_aabb_max: aabb_max.add(pad),
            bob,
            bark,
            anim_t,
            head_sin,
            head_cos,
            has_tongue: bark.amount > 0.18,
            // Tapered loaf torso: narrower, tidier rump instead of a big
            // spherical bowling-ball end, widening toward the chonky chest.
            torso: PreCone::new(
                Vec3::new(-0.69, 0.02, 0.0),
                Vec3::new(0.44, 0.01, 0.0),
                0.335,
                0.37,
            ),
            chest: PreEllipsoid::new(Vec3::new(0.36, -0.06, 0.0), Vec3::new(0.40, 0.38, 0.36)),
            belly: PreEllipsoid::new(Vec3::new(-0.14, -0.09, 0.0), Vec3::new(0.46, 0.40, 0.40)),
            neck: PreCapsule::new(Vec3::new(0.40, 0.05, 0.0), Vec3::new(0.62, 0.34, 0.0), 0.27),
            head: PreEllipsoid::new(Vec3::new(0.76, 0.48, 0.0), Vec3::new(0.34, 0.33, 0.32)),
            cheeks: PreEllipsoid::new(Vec3::new(0.87, 0.41, 0.16), Vec3::new(0.125, 0.10, 0.11)),
            snout_top: PreCone::new(
                Vec3::new(0.88, 0.45, 0.0),
                Vec3::new(1.17, 0.42 + bark.amount * 0.055, 0.0),
                0.16,
                0.125,
            ),
            // Soft, flattened lower lip/jaw that hinges down when barking
            // instead of a round tube.
            jaw: PreEllipsoid::new(
                Vec3::new(0.98, 0.34 - jaw_drop * 0.9, 0.0),
                Vec3::new(0.185, 0.065, 0.11),
            ),
            ear_a: PreCone::new(
                Vec3::new(0.64, 0.63, 0.25),
                Vec3::new(0.58 + ear_sway, 0.35 + ear_lift, 0.38 + ear_flare),
                0.13,
                0.105,
            ),
            ear_b: PreEllipsoid::new(
                Vec3::new(
                    0.60 + ear_sway,
                    0.46 + ear_lift * 0.5,
                    0.35 + ear_flare * 0.7,
                ),
                Vec3::new(0.135, 0.18, 0.085),
            ),
            // Cute little stump legs: short rounded cones widening slightly
            // toward a soft paw-shaped bottom (no bent horizontal foot).
            front_leg: PreCone::new(
                Vec3::new(0.40, -0.19, 0.22),
                Vec3::new(0.40, -0.43, 0.22),
                0.105,
                0.135,
            ),
            back_leg: PreCone::new(
                Vec3::new(-0.60, -0.17, 0.225),
                Vec3::new(-0.60, -0.42, 0.225),
                0.11,
                0.14,
            ),
            tail: PreCone::new(
                Vec3::new(-0.84, 0.16, 0.0),
                Vec3::new(-1.07, 0.48, wag),
                0.088,
                0.058,
            ),
            tail_bound_c: Vec3::new(-0.955, 0.32, wag * 0.5),
            tongue: PreEllipsoid::new(
                Vec3::new(1.05, 0.39 - jaw_drop * 0.85, 0.0),
                Vec3::new(0.07, 0.045, 0.06),
            ),
            nose_c: Vec3::new(1.22, 0.445 + bark.amount * 0.07, 0.0),
            eye_c: Vec3::new(0.965, 0.55, 0.205),
            glint_c: Vec3::new(0.990, 0.582, 0.238),
            palette,
        }
    }

    /// Exact hierarchical SDF distance evaluation for the chonky mini dachshund.
    /// Uses mathematically exact bounding-sphere guards so distant sub-assemblies
    /// are skipped without changing the surface or distance field.
    #[inline(always)]
    pub(crate) fn eval_dist(&self, mut p: Vec3) -> f32 {
        p.y -= self.bob;

        // CHONKY mini dachshund loaf torso + neck
        let mut d = self.torso.sd(p);
        if !self.chest.can_skip(p, d, 0.14) {
            d = smin(d, self.chest.sd(p), 0.14);
        }
        if !self.belly.can_skip(p, d, 0.14) {
            d = smin(d, self.belly.sd(p), 0.14);
        }
        if !self.neck.can_skip(p, d, 0.14) {
            d = smin(d, self.neck.sd(p), 0.14);
        }

        // Head assembly (puppy-sized head, floppy ears, snout, eyes & glint):
        // conservative bounding sphere in the pivoted local frame.
        let head_margin = d + 1.08;
        if head_margin > 0.0
            && p.sub(Vec3::new(0.83, 0.42, 0.0)).len_sq() < head_margin * head_margin
        {
            let qx = p.x - 0.68;
            let qy = p.y - 0.42;
            let ph = Vec3::new(
                qx * self.head_cos - qy * self.head_sin + 0.68,
                qx * self.head_sin + qy * self.head_cos + 0.42,
                p.z,
            );
            let ph_mir = Vec3::new(ph.x, ph.y, ph.z.abs());

            if !self.head.can_skip(ph, d, 0.12) {
                d = smin(d, self.head.sd(ph), 0.12);
            }
            if !self.cheeks.can_skip(ph_mir, d, 0.06) {
                d = smin(d, self.cheeks.sd(ph_mir), 0.06);
            }
            if !self.snout_top.can_skip(ph, d, 0.08) {
                d = smin(d, self.snout_top.sd(ph), 0.08);
            }
            if !self.jaw.can_skip(ph, d, 0.045) {
                d = smin(d, self.jaw.sd(ph), 0.045);
            }

            // Short floppy ears with a crisp crease where they meet the head
            // (smaller smin radii keep them visually distinct from the body).
            let ear_k = 0.04 + 0.05;
            if !self.ear_a.can_skip(ph_mir, d, ear_k) || !self.ear_b.can_skip(ph_mir, d, ear_k) {
                let ear_a = self.ear_a.sd(ph_mir);
                let ear_b = self.ear_b.sd(ph_mir);
                let ear = smin(ear_a, ear_b, 0.05);
                d = smin(d, ear, 0.04);
            }

            if self.has_tongue && !self.tongue.can_skip(ph, d, 0.0) {
                d = d.min(self.tongue.sd(ph));
            }
            if !sphere_can_skip(ph, self.nose_c, 0.082, d, 0.0) {
                d = d.min(sd_sphere(ph, self.nose_c, 0.082));
            }
            if !sphere_can_skip(ph_mir, self.eye_c, 0.062, d, 0.0) {
                d = d.min(sd_sphere(ph_mir, self.eye_c, 0.062));
            }
            if !sphere_can_skip(ph_mir, self.glint_c, 0.018, d, 0.0) {
                d = d.min(sd_sphere(ph_mir, self.glint_c, 0.018));
            }
        }

        // Stump-leg assembly (two mirrored rounded legs; conservative guards).
        if p.y < d + 0.15 {
            let pl = Vec3::new(p.x, p.y, p.z.abs());

            let fl_m = d + 0.42;
            if fl_m > 0.0 && pl.sub(Vec3::new(0.40, -0.30, 0.22)).len_sq() < fl_m * fl_m {
                if !self.front_leg.can_skip(pl, d, 0.07) {
                    d = smin(d, self.front_leg.sd(pl), 0.07);
                }
            }

            let bl_m = d + 0.45;
            if bl_m > 0.0 && pl.sub(Vec3::new(-0.60, -0.285, 0.225)).len_sq() < bl_m * bl_m {
                if !self.back_leg.can_skip(pl, d, 0.075) {
                    d = smin(d, self.back_leg.sd(pl), 0.075);
                }
            }
        }

        // Tail (smin k = 0.08; conservative bounding sphere guard)
        if p.x < d - 0.66 {
            let tail_m = d + 0.42;
            if tail_m > 0.0 && p.sub(self.tail_bound_c).len_sq() < tail_m * tail_m {
                if !self.tail.can_skip(p, d, 0.08) {
                    d = smin(d, self.tail.sd(p), 0.08);
                }
            }
        }

        d
    }

    /// Fast, exact material classification at a surface hit point `p` with distance `d_hit`.
    /// Avoids re-evaluating the 19-primitive body SDF on every hit pixel.
    #[inline(always)]
    pub(crate) fn classify_mat(&self, mut p: Vec3, d_hit: f32) -> Material {
        p.y -= self.bob;
        let head_margin = d_hit + 1.08;
        if head_margin <= 0.0
            || p.sub(Vec3::new(0.83, 0.42, 0.0)).len_sq() >= head_margin * head_margin
        {
            return Material::Body;
        }
        let qx = p.x - 0.68;
        let qy = p.y - 0.42;
        let ph = Vec3::new(
            qx * self.head_cos - qy * self.head_sin + 0.68,
            qx * self.head_sin + qy * self.head_cos + 0.42,
            p.z,
        );
        let ph_mir = Vec3::new(ph.x, ph.y, ph.z.abs());
        let eps = d_hit + 1e-4;
        if sd_sphere(ph_mir, self.glint_c, 0.018) <= eps {
            return Material::Glint;
        }
        if sd_sphere(ph_mir, self.eye_c, 0.062) <= eps {
            return Material::Eye;
        }
        if sd_sphere(ph, self.nose_c, 0.082) <= eps {
            return Material::Nose;
        }
        if self.has_tongue && self.tongue.sd(ph) <= eps {
            return Material::Tongue;
        }
        Material::Body
    }

    /// 4-tap tetrahedron normal (Inigo Quilez): 33% fewer SDF evaluations than 6-tap central diff.
    #[inline(always)]
    pub(crate) fn calc_normal(&self, p: Vec3) -> Vec3 {
        const E: f32 = 0.008;
        let d0 = self.eval_dist(Vec3::new(p.x + E, p.y - E, p.z - E));
        let d1 = self.eval_dist(Vec3::new(p.x - E, p.y - E, p.z + E));
        let d2 = self.eval_dist(Vec3::new(p.x - E, p.y + E, p.z - E));
        let d3 = self.eval_dist(Vec3::new(p.x + E, p.y + E, p.z + E));
        Vec3::new(d0 - d1 - d2 + d3, -d0 - d1 + d2 + d3, -d0 + d1 - d2 + d3).normalize()
    }

    /// Shade a surface hit point given its material.
    #[inline(always)]
    pub(crate) fn shade_hit(&self, hit_p: Vec3, mat: Material) -> Sample {
        if mat == Material::Eye {
            return Sample {
                lum: 0.0,
                r: 6,
                g: 6,
                b: 8,
                bold: false,
                mat,
                pos: hit_p,
            };
        }
        if mat == Material::Glint {
            return Sample {
                lum: 1.0,
                r: 255,
                g: 246,
                b: 255,
                bold: true,
                mat,
                pos: hit_p,
            };
        }

        let n = self.calc_normal(hit_p);
        let diff = n.dot(self.key_light).max(0.0);
        let fill = n.dot(self.fill_light).max(0.0) * 0.25;
        let rim = pow2_5(1.0 - n.dot(self.view_dir).max(0.0)) * 0.36;
        let spec = pow20(n.dot(self.half_vec).max(0.0)) * 0.55;

        let mut lum = (0.20 + diff * 0.70 + fill + rim + spec).clamp(0.0, 1.0);
        if mat == Material::Body {
            lum = self.palette.adjust_lum(hit_p, self.anim_t, lum);
        }

        let (r, g, b, bold) = match mat {
            Material::Body => {
                let (r, g, b) = self.palette.surface_rgb(hit_p, self.anim_t, lum, spec);
                (r, g, b, lum > 0.78)
            }
            Material::Nose => {
                let shine = (spec * 140.0).clamp(0.0, 120.0) as u8;
                (22 + shine / 2, 18 + shine / 2, 22 + shine / 2, spec > 0.45)
            }
            Material::Tongue => (255, 130, 155, lum > 0.65),
            Material::Eye | Material::Glint => (6, 6, 8, false),
        };

        Sample {
            lum,
            r,
            g,
            b,
            bold,
            mat,
            pos: hit_p,
        }
    }

    /// Branchless ray vs. dog-local AABB slab intersection.
    #[inline(always)]
    pub(crate) fn intersect_box(&self, rd: Vec3, bmin: Vec3, bmax: Vec3) -> Option<(f32, f32)> {
        let inv_x = 1.0 / if rd.x == 0.0 { 1e-12 } else { rd.x };
        let inv_y = 1.0 / if rd.y == 0.0 { 1e-12 } else { rd.y };
        let inv_z = 1.0 / if rd.z == 0.0 { 1e-12 } else { rd.z };

        let tx1 = (bmin.x - self.ro.x) * inv_x;
        let tx2 = (bmax.x - self.ro.x) * inv_x;
        let tmin = tx1.min(tx2);
        let tmax = tx1.max(tx2);

        let ty1 = (bmin.y - self.ro.y) * inv_y;
        let ty2 = (bmax.y - self.ro.y) * inv_y;
        let tmin = tmin.max(ty1.min(ty2));
        let tmax = tmax.min(ty1.max(ty2));

        let tz1 = (bmin.z - self.ro.z) * inv_z;
        let tz2 = (bmax.z - self.ro.z) * inv_z;
        let tmin = tmin.max(tz1.min(tz2));
        let tmax = tmax.min(tz1.max(tz2));

        let t0 = tmin.max(0.8);
        let t1 = tmax.min(8.0);
        if t1 >= t0 {
            Some((t0, t1))
        } else {
            None
        }
    }

    #[inline(always)]
    pub(crate) fn ray_dir(&self, u: f32, v: f32) -> Vec3 {
        self.cam_fwd_fov
            .add(self.cam_right.mul(u))
            .add(self.cam_up.mul(v))
            .normalize()
    }

    /// Conservative cell-level cone march along cell center ray.
    /// Returns `None` if all subpixel rays in the cell are guaranteed to miss,
    /// or `Some((t_safe, t_far))` bounding the subpixel march range.
    #[inline(always)]
    pub(crate) fn cone_march_cell(
        &self,
        u_c: f32,
        v_c: f32,
        cone_slope: f32,
    ) -> Option<(f32, f32)> {
        let rd = self.ray_dir(u_c, v_c);
        let (mut t, t_far) = self.intersect_box(rd, self.cone_aabb_min, self.cone_aabb_max)?;

        for _ in 0..32 {
            let p = self.ro.add(rd.mul(t));
            let d = self.eval_dist(p);
            let cone_r = t * cone_slope + 0.015;
            let step = d - cone_r;
            if step <= 0.02 {
                return Some((t, t_far));
            }
            t += step;
            if t > t_far {
                return None;
            }
        }
        Some((t, t_far))
    }

    /// March a single ray given an already-clipped `[t_start, t_far]` range (no extra AABB test).
    #[inline(always)]
    pub(crate) fn march_range(
        &self,
        u: f32,
        v: f32,
        mut t: f32,
        t_far: f32,
    ) -> Option<(f32, Vec3, Material)> {
        let rd = self.ray_dir(u, v);
        for _ in 0..40 {
            let p = self.ro.add(rd.mul(t));
            let d = self.eval_dist(p);
            if d < 0.011 {
                let mat = self.classify_mat(p, d);
                return Some((t, p, mat));
            }
            t += d;
            if t > t_far {
                break;
            }
        }
        None
    }

    /// Raymarch and shade a single ray with AABB slab clipping.
    #[inline(always)]
    pub(crate) fn shade_ray(&self, u: f32, v: f32) -> Option<Sample> {
        let rd = self.ray_dir(u, v);
        let (mut t, t_far) = self.intersect_box(rd, self.aabb_min, self.aabb_max)?;

        for _ in 0..40 {
            let p = self.ro.add(rd.mul(t));
            let d = self.eval_dist(p);
            if d < 0.011 {
                let mat = self.classify_mat(p, d);
                return Some(self.shade_hit(p, mat));
            }
            t += d;
            if t > t_far {
                break;
            }
        }
        None
    }

    /// Project a 3D point in dog-local space to floating-point cell coordinates relative to `area`.
    #[inline]
    pub(crate) fn project_local_f32(&self, p_local: Vec3, area: Rect) -> Option<(f32, f32)> {
        let d = p_local.sub(self.ro);
        let depth = d.dot(self.cam_fwd);
        if depth <= 0.2 {
            return None;
        }
        let u = d.dot(self.cam_right) * CAM_FOV / depth;
        let v = d.dot(self.cam_up) * CAM_FOV / depth;

        let w = area.width as f32;
        let h = area.height as f32;
        let scale = framing_scale(w / CELL_ASPECT, h);
        let col = w * 0.5 + u * (scale * 0.5 * CELL_ASPECT);
        let row = h * 0.5 - v * (scale * 0.5);
        Some((col, row))
    }

    /// Project a 3D point in dog-local space to terminal cell coordinates.
    pub(crate) fn project_point(&self, p_local: Vec3, area: Rect) -> Option<(u16, u16)> {
        let (col, row) = self.project_local_f32(p_local, area)?;
        let w = area.width as f32;
        let h = area.height as f32;
        if col < 0.0 || row < 0.0 || col >= w || row >= h {
            return None;
        }
        Some((area.x + col as u16, area.y + row as u16))
    }

    /// Project the 8 corners of the dog's 3D AABB to a tight 2D cell bounding box.
    pub(crate) fn screen_bbox(&self, area: Rect) -> ScreenBBox {
        let xs = [self.aabb_min.x, self.aabb_max.x];
        let ys = [self.aabb_min.y, self.aabb_max.y];
        let zs = [self.aabb_min.z, self.aabb_max.z];

        let mut min_c = f32::INFINITY;
        let mut max_c = f32::NEG_INFINITY;
        let mut min_r = f32::INFINITY;
        let mut max_r = f32::NEG_INFINITY;

        for &x in &xs {
            for &y in &ys {
                for &z in &zs {
                    if let Some((c, r)) = self.project_local_f32(Vec3::new(x, y, z), area) {
                        min_c = min_c.min(c);
                        max_c = max_c.max(c);
                        min_r = min_r.min(r);
                        max_r = max_r.max(r);
                    } else {
                        return ScreenBBox {
                            col_start: 0,
                            col_end: area.width,
                            row_start: 0,
                            row_end: area.height,
                        };
                    }
                }
            }
        }

        if !min_c.is_finite() {
            return ScreenBBox {
                col_start: 0,
                col_end: 0,
                row_start: 0,
                row_end: 0,
            };
        }

        let col_start = (min_c.floor() as i32 - 2).clamp(0, area.width as i32) as u16;
        let col_end = (max_c.ceil() as i32 + 2).clamp(0, area.width as i32) as u16;
        let row_start = (min_r.floor() as i32 - 2).clamp(0, area.height as i32) as u16;
        let row_end = (max_r.ceil() as i32 + 2).clamp(0, area.height as i32) as u16;

        ScreenBBox {
            col_start,
            col_end,
            row_start,
            row_end,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScreenBBox {
    pub(crate) col_start: u16,
    pub(crate) col_end: u16,
    pub(crate) row_start: u16,
    pub(crate) row_end: u16,
}

pub(crate) struct Sample {
    pub(crate) lum: f32,
    pub(crate) r: u8,
    pub(crate) g: u8,
    pub(crate) b: u8,
    pub(crate) bold: bool,
    pub(crate) mat: Material,
    pub(crate) pos: Vec3,
}

/// Pass-1 coarse cell-center ray result for 2-pass adaptive Braille rendering.
#[derive(Clone, Copy)]
pub(crate) struct CoarseCell {
    /// `< 0.0` means cone march proved all 8 subpixels miss; `>= 0.0` is safe subpixel start depth.
    pub(crate) t_safe: f32,
    pub(crate) t_far: f32,
    pub(crate) hit_t: f32,
    pub(crate) hit_p: Vec3,
    pub(crate) mat: Material,
    pub(crate) center_hit: bool,
}

impl CoarseCell {
    pub(crate) const MISS: Self = Self {
        t_safe: -1.0,
        t_far: 0.0,
        hit_t: 0.0,
        hit_p: Vec3::new(0.0, 0.0, 0.0),
        mat: Material::Body,
        center_hit: false,
    };
}
