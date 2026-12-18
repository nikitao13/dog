use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Widget;
use ratatui::Terminal;

const ASCII_RAMP: &[u8] = b" .:-=+*#%@";
const SIGNAL_DOTS: &[char] = &[' ', '·', '•', '●', '◉'];
const CELL_ASPECT: f32 = 2.0; // typical terminal cell height / width ratio
const CAM_PITCH: f32 = -0.18;
const CAM_DIST: f32 = 3.25;
const CAM_FOV: f32 = 2.05;
const CAM_TARGET_Y: f32 = 0.08;

/// Pick a framing scale so the chonky dog fills ~72-76% of the terminal window
/// with comfortable breathing room for the bark bubble at any aspect ratio.
#[inline]
fn framing_scale(sub_w: f32, sub_h: f32) -> f32 {
    (sub_w / 1.18).min(sub_h / 0.76)
}

// Unicode Braille bit mapping for a 2x4 subpixel grid:
// (0,0)=0x01  (1,0)=0x08
// (0,1)=0x02  (1,1)=0x10
// (0,2)=0x04  (1,2)=0x20
// (0,3)=0x40  (1,3)=0x80
const BRAILLE_BITS: [[u32; 2]; 4] = [
    [0x01, 0x08],
    [0x02, 0x10],
    [0x04, 0x20],
    [0x40, 0x80],
];

// Ordered 4x4 Bayer dithering matrix for smooth dot-field shading
const BAYER_4X4: [[f32; 4]; 4] = [
    [0.5 / 16.0, 8.5 / 16.0, 2.5 / 16.0, 10.5 / 16.0],
    [12.5 / 16.0, 4.5 / 16.0, 14.5 / 16.0, 6.5 / 16.0],
    [3.5 / 16.0, 11.5 / 16.0, 1.5 / 16.0, 9.5 / 16.0],
    [15.5 / 16.0, 7.5 / 16.0, 13.5 / 16.0, 5.5 / 16.0],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum RenderMode {
    Braille,
    SignalField,
    HalfBlock,
    Ascii,
}

impl RenderMode {
    fn next(self) -> Self {
        match self {
            Self::Braille => Self::SignalField,
            Self::SignalField => Self::HalfBlock,
            Self::HalfBlock => Self::Ascii,
            Self::Ascii => Self::Braille,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Braille => "dots",
            Self::SignalField => "signal",
            Self::HalfBlock => "blocks",
            Self::Ascii => "ascii",
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    name: &'static str,
    // Body RGB: base + lum * span + highlight tint from (lum^2 + spec)
    base: (f32, f32, f32),
    span: (f32, f32, f32),
    hi: (f32, f32, f32),
    // Subtle background signal dot color & UI hint color
    field_dim: (u8, u8, u8),
    accent: (u8, u8, u8),
}

const PALETTES: &[Palette] = &[
    Palette {
        name: "red",
        base: (108.0, 12.0, 22.0),
        span: (147.0, 76.0, 72.0),
        hi: (0.0, 45.0, 40.0),
        field_dim: (68, 22, 26),
        accent: (155, 58, 66),
    },
    Palette {
        name: "cyan",
        base: (12.0, 88.0, 120.0),
        span: (68.0, 162.0, 135.0),
        hi: (50.0, 20.0, 15.0),
        field_dim: (18, 52, 68),
        accent: (70, 165, 195),
    },
    Palette {
        name: "green",
        base: (14.0, 96.0, 44.0),
        span: (72.0, 159.0, 98.0),
        hi: (45.0, 15.0, 30.0),
        field_dim: (20, 62, 34),
        accent: (70, 175, 102),
    },
    Palette {
        name: "amber",
        base: (118.0, 58.0, 8.0),
        span: (137.0, 146.0, 64.0),
        hi: (0.0, 35.0, 55.0),
        field_dim: (68, 42, 16),
        accent: (185, 122, 42),
    },
    Palette {
        name: "pink",
        base: (118.0, 20.0, 76.0),
        span: (137.0, 108.0, 132.0),
        hi: (0.0, 48.0, 38.0),
        field_dim: (66, 22, 48),
        accent: (188, 82, 140),
    },
    Palette {
        name: "violet",
        base: (66.0, 26.0, 126.0),
        span: (124.0, 108.0, 129.0),
        hi: (42.0, 42.0, 0.0),
        field_dim: (42, 24, 72),
        accent: (136, 98, 196),
    },
    Palette {
        name: "white",
        base: (96.0, 96.0, 102.0),
        span: (154.0, 154.0, 150.0),
        hi: (15.0, 15.0, 15.0),
        field_dim: (48, 48, 54),
        accent: (148, 148, 158),
    },
];

impl Palette {
    #[inline]
    fn body_rgb(self, lum: f32, spec: f32) -> (u8, u8, u8) {
        let l2 = lum * lum;
        let r = (self.base.0 + lum * self.span.0 + spec * self.hi.0).clamp(0.0, 255.0) as u8;
        let g = (self.base.1 + l2 * self.span.1 + spec * self.hi.1).clamp(0.0, 255.0) as u8;
        let b = (self.base.2 + l2 * self.span.2 + spec * self.hi.2).clamp(0.0, 255.0) as u8;
        (r, g, b)
    }

    #[inline]
    fn bark_rgb(self, alpha: f32) -> (u8, u8, u8) {
        let a = alpha.clamp(0.0, 1.0);
        let (r, g, b) = self.body_rgb(0.45 + a * 0.55, a * 0.55);
        (r, g, b)
    }
}

#[derive(Clone, Copy)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    #[inline]
    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline]
    fn normalize(self) -> Self {
        let l = self.len().max(1e-6);
        Self::new(self.x / l, self.y / l, self.z / l)
    }

    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    #[inline]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    fn rot_y(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x * c + self.z * s, self.y, -self.x * s + self.z * c)
    }

    #[inline]
    fn rot_x(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x, self.y * c - self.z * s, self.y * s + self.z * c)
    }

    #[inline]
    fn rot_z(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c, self.z)
    }
}

#[derive(Clone, Copy)]
struct BarkState {
    amount: f32,     // 0..1 jaw open / bark impulse
    hop: f32,        // tiny upward hop during bark
    text_alpha: f32, // 0..1 for floating "WOOF!" / "ARF!"
    text_index: u8,  // alternates WOOF! / ARF!
}

/// Cute double-bark rhythm: two quick energetic woofs every ~2.6s.
fn bark_state(anim_t: f32) -> BarkState {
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
enum Material {
    Body,
    Nose,
    Eye,
    Tongue,
}

#[inline]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[inline]
fn sd_sphere(p: Vec3, c: Vec3, r: f32) -> f32 {
    p.sub(c).len() - r
}

#[inline]
fn sd_ellipsoid(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    let q = p.sub(c);
    let k0 = Vec3::new(q.x / r.x, q.y / r.y, q.z / r.z).len();
    let k1 = Vec3::new(q.x / (r.x * r.x), q.y / (r.y * r.y), q.z / (r.z * r.z)).len();
    k0 * (k0 - 1.0) / k1.max(1e-6)
}

#[inline]
fn sd_capsule(p: Vec3, a: Vec3, b: Vec3, r: f32) -> f32 {
    let pa = p.sub(a);
    let ba = b.sub(a);
    let h = (pa.dot(ba) / ba.dot(ba).max(1e-6)).clamp(0.0, 1.0);
    pa.sub(ba.mul(h)).len() - r
}

#[inline]
fn sd_round_cone(p: Vec3, a: Vec3, b: Vec3, r1: f32, r2: f32) -> f32 {
    let ba = b.sub(a);
    let l2 = ba.dot(ba);
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;

    let pa = p.sub(a);
    let y = pa.dot(ba);
    let z = y - l2;
    let x2_vec = pa.mul(l2).sub(ba.mul(y));
    let x2 = x2_vec.dot(x2_vec);
    let y2 = y * y * l2;
    let z2 = z * z * l2;

    let k = rr.signum() * rr * rr * x2;
    if z.signum() * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - r2;
    }
    if y.signum() * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - r1;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
}

/// Signed distance function for our chonky mini dachshund!
/// Local coordinates: +X = forward (snout), +Y = up, +Z = right.
fn map_dog(mut p: Vec3, anim_t: f32, bark: BarkState) -> (f32, Material) {
    let bob = (anim_t * 4.2).sin() * 0.025 + bark.hop;
    p.y -= bob;

    // CHONKY mini dachshund loaf torso
    let mut d = sd_capsule(
        p,
        Vec3::new(-0.74, 0.02, 0.0),
        Vec3::new(0.50, 0.04, 0.0),
        0.33,
    );
    let chest = sd_ellipsoid(p, Vec3::new(0.38, -0.04, 0.0), Vec3::new(0.37, 0.35, 0.33));
    let belly = sd_ellipsoid(p, Vec3::new(-0.14, -0.06, 0.0), Vec3::new(0.42, 0.34, 0.34));
    let rump = sd_sphere(p, Vec3::new(-0.74, 0.02, 0.0), 0.325);
    d = smin(d, chest, 0.14);
    d = smin(d, belly, 0.14);
    d = smin(d, rump, 0.14);

    // Cute thick short neck
    let neck = sd_capsule(
        p,
        Vec3::new(0.44, 0.08, 0.0),
        Vec3::new(0.66, 0.39, 0.0),
        0.24,
    );
    d = smin(d, neck, 0.14);

    // Head pivots slightly upward when barking
    let head_pivot = Vec3::new(0.68, 0.42, 0.0);
    let ph = p.sub(head_pivot).rot_z(bark.amount * 0.16).add(head_pivot);
    let ph_mir = Vec3::new(ph.x, ph.y, ph.z.abs());

    // Rounder, bigger puppy-like head + chubby cheeks
    let head = sd_ellipsoid(ph, Vec3::new(0.75, 0.49, 0.0), Vec3::new(0.30, 0.29, 0.28));
    let cheeks = sd_ellipsoid(
        ph_mir,
        Vec3::new(0.84, 0.42, 0.14),
        Vec3::new(0.14, 0.11, 0.12),
    );
    d = smin(d, head, 0.12);
    d = smin(d, cheeks, 0.08);

    // Shorter, cuter upper snout
    let snout_top = sd_round_cone(
        ph,
        Vec3::new(0.86, 0.47, 0.0),
        Vec3::new(1.22, 0.44 + bark.amount * 0.06, 0.0),
        0.155,
        0.110,
    );
    d = smin(d, snout_top, 0.08);

    // Animated barking lower jaw
    let jaw_drop = bark.amount * 0.20;
    let jaw = sd_round_cone(
        ph,
        Vec3::new(0.86, 0.39, 0.0),
        Vec3::new(1.14, 0.36 - jaw_drop, 0.0),
        0.105,
        0.072,
    );
    d = smin(d, jaw, 0.055);

    // Cute BIG plush floppy ears (bounce & flare out during bark!)
    let ear_sway = (anim_t * 4.2 - 0.5).sin() * 0.02;
    let ear_flare = bark.amount * 0.09;
    let ear_lift = bark.amount * 0.07;
    let ear_a = sd_round_cone(
        ph_mir,
        Vec3::new(0.67, 0.62, 0.22),
        Vec3::new(0.56 + ear_sway, 0.12 + ear_lift, 0.35 + ear_flare),
        0.125,
        0.108,
    );
    let ear_b = sd_ellipsoid(
        ph_mir,
        Vec3::new(0.64 + ear_sway, 0.34 + ear_lift * 0.5, 0.32 + ear_flare * 0.7),
        Vec3::new(0.14, 0.24, 0.085),
    );
    let ear = smin(ear_a, ear_b, 0.08);
    d = smin(d, ear, 0.065);

    // Cute little stumpy chonky legs + paws (mirror Z)
    let pl = Vec3::new(p.x, p.y, p.z.abs());
    let front_leg = sd_capsule(
        pl,
        Vec3::new(0.43, -0.18, 0.20),
        Vec3::new(0.45, -0.49, 0.20),
        0.115,
    );
    let front_paw = sd_capsule(
        pl,
        Vec3::new(0.45, -0.49, 0.20),
        Vec3::new(0.58, -0.51, 0.20),
        0.088,
    );
    let back_leg = sd_capsule(
        pl,
        Vec3::new(-0.67, -0.16, 0.205),
        Vec3::new(-0.70, -0.49, 0.205),
        0.122,
    );
    let back_paw = sd_capsule(
        pl,
        Vec3::new(-0.70, -0.49, 0.205),
        Vec3::new(-0.56, -0.51, 0.205),
        0.090,
    );
    d = smin(d, front_leg, 0.09);
    d = smin(d, front_paw, 0.055);
    d = smin(d, back_leg, 0.095);
    d = smin(d, back_paw, 0.055);

    // Short wagging tail (wags faster when barking!)
    let wag_amp = 0.18 + bark.amount * 0.14;
    let wag = (anim_t * (8.5 + bark.amount * 4.0)).sin() * wag_amp;
    let tail = sd_round_cone(
        p,
        Vec3::new(-0.90, 0.14, 0.0),
        Vec3::new(-1.20, 0.50, wag),
        0.082,
        0.048,
    );
    d = smin(d, tail, 0.08);

    let mut mat = Material::Body;

    // Tiny pink tongue peeking out when barking
    if bark.amount > 0.18 {
        let tongue = sd_ellipsoid(
            ph,
            Vec3::new(1.06, 0.36 - jaw_drop * 0.45, 0.0),
            Vec3::new(0.11, 0.045, 0.065),
        );
        if tongue < d {
            d = tongue;
            mat = Material::Tongue;
        }
    }

    // Round cute button nose
    let nose = sd_sphere(ph, Vec3::new(1.26, 0.465 + bark.amount * 0.07, 0.0), 0.074);
    if nose < d {
        d = nose;
        mat = Material::Nose;
    }

    // Cute shiny black puppy eyes (mirrored)
    let eyes = sd_sphere(ph_mir, Vec3::new(0.94, 0.555, 0.175), 0.052);
    if eyes < d {
        d = eyes;
        mat = Material::Eye;
    }

    (d, mat)
}

#[inline]
fn calc_normal(p: Vec3, anim_t: f32, bark: BarkState) -> Vec3 {
    let e = 0.008;
    let dx = map_dog(Vec3::new(p.x + e, p.y, p.z), anim_t, bark).0
        - map_dog(Vec3::new(p.x - e, p.y, p.z), anim_t, bark).0;
    let dy = map_dog(Vec3::new(p.x, p.y + e, p.z), anim_t, bark).0
        - map_dog(Vec3::new(p.x, p.y - e, p.z), anim_t, bark).0;
    let dz = map_dog(Vec3::new(p.x, p.y, p.z + e), anim_t, bark).0
        - map_dog(Vec3::new(p.x, p.y, p.z - e), anim_t, bark).0;
    Vec3::new(dx, dy, dz).normalize()
}

/// Project a 3D point in dog-local space to terminal cell coordinates.
fn project_point(p_local: Vec3, yaw: f32, area: Rect) -> Option<(u16, u16)> {
    let ro = Vec3::new(0.0, CAM_TARGET_Y, CAM_DIST)
        .rot_x(CAM_PITCH)
        .rot_y(yaw);
    let rel = p_local.sub(ro).rot_y(-yaw).rot_x(-CAM_PITCH);
    if rel.z >= -0.2 {
        return None;
    }
    let u = rel.x * CAM_FOV / (-rel.z);
    let v = rel.y * CAM_FOV / (-rel.z);

    let w = area.width as f32;
    let h = area.height as f32;
    let scale = framing_scale(w / CELL_ASPECT, h);
    let col = w * 0.5 + u * (scale * 0.5 * CELL_ASPECT);
    let row = h * 0.5 - v * (scale * 0.5);

    if col < 0.0 || row < 0.0 || col >= w || row >= h {
        return None;
    }
    Some((area.x + col as u16, area.y + row as u16))
}

struct Sample {
    lum: f32,
    r: u8,
    g: u8,
    b: u8,
    bold: bool,
    mat: Material,
    pos: Vec3,
}

#[inline]
fn shade_ray(
    u: f32,
    v: f32,
    yaw: f32,
    anim_t: f32,
    bark: BarkState,
    palette: Palette,
) -> Option<Sample> {
    let key_light = Vec3::new(0.55, 0.72, 0.42).normalize();
    let fill_light = Vec3::new(-0.65, 0.15, -0.35).normalize();

    let ro = Vec3::new(0.0, CAM_TARGET_Y, CAM_DIST)
        .rot_x(CAM_PITCH)
        .rot_y(yaw);
    let rd = Vec3::new(u, v, -CAM_FOV)
        .normalize()
        .rot_x(CAM_PITCH)
        .rot_y(yaw);

    // Bounding sphere quick-reject
    let b = ro.dot(rd);
    let c = ro.dot(ro) - 2.65 * 2.65;
    if b * b - c < 0.0 {
        return None;
    }

    let mut t = 0.8_f32;
    let mut hit: Option<(Vec3, Material)> = None;
    for _ in 0..40 {
        let p = ro.add(rd.mul(t));
        let (d, mat) = map_dog(p, anim_t, bark);
        if d < 0.011 {
            hit = Some((p, mat));
            break;
        }
        t += d;
        if t > 8.0 {
            break;
        }
    }

    let (p, mat) = hit?;
    let n = calc_normal(p, anim_t, bark);
    let nv = n.rot_y(-yaw).rot_x(-CAM_PITCH);
    let view_dir = Vec3::new(0.0, 0.0, 1.0);

    let diff = nv.dot(key_light).max(0.0);
    let fill = nv.dot(fill_light).max(0.0) * 0.25;
    let rim = (1.0 - nv.dot(view_dir).max(0.0)).powf(2.5) * 0.36;
    let half_vec = key_light.add(view_dir).normalize();
    let spec = nv.dot(half_vec).max(0.0).powf(20.0) * 0.55;

    let lum = (0.20 + diff * 0.70 + fill + rim + spec).clamp(0.0, 1.0);

    let (r, g, b, bold) = match mat {
        Material::Body => {
            let (r, g, b) = palette.body_rgb(lum, spec);
            (r, g, b, lum > 0.78)
        }
        Material::Nose => {
            let shine = (spec * 140.0).clamp(0.0, 120.0) as u8;
            (22 + shine / 2, 18 + shine / 2, 22 + shine / 2, spec > 0.45)
        }
        Material::Eye => {
            // Solid deep black puppy eyes
            (6, 6, 8, false)
        }
        Material::Tongue => (255, 130, 155, lum > 0.65),
    };

    Some(Sample {
        lum,
        r,
        g,
        b,
        bold,
        mat,
        pos: p,
    })
}

struct DogWidget {
    yaw: f32,
    anim_t: f32,
    paused: bool,
    mode: RenderMode,
    palette: Palette,
}

impl DogWidget {
    fn render_braille(&self, area: Rect, buf: &mut Buffer, bark: BarkState) {
        let sub_w = area.width as usize * 2;
        let sub_h = area.height as usize * 4;
        let w = sub_w as f32;
        let h = sub_h as f32;
        let scale = framing_scale(w, h);

        for row in 0..area.height {
            for col in 0..area.width {
                let mut mask: u32 = 0;
                let mut r_sum: u32 = 0;
                let mut g_sum: u32 = 0;
                let mut b_sum: u32 = 0;
                let mut hit_count: u32 = 0;
                let mut any_bold = false;
                let mut eye_hits: u32 = 0;
                let mut total_hits: u32 = 0;

                for sy in 0..4usize {
                    let py = row as usize * 4 + sy;
                    let v = (h * 0.5 - (py as f32 + 0.5)) / (scale * 0.5);
                    for sx in 0..2usize {
                        let px = col as usize * 2 + sx;
                        let u = ((px as f32 + 0.5) - w * 0.5) / (scale * 0.5);

                        if let Some(s) = shade_ray(u, v, self.yaw, self.anim_t, bark, self.palette)
                        {
                            total_hits += 1;
                            if s.mat == Material::Eye {
                                // Leave eye dots unlit so they read as crisp black eyes
                                eye_hits += 1;
                                continue;
                            }
                            let threshold = BAYER_4X4[py & 3][px & 3];
                            let dot_lum = (s.lum * 0.92 + 0.16).clamp(0.0, 1.0);
                            if dot_lum > threshold {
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

                // If the cell is mostly black eye, explicitly clear it dark
                if eye_hits > 0 && eye_hits * 2 >= total_hits {
                    let cell = &mut buf[(area.x + col, area.y + row)];
                    cell.set_char('⣿')
                        .set_style(Style::default().fg(Color::Rgb(8, 8, 10)));
                } else if mask != 0 && hit_count > 0 {
                    let ch = char::from_u32(0x2800 + mask).unwrap_or(' ');
                    let fg = Color::Rgb(
                        (r_sum / hit_count) as u8,
                        (g_sum / hit_count) as u8,
                        (b_sum / hit_count) as u8,
                    );
                    let mut style = Style::default().fg(fg);
                    if any_bold {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                    buf[(area.x + col, area.y + row)].set_char(ch).set_style(style);
                }
            }
        }
    }

    fn render_signal_field(&self, area: Rect, buf: &mut Buffer, bark: BarkState) {
        let w = area.width as f32;
        let h = area.height as f32;
        let scale = framing_scale(w / CELL_ASPECT, h);
        let dim = self.palette.field_dim;

        for row in 0..area.height {
            let v = (h * 0.5 - (row as f32 + 0.5)) / (scale * 0.5);
            for col in 0..area.width {
                let u = ((col as f32 + 0.5) - w * 0.5) / (scale * 0.5 * CELL_ASPECT);

                if let Some(s) = shade_ray(u, v, self.yaw, self.anim_t, bark, self.palette) {
                    if s.mat == Material::Eye {
                        buf[(area.x + col, area.y + row)]
                            .set_char('●')
                            .set_style(Style::default().fg(Color::Rgb(6, 6, 8)));
                        continue;
                    }

                    // Traveling signal wave across the 3D dog surface
                    let wave = ((s.pos.x * 2.8 - self.anim_t * 4.2).sin() * 0.5 + 0.5) * 0.28;
                    let intensity = (s.lum * 0.85 + wave + bark.amount * 0.14).clamp(0.0, 1.0);
                    let idx = ((intensity * (SIGNAL_DOTS.len() - 1) as f32).round() as usize)
                        .clamp(1, SIGNAL_DOTS.len() - 1);
                    let ch = SIGNAL_DOTS[idx];

                    let (r, g, b) = if s.mat == Material::Tongue {
                        (s.r, s.g, s.b)
                    } else if s.mat == Material::Nose {
                        (s.r, s.g, s.b)
                    } else {
                        self.palette.body_rgb(intensity, wave * 0.9)
                    };
                    let mut style = Style::default().fg(Color::Rgb(r, g, b));
                    if intensity > 0.76 {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                    buf[(area.x + col, area.y + row)].set_char(ch).set_style(style);
                } else {
                    // Subtle ambient field-signal ripple behind the dog
                    let dist = (u * u * 0.75 + v * v).sqrt();
                    let ripple = (dist * 5.2 - self.anim_t * 2.6).sin();
                    let bark_ring = if bark.amount > 0.05 {
                        ((dist - (1.0 - bark.amount) * 1.8) * 12.0).cos() * bark.amount
                    } else {
                        0.0
                    };
                    if ripple > 0.62 || bark_ring > 0.78 {
                        let boost = if bark_ring > 0.78 { 1.85 } else { 1.0 };
                        let fg = Color::Rgb(
                            (dim.0 as f32 * boost).min(255.0) as u8,
                            (dim.1 as f32 * boost).min(255.0) as u8,
                            (dim.2 as f32 * boost).min(255.0) as u8,
                        );
                        let ch = if bark_ring > 0.78 { '•' } else { '·' };
                        buf[(area.x + col, area.y + row)]
                            .set_char(ch)
                            .set_style(Style::default().fg(fg));
                    }
                }
            }
        }
    }

    fn render_half_blocks(&self, area: Rect, buf: &mut Buffer, bark: BarkState) {
        let w = area.width as f32;
        let h = area.height as f32 * 2.0;
        let scale = framing_scale(w, h);

        for row in 0..area.height {
            let py_top = row as f32 * 2.0;
            let py_bot = py_top + 1.0;
            let v_top = (h * 0.5 - (py_top + 0.5)) / (scale * 0.5);
            let v_bot = (h * 0.5 - (py_bot + 0.5)) / (scale * 0.5);

            for col in 0..area.width {
                let u = ((col as f32 + 0.5) - w * 0.5) / (scale * 0.5);
                let top = shade_ray(u, v_top, self.yaw, self.anim_t, bark, self.palette);
                let bot = shade_ray(u, v_bot, self.yaw, self.anim_t, bark, self.palette);

                let cell = &mut buf[(area.x + col, area.y + row)];
                match (top, bot) {
                    (Some(t), Some(b)) => {
                        cell.set_char('▀').set_style(
                            Style::default()
                                .fg(Color::Rgb(t.r, t.g, t.b))
                                .bg(Color::Rgb(b.r, b.g, b.b)),
                        );
                    }
                    (Some(t), None) => {
                        cell.set_char('▀')
                            .set_style(Style::default().fg(Color::Rgb(t.r, t.g, t.b)));
                    }
                    (None, Some(b)) => {
                        cell.set_char('▄')
                            .set_style(Style::default().fg(Color::Rgb(b.r, b.g, b.b)));
                    }
                    (None, None) => {}
                }
            }
        }
    }

    fn render_ascii(&self, area: Rect, buf: &mut Buffer, bark: BarkState) {
        let w = area.width as f32;
        let h = area.height as f32;
        let scale = framing_scale(w / CELL_ASPECT, h);

        for row in 0..area.height {
            let v = (h * 0.5 - (row as f32 + 0.5)) / (scale * 0.5);
            for col in 0..area.width {
                let u = ((col as f32 + 0.5) - w * 0.5) / (scale * 0.5 * CELL_ASPECT);
                if let Some(s) = shade_ray(u, v, self.yaw, self.anim_t, bark, self.palette) {
                    if s.mat == Material::Eye {
                        buf[(area.x + col, area.y + row)]
                            .set_char('@')
                            .set_style(Style::default().fg(Color::Rgb(6, 6, 8)));
                        continue;
                    }
                    let idx = ((s.lum * (ASCII_RAMP.len() - 1) as f32).round() as usize)
                        .clamp(1, ASCII_RAMP.len() - 1);
                    let ch = ASCII_RAMP[idx] as char;
                    let mut style = Style::default().fg(Color::Rgb(s.r, s.g, s.b));
                    if s.bold {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                    buf[(area.x + col, area.y + row)].set_char(ch).set_style(style);
                }
            }
        }
    }

    /// Render a crisp, head-proportioned "woof!" / "arf!" pop near the snout.
    fn render_bark_bubble(&self, area: Rect, buf: &mut Buffer, bark: BarkState) {
        if bark.text_alpha <= 0.08 || area.width < 16 || area.height < 8 {
            return;
        }
        let anchor = Vec3::new(1.58, 0.72 + bark.hop + (1.0 - bark.text_alpha) * 0.14, 0.0);
        let Some((ax, ay)) = project_point(anchor, self.yaw, area) else {
            return;
        };

        let word = if bark.text_index == 0 {
            "woof!"
        } else {
            "arf!"
        };
        let (r, g, b) = self.palette.bark_rgb(bark.text_alpha);
        let mut style = Style::default().fg(Color::Rgb(r, g, b));
        if bark.text_alpha > 0.45 {
            style = style.add_modifier(Modifier::BOLD);
        }

        // Always keep it compact (1 row tall, smaller than the dog's head)
        let len = word.len() as u16;
        let max_x = area.x + area.width.saturating_sub(len + 1);
        let start_x = ax.saturating_sub(len / 2).clamp(area.x, max_x);
        let y = ay.clamp(area.y, area.y + area.height.saturating_sub(2));
        for (i, ch) in word.chars().enumerate() {
            buf[(start_x + i as u16, y)].set_char(ch).set_style(style);
        }
    }
}

impl Widget for DogWidget {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width < 4 || area.height < 4 {
            return;
        }

        let bark = bark_state(self.anim_t);

        match self.mode {
            RenderMode::Braille => self.render_braille(area, buf, bark),
            RenderMode::SignalField => self.render_signal_field(area, buf, bark),
            RenderMode::HalfBlock => self.render_half_blocks(area, buf, bark),
            RenderMode::Ascii => self.render_ascii(area, buf, bark),
        }

        self.render_bark_bubble(area, buf, bark);

        // Tiny subtle status line only when there's comfortable room
        if area.height >= 12 && area.width >= 42 {
            let hint = if self.paused {
                format!(
                    " paused · {} · {} · space · d · q ",
                    self.mode.label(),
                    self.palette.name
                )
            } else {
                format!(
                    " ←/→ speed · ↑/↓ {} · d {} · space · q ",
                    self.palette.name,
                    self.mode.label()
                )
            };
            let text_len = hint.chars().count() as u16;
            if text_len <= area.width {
                let x = area.x + (area.width - text_len) / 2;
                let y = area.y + area.height - 1;
                let a = self.palette.accent;
                let style = Style::default().fg(Color::Rgb(a.0, a.1, a.2));
                for (i, ch) in hint.chars().enumerate() {
                    buf[(x + i as u16, y)].set_char(ch).set_style(style);
                }
            }
        }
    }
}

fn run_app(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> io::Result<()> {
    let mut yaw = 0.55_f32;
    let mut anim_t = 0.0_f32;
    let mut speed = 1.0_f32;
    let mut paused = false;
    let mut mode = RenderMode::Braille;
    let mut palette_idx: usize = 0;
    let mut last = Instant::now();
    let frame_time = Duration::from_millis(33); // ~30 fps

    loop {
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        last = now;

        if !paused {
            yaw += dt * speed;
            anim_t += dt;
        }

        terminal.draw(|f| {
            f.render_widget(
                DogWidget {
                    yaw,
                    anim_t,
                    paused,
                    mode,
                    palette: PALETTES[palette_idx],
                },
                f.area(),
            );
        })?;

        let timeout = frame_time.saturating_sub(now.elapsed());
        if event::poll(timeout)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    match key.code {
                        KeyCode::Char('q') | KeyCode::Esc => break,
                        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            break
                        }
                        KeyCode::Char(' ') => paused = !paused,
                        KeyCode::Char('d') | KeyCode::Char('m') => mode = mode.next(),
                        KeyCode::Left => speed = (speed - 0.35).max(-3.5),
                        KeyCode::Right => speed = (speed + 0.35).min(3.5),
                        KeyCode::Up => {
                            palette_idx = (palette_idx + 1) % PALETTES.len();
                        }
                        KeyCode::Down => {
                            palette_idx = (palette_idx + PALETTES.len() - 1) % PALETTES.len();
                        }
                        KeyCode::Char('r') => {
                            yaw = 0.55;
                            speed = 1.0;
                            paused = false;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    Ok(())
}

fn main() -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        prev_hook(info);
    }));

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let res = run_app(&mut terminal);

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();

    res
}
