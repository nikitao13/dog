use std::cell::Cell;
use std::fmt::Write as FmtWrite;
use std::io::{self, Write};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, BeginSynchronizedUpdate, EndSynchronizedUpdate,
    EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::{execute, queue};
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Terminal;

const ASCII_RAMP: &[u8] = b" .:-=+*#%@";
const SIGNAL_DOTS: &[char] = &[' ', '·', '•', '●', '◉'];
const CELL_ASPECT: f32 = 2.0; // typical terminal cell height / width ratio
const CAM_PITCH: f32 = -0.18;
const CAM_DIST: f32 = 3.25;
const CAM_FOV: f32 = 2.05;
const CAM_TARGET_Y: f32 = 0.08;
const TARGET_FRAME_TIME: Duration = Duration::from_nanos(16_666_667); // ~60 fps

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
    // When true, shade the dog body with the multi-stop rainbow gradient
    rainbow: bool,
}

const PALETTES: &[Palette] = &[
    Palette {
        name: "red",
        base: (108.0, 12.0, 22.0),
        span: (147.0, 76.0, 72.0),
        hi: (0.0, 45.0, 40.0),
        field_dim: (68, 22, 26),
        accent: (155, 58, 66),
        rainbow: false,
    },
    Palette {
        name: "cyan",
        base: (12.0, 88.0, 120.0),
        span: (68.0, 162.0, 135.0),
        hi: (50.0, 20.0, 15.0),
        field_dim: (18, 52, 68),
        accent: (70, 165, 195),
        rainbow: false,
    },
    Palette {
        name: "green",
        base: (14.0, 96.0, 44.0),
        span: (72.0, 159.0, 98.0),
        hi: (45.0, 15.0, 30.0),
        field_dim: (20, 62, 34),
        accent: (70, 175, 102),
        rainbow: false,
    },
    Palette {
        name: "amber",
        base: (118.0, 58.0, 8.0),
        span: (137.0, 146.0, 64.0),
        hi: (0.0, 35.0, 55.0),
        field_dim: (68, 42, 16),
        accent: (185, 122, 42),
        rainbow: false,
    },
    Palette {
        name: "pink",
        base: (118.0, 20.0, 76.0),
        span: (137.0, 108.0, 132.0),
        hi: (0.0, 48.0, 38.0),
        field_dim: (66, 22, 48),
        accent: (188, 82, 140),
        rainbow: false,
    },
    Palette {
        name: "violet",
        base: (66.0, 26.0, 126.0),
        span: (124.0, 108.0, 129.0),
        hi: (42.0, 42.0, 0.0),
        field_dim: (42, 24, 72),
        accent: (136, 98, 196),
        rainbow: false,
    },
    Palette {
        name: "white",
        base: (96.0, 96.0, 102.0),
        span: (154.0, 154.0, 150.0),
        hi: (15.0, 15.0, 15.0),
        field_dim: (48, 48, 54),
        accent: (148, 148, 158),
        rainbow: false,
    },
    Palette {
        name: "rainbow",
        base: (96.0, 96.0, 102.0),
        span: (154.0, 154.0, 150.0),
        hi: (15.0, 15.0, 15.0),
        field_dim: (42, 48, 68),
        accent: (66, 133, 244),
        rainbow: true,
    },
];

/// Seamless 5-color rainbow loop matching the Antigravity CLI logo palette
/// (Blue -> Cyan -> Green -> Yellow -> Red -> Blue).
#[inline(always)]
fn rainbow_rgb(t: f32, lum: f32, spec: f32) -> (u8, u8, u8) {
    const STOPS: [(f32, f32, f32); 6] = [
        (66.0, 133.0, 244.0),  // blue
        (36.0, 193.0, 224.0),  // cyan
        (52.0, 168.0, 83.0),   // green
        (251.0, 188.0, 4.0),   // yellow
        (234.0, 67.0, 53.0),   // red
        (66.0, 133.0, 244.0),  // blue (wrap)
    ];
    let p = t.rem_euclid(1.0) * 5.0;
    let idx = (p as usize).min(4);
    let f = p - idx as f32;
    let a = STOPS[idx];
    let b = STOPS[idx + 1];
    let shade = 0.28 + lum * 0.82;
    let lift = spec * 65.0;
    let r = ((a.0 + (b.0 - a.0) * f) * shade + lift).clamp(0.0, 255.0) as u8;
    let g = ((a.1 + (b.1 - a.1) * f) * shade + lift).clamp(0.0, 255.0) as u8;
    let bl = ((a.2 + (b.2 - a.2) * f) * shade + lift).clamp(0.0, 255.0) as u8;
    (r, g, bl)
}

impl Palette {
    #[inline(always)]
    fn body_rgb(self, lum: f32, spec: f32) -> (u8, u8, u8) {
        let l2 = lum * lum;
        let r = (self.base.0 + lum * self.span.0 + spec * self.hi.0).clamp(0.0, 255.0) as u8;
        let g = (self.base.1 + l2 * self.span.1 + spec * self.hi.1).clamp(0.0, 255.0) as u8;
        let b = (self.base.2 + l2 * self.span.2 + spec * self.hi.2).clamp(0.0, 255.0) as u8;
        (r, g, b)
    }

    #[inline(always)]
    fn surface_rgb(self, pos: Vec3, anim_t: f32, lum: f32, spec: f32) -> (u8, u8, u8) {
        if self.rainbow {
            let t = pos.x * 0.42 + pos.y * 0.18 + anim_t * 0.08;
            rainbow_rgb(t, lum, spec)
        } else {
            self.body_rgb(lum, spec)
        }
    }

    #[inline]
    fn bark_rgb(self, alpha: f32) -> (u8, u8, u8) {
        let a = alpha.clamp(0.0, 1.0);
        if self.rainbow {
            rainbow_rgb(a * 0.4, 0.55 + a * 0.45, a * 0.55)
        } else {
            self.body_rgb(0.45 + a * 0.55, a * 0.55)
        }
    }
}

/// Subtle RGB quantization (step of 8, max error <= 4/255 ≈ 1.5%) so adjacent
/// cells along a scanline share identical `Color::Rgb` values, letting Ratatui
/// skip redundant 19-byte truecolor ANSI escape sequences and unchanged cells.
#[inline(always)]
fn quantize_rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(
        r.saturating_add(4) & !7,
        g.saturating_add(4) & !7,
        b.saturating_add(4) & !7,
    )
}

#[derive(Clone, Copy)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    #[inline(always)]
    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline(always)]
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline(always)]
    fn len_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline(always)]
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline(always)]
    fn normalize(self) -> Self {
        let inv_l = 1.0 / self.len().max(1e-6);
        Self::new(self.x * inv_l, self.y * inv_l, self.z * inv_l)
    }

    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    #[inline(always)]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    #[inline(always)]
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

#[inline(always)]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[inline(always)]
fn sd_sphere(p: Vec3, c: Vec3, r: f32) -> f32 {
    p.sub(c).len() - r
}

#[inline(always)]
fn pow20(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    let x16 = x8 * x8;
    x16 * x4
}

#[inline(always)]
fn pow2_5(x: f32) -> f32 {
    x * x * x.sqrt()
}

/// Precomputed ellipsoid with reciprocals so inner-loop evaluation uses only multiplies.
#[derive(Clone, Copy)]
struct PreEllipsoid {
    c: Vec3,
    inv_r: Vec3,
    inv_r2: Vec3,
}

impl PreEllipsoid {
    #[inline]
    fn new(c: Vec3, r: Vec3) -> Self {
        let inv_r = Vec3::new(1.0 / r.x, 1.0 / r.y, 1.0 / r.z);
        let inv_r2 = Vec3::new(inv_r.x * inv_r.x, inv_r.y * inv_r.y, inv_r.z * inv_r.z);
        Self { c, inv_r, inv_r2 }
    }

    #[inline(always)]
    fn sd(&self, p: Vec3) -> f32 {
        let q = p.sub(self.c);
        let k0 = Vec3::new(
            q.x * self.inv_r.x,
            q.y * self.inv_r.y,
            q.z * self.inv_r.z,
        )
        .len();
        let k1 = Vec3::new(
            q.x * self.inv_r2.x,
            q.y * self.inv_r2.y,
            q.z * self.inv_r2.z,
        )
        .len();
        k0 * (k0 - 1.0) / k1.max(1e-6)
    }
}

/// Precomputed capsule with segment vector and inverse squared length.
#[derive(Clone, Copy)]
struct PreCapsule {
    a: Vec3,
    ba: Vec3,
    inv_l2: f32,
    r: f32,
}

impl PreCapsule {
    #[inline]
    fn new(a: Vec3, b: Vec3, r: f32) -> Self {
        let ba = b.sub(a);
        let inv_l2 = 1.0 / ba.dot(ba).max(1e-6);
        Self { a, ba, inv_l2, r }
    }

    #[inline(always)]
    fn sd(&self, p: Vec3) -> f32 {
        let pa = p.sub(self.a);
        let h = (pa.dot(self.ba) * self.inv_l2).clamp(0.0, 1.0);
        pa.sub(self.ba.mul(h)).len() - self.r
    }
}

/// Precomputed round cone eliminating all frame-constant divisions and vector setup.
#[derive(Clone, Copy)]
struct PreCone {
    a: Vec3,
    ba: Vec3,
    l2: f32,
    il2: f32,
    rr: f32,
    a2: f32,
    k_coef: f32,
    a2_il2: f32,
    r1: f32,
    r2: f32,
}

impl PreCone {
    #[inline]
    fn new(a: Vec3, b: Vec3, r1: f32, r2: f32) -> Self {
        let ba = b.sub(a);
        let l2 = ba.dot(ba);
        let rr = r1 - r2;
        let a2 = l2 - rr * rr;
        let il2 = 1.0 / l2;
        let k_coef = rr.signum() * rr * rr;
        let a2_il2 = a2 * il2;
        Self {
            a,
            ba,
            l2,
            il2,
            rr,
            a2,
            k_coef,
            a2_il2,
            r1,
            r2,
        }
    }

    #[inline(always)]
    fn sd(&self, p: Vec3) -> f32 {
        let pa = p.sub(self.a);
        let y = pa.dot(self.ba);
        let z = y - self.l2;
        let x2_vec = pa.mul(self.l2).sub(self.ba.mul(y));
        let x2 = x2_vec.dot(x2_vec);
        let y2 = y * y * self.l2;
        let z2 = z * z * self.l2;

        let k = self.k_coef * x2;
        if z.signum() * self.a2 * z2 > k {
            return (x2 + z2).sqrt() * self.il2 - self.r2;
        }
        if y.signum() * self.a2 * y2 < k {
            return (x2 + y2).sqrt() * self.il2 - self.r1;
        }
        ((x2 * self.a2_il2).sqrt() + y * self.rr) * self.il2 - self.r1
    }
}

/// All frame-constant camera, lighting, bounding-volume, and SDF primitive data
/// precomputed once per frame so inner raymarching loops perform zero trig and
/// minimal divisions.
#[derive(Clone, Copy)]
struct PreparedFrame {
    // Camera basis in dog-local space
    ro: Vec3,
    cam_right: Vec3,
    cam_up: Vec3,
    cam_fwd: Vec3,      // unit forward vector (camera -Z in local space)
    cam_fwd_fov: Vec3,  // cam_fwd * CAM_FOV

    // Lighting vectors transformed into dog-local space (eliminates per-hit normal rotation)
    key_light: Vec3,
    fill_light: Vec3,
    view_dir: Vec3,
    half_vec: Vec3,

    // Tight local-space AABB for ray-box clipping & 2D screen-space projection
    aabb_min: Vec3,
    aabb_max: Vec3,
    // Slightly padded AABB for conservative cell-level cone marching
    cone_aabb_min: Vec3,
    cone_aabb_max: Vec3,

    // Animation / pose constants
    bob: f32,
    bark: BarkState,
    anim_t: f32,
    head_sin: f32,
    head_cos: f32,
    has_tongue: bool,

    // Precomputed SDF primitives
    torso: PreCapsule,
    chest: PreEllipsoid,
    belly: PreEllipsoid,
    neck: PreCapsule,
    head: PreEllipsoid,
    cheeks: PreEllipsoid,
    snout_top: PreCone,
    jaw: PreCone,
    ear_a: PreCone,
    ear_b: PreEllipsoid,
    front_leg: PreCapsule,
    front_paw: PreCapsule,
    back_leg: PreCapsule,
    back_paw: PreCapsule,
    tail: PreCone,
    tail_bound_c: Vec3,
    tongue: PreEllipsoid,
    nose_c: Vec3,

    palette: Palette,
}

impl PreparedFrame {
    fn new(yaw: f32, anim_t: f32, palette: Palette) -> Self {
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

        let jaw_drop = bark.amount * 0.20;
        let ear_sway = (anim_t * 4.2 - 0.5).sin() * 0.02;
        let ear_flare = bark.amount * 0.09;
        let ear_lift = bark.amount * 0.07;

        let wag_amp = 0.18 + bark.amount * 0.14;
        let wag = (anim_t * (8.5 + bark.amount * 4.0)).sin() * wag_amp;

        let aabb_min = Vec3::new(-1.30, -0.63 + bob, -0.58);
        let aabb_max = Vec3::new(1.42, 0.90 + bob, 0.58);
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
            torso: PreCapsule::new(
                Vec3::new(-0.74, 0.02, 0.0),
                Vec3::new(0.50, 0.04, 0.0),
                0.33,
            ),
            chest: PreEllipsoid::new(Vec3::new(0.38, -0.04, 0.0), Vec3::new(0.37, 0.35, 0.33)),
            belly: PreEllipsoid::new(Vec3::new(-0.14, -0.06, 0.0), Vec3::new(0.42, 0.34, 0.34)),
            neck: PreCapsule::new(
                Vec3::new(0.44, 0.08, 0.0),
                Vec3::new(0.66, 0.39, 0.0),
                0.24,
            ),
            head: PreEllipsoid::new(Vec3::new(0.75, 0.49, 0.0), Vec3::new(0.30, 0.29, 0.28)),
            cheeks: PreEllipsoid::new(Vec3::new(0.84, 0.42, 0.14), Vec3::new(0.14, 0.11, 0.12)),
            snout_top: PreCone::new(
                Vec3::new(0.86, 0.47, 0.0),
                Vec3::new(1.22, 0.44 + bark.amount * 0.06, 0.0),
                0.155,
                0.110,
            ),
            jaw: PreCone::new(
                Vec3::new(0.86, 0.39, 0.0),
                Vec3::new(1.14, 0.36 - jaw_drop, 0.0),
                0.105,
                0.072,
            ),
            ear_a: PreCone::new(
                Vec3::new(0.67, 0.62, 0.22),
                Vec3::new(0.56 + ear_sway, 0.12 + ear_lift, 0.35 + ear_flare),
                0.125,
                0.108,
            ),
            ear_b: PreEllipsoid::new(
                Vec3::new(
                    0.64 + ear_sway,
                    0.34 + ear_lift * 0.5,
                    0.32 + ear_flare * 0.7,
                ),
                Vec3::new(0.14, 0.24, 0.085),
            ),
            front_leg: PreCapsule::new(
                Vec3::new(0.43, -0.18, 0.20),
                Vec3::new(0.45, -0.49, 0.20),
                0.115,
            ),
            front_paw: PreCapsule::new(
                Vec3::new(0.45, -0.49, 0.20),
                Vec3::new(0.58, -0.51, 0.20),
                0.088,
            ),
            back_leg: PreCapsule::new(
                Vec3::new(-0.67, -0.16, 0.205),
                Vec3::new(-0.70, -0.49, 0.205),
                0.122,
            ),
            back_paw: PreCapsule::new(
                Vec3::new(-0.70, -0.49, 0.205),
                Vec3::new(-0.56, -0.51, 0.205),
                0.090,
            ),
            tail: PreCone::new(
                Vec3::new(-0.90, 0.14, 0.0),
                Vec3::new(-1.20, 0.50, wag),
                0.082,
                0.048,
            ),
            tail_bound_c: Vec3::new(-1.05, 0.32, wag * 0.5),
            tongue: PreEllipsoid::new(
                Vec3::new(1.06, 0.36 - jaw_drop * 0.45, 0.0),
                Vec3::new(0.11, 0.045, 0.065),
            ),
            nose_c: Vec3::new(1.26, 0.465 + bark.amount * 0.07, 0.0),
            palette,
        }
    }

    /// Exact hierarchical SDF distance evaluation for the chonky mini dachshund.
    /// Uses mathematically exact bounding-sphere guards so distant sub-assemblies
    /// are skipped without changing the surface or distance field.
    #[inline(always)]
    fn eval_dist(&self, mut p: Vec3) -> f32 {
        p.y -= self.bob;

        // CHONKY mini dachshund loaf torso + neck
        let mut d = self.torso.sd(p);
        d = smin(d, self.chest.sd(p), 0.14);
        d = smin(d, self.belly.sd(p), 0.14);
        d = smin(d, sd_sphere(p, Vec3::new(-0.74, 0.02, 0.0), 0.325), 0.14);
        d = smin(d, self.neck.sd(p), 0.14);

        // Head assembly (9 primitives + head pivot rotation):
        // Exact guard: sphere at (0.85, 0.42, 0.0), radius 0.85 + max smin k (0.12) = 0.97
        let head_margin = d + 0.98;
        if head_margin > 0.0
            && p.sub(Vec3::new(0.85, 0.42, 0.0)).len_sq() < head_margin * head_margin
        {
            let qx = p.x - 0.68;
            let qy = p.y - 0.42;
            let ph = Vec3::new(
                qx * self.head_cos - qy * self.head_sin + 0.68,
                qx * self.head_sin + qy * self.head_cos + 0.42,
                p.z,
            );
            let ph_mir = Vec3::new(ph.x, ph.y, ph.z.abs());

            d = smin(d, self.head.sd(ph), 0.12);
            d = smin(d, self.cheeks.sd(ph_mir), 0.08);
            d = smin(d, self.snout_top.sd(ph), 0.08);
            d = smin(d, self.jaw.sd(ph), 0.055);

            // Plush floppy ears
            let ear_a = self.ear_a.sd(ph_mir);
            let ear_b = self.ear_b.sd(ph_mir);
            let ear = smin(ear_a, ear_b, 0.08);
            d = smin(d, ear, 0.065);

            if self.has_tongue {
                d = d.min(self.tongue.sd(ph));
            }
            d = d.min(sd_sphere(ph, self.nose_c, 0.074));
            d = d.min(sd_sphere(ph_mir, Vec3::new(0.94, 0.555, 0.175), 0.052));
        }

        // Legs assembly (4 capsules, all have y <= -0.038; max smin k = 0.095)
        if p.y < d + 0.065 {
            let pl = Vec3::new(p.x, p.y, p.z.abs());

            let fl_m = d + 0.44;
            if fl_m > 0.0 && pl.sub(Vec3::new(0.48, -0.35, 0.20)).len_sq() < fl_m * fl_m {
                d = smin(d, self.front_leg.sd(pl), 0.09);
                d = smin(d, self.front_paw.sd(pl), 0.055);
            }

            let bl_m = d + 0.45;
            if bl_m > 0.0 && pl.sub(Vec3::new(-0.66, -0.34, 0.205)).len_sq() < bl_m * bl_m {
                d = smin(d, self.back_leg.sd(pl), 0.095);
                d = smin(d, self.back_paw.sd(pl), 0.055);
            }
        }

        // Tail (max X = -0.818, smin k = 0.08 -> guard x < d - 0.73)
        if p.x < d - 0.72 {
            let tail_m = d + 0.50;
            if tail_m > 0.0 && p.sub(self.tail_bound_c).len_sq() < tail_m * tail_m {
                d = smin(d, self.tail.sd(p), 0.08);
            }
        }

        d
    }

    /// Fast, exact material classification at a surface hit point `p` with distance `d_hit`.
    /// Avoids re-evaluating the 19-primitive body SDF on every hit pixel.
    #[inline(always)]
    fn classify_mat(&self, mut p: Vec3, d_hit: f32) -> Material {
        p.y -= self.bob;
        let head_margin = d_hit + 0.98;
        if head_margin <= 0.0
            || p.sub(Vec3::new(0.85, 0.42, 0.0)).len_sq() >= head_margin * head_margin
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
        if sd_sphere(ph_mir, Vec3::new(0.94, 0.555, 0.175), 0.052) <= eps {
            return Material::Eye;
        }
        if sd_sphere(ph, self.nose_c, 0.074) <= eps {
            return Material::Nose;
        }
        if self.has_tongue && self.tongue.sd(ph) <= eps {
            return Material::Tongue;
        }
        Material::Body
    }

    /// 4-tap tetrahedron normal (Inigo Quilez): 33% fewer SDF evaluations than 6-tap central diff.
    #[inline(always)]
    fn calc_normal(&self, p: Vec3) -> Vec3 {
        const E: f32 = 0.008;
        let d0 = self.eval_dist(Vec3::new(p.x + E, p.y - E, p.z - E));
        let d1 = self.eval_dist(Vec3::new(p.x - E, p.y - E, p.z + E));
        let d2 = self.eval_dist(Vec3::new(p.x - E, p.y + E, p.z - E));
        let d3 = self.eval_dist(Vec3::new(p.x + E, p.y + E, p.z + E));
        Vec3::new(
            d0 - d1 - d2 + d3,
            -d0 - d1 + d2 + d3,
            -d0 + d1 - d2 + d3,
        )
        .normalize()
    }

    /// Shade a surface hit point given its material.
    #[inline(always)]
    fn shade_hit(&self, hit_p: Vec3, mat: Material) -> Sample {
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

        let n = self.calc_normal(hit_p);
        let diff = n.dot(self.key_light).max(0.0);
        let fill = n.dot(self.fill_light).max(0.0) * 0.25;
        let rim = pow2_5(1.0 - n.dot(self.view_dir).max(0.0)) * 0.36;
        let spec = pow20(n.dot(self.half_vec).max(0.0)) * 0.55;

        let lum = (0.20 + diff * 0.70 + fill + rim + spec).clamp(0.0, 1.0);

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
            Material::Eye => (6, 6, 8, false),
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
    fn intersect_box(&self, rd: Vec3, bmin: Vec3, bmax: Vec3) -> Option<(f32, f32)> {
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
    fn ray_dir(&self, u: f32, v: f32) -> Vec3 {
        self.cam_fwd_fov
            .add(self.cam_right.mul(u))
            .add(self.cam_up.mul(v))
            .normalize()
    }

    /// Conservative cell-level cone march along cell center ray.
    /// Returns `None` if all subpixel rays in the cell are guaranteed to miss,
    /// or `Some((t_safe, t_far))` bounding the subpixel march range.
    #[inline(always)]
    fn cone_march_cell(&self, u_c: f32, v_c: f32, cone_slope: f32) -> Option<(f32, f32)> {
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
    fn march_range(&self, u: f32, v: f32, mut t: f32, t_far: f32) -> Option<(f32, Vec3, Material)> {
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
    fn shade_ray(&self, u: f32, v: f32) -> Option<Sample> {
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
    fn project_local_f32(&self, p_local: Vec3, area: Rect) -> Option<(f32, f32)> {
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
    fn project_point(&self, p_local: Vec3, area: Rect) -> Option<(u16, u16)> {
        let (col, row) = self.project_local_f32(p_local, area)?;
        let w = area.width as f32;
        let h = area.height as f32;
        if col < 0.0 || row < 0.0 || col >= w || row >= h {
            return None;
        }
        Some((area.x + col as u16, area.y + row as u16))
    }

    /// Project the 8 corners of the dog's 3D AABB to a tight 2D cell bounding box.
    fn screen_bbox(&self, area: Rect) -> ScreenBBox {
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
struct ScreenBBox {
    col_start: u16,
    col_end: u16,
    row_start: u16,
    row_end: u16,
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

/// Compact non-empty cell emitted by render workers before scattering into `ratatui::Buffer`.
#[derive(Clone, Copy)]
struct OutCell {
    idx: u32,
    ch: char,
    fg: Color,
    bg: Color,
    bold: bool,
}

/// Pass-1 coarse cell-center ray result for 2-pass adaptive Braille rendering.
#[derive(Clone, Copy)]
struct CoarseCell {
    /// `< 0.0` means cone march proved all 8 subpixels miss; `>= 0.0` is safe subpixel start depth.
    t_safe: f32,
    t_far: f32,
    hit_t: f32,
    hit_p: Vec3,
    mat: Material,
    center_hit: bool,
}

impl CoarseCell {
    const MISS: Self = Self {
        t_safe: -1.0,
        t_far: 0.0,
        hit_t: 0.0,
        hit_p: Vec3::new(0.0, 0.0, 0.0),
        mat: Material::Body,
        center_hit: false,
    };
}

#[derive(Clone, Copy)]
enum PoolPhase {
    Direct,
    BrailleCoarse,
    BrailleFine,
}

#[derive(Clone, Copy)]
struct RenderJob {
    frame: PreparedFrame,
    area: Rect,
    buf_width: u16,
    buf_x: u16,
    buf_y: u16,
    mode: RenderMode,
    bbox: ScreenBBox,
    row_end: u16,
    phase: PoolPhase,
}

/// Pass 1 of adaptive Braille: trace 1 cone-marched center ray per cell inside `bbox`.
#[inline(always)]
fn render_braille_coarse_row(job: &RenderJob, row: u16, out: &mut Vec<CoarseCell>) {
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
        let Some((mut t, t_far)) = frame.intersect_box(rd, frame.cone_aabb_min, frame.cone_aabb_max)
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
fn render_braille_fine_row(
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
    let row_base_idx =
        ((area.y + row - job.buf_y) as usize) * (job.buf_width as usize) + (area.x - job.buf_x) as usize;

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
                        if !n.center_hit
                            || n.mat != Material::Body
                            || (n.hit_t - t0).abs() >= 0.08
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
                    if mat == Material::Eye {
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
            out.push(OutCell {
                idx: (row_base_idx + col as usize) as u32,
                ch: '⣿',
                fg: Color::Rgb(8, 8, 10),
                bg: Color::Reset,
                bold: false,
            });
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

#[inline(always)]
fn render_row(job: &RenderJob, row: u16, out: &mut Vec<OutCell>) {
    let area = job.area;
    let frame = &job.frame;
    let row_base_idx =
        ((area.y + row - job.buf_y) as usize) * (job.buf_width as usize) + (area.x - job.buf_x) as usize;

    match job.mode {
        RenderMode::Braille => {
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

                if eye_hits > 0 && eye_hits * 2 >= total_hits {
                    out.push(OutCell {
                        idx: (row_base_idx + col as usize) as u32,
                        ch: '⣿',
                        fg: Color::Rgb(8, 8, 10),
                        bg: Color::Reset,
                        bold: false,
                    });
                } else if mask != 0 && hit_count > 0 {
                    let ch = char::from_u32(0x2800 + mask).unwrap_or(' ');
                    let fg = Color::Rgb(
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
        RenderMode::SignalField => {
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

                    let wave = ((s.pos.x * 2.8 - frame.anim_t * 4.2).sin() * 0.5 + 0.5) * 0.28;
                    let intensity =
                        (s.lum * 0.85 + wave + frame.bark.amount * 0.14).clamp(0.0, 1.0);
                    let idx = ((intensity * (SIGNAL_DOTS.len() - 1) as f32).round() as usize)
                        .clamp(1, SIGNAL_DOTS.len() - 1);
                    let ch = SIGNAL_DOTS[idx];

                    let (r, g, b) = if s.mat == Material::Tongue || s.mat == Material::Nose {
                        (s.r, s.g, s.b)
                    } else {
                        frame.palette.surface_rgb(s.pos, frame.anim_t, intensity, wave * 0.9)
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
        RenderMode::HalfBlock => {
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
        RenderMode::Ascii => {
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
    }
}

#[inline(always)]
fn apply_out_cells(buf: &mut Buffer, cells: &[OutCell]) {
    let content = &mut buf.content;
    for c in cells {
        let cell = &mut content[c.idx as usize];
        cell.set_char(c.ch);
        cell.fg = c.fg;
        cell.bg = c.bg;
        if c.bold {
            cell.modifier.insert(Modifier::BOLD);
        } else {
            cell.modifier.remove(Modifier::BOLD);
        }
    }
}

struct CoarseChunk {
    row_offsets: Vec<usize>,
    cells: Vec<CoarseCell>,
}

struct PoolState {
    generation: u64,
    shutdown: bool,
    active_workers: usize,
    job: Option<RenderJob>,
}

struct PoolShared {
    state: Mutex<PoolState>,
    work_cv: Condvar,
    done_cv: Condvar,
    next_row: AtomicUsize,
    slots: Vec<Mutex<Vec<OutCell>>>,
    coarse_slots: Vec<Mutex<CoarseChunk>>,
    coarse_grid: RwLock<Vec<CoarseCell>>,
}

/// Safe, zero-dependency persistent worker thread pool with dynamic row-stealing
/// and reusable per-worker output buffers (zero per-frame heap allocations).
struct RenderPool {
    shared: Arc<PoolShared>,
    workers: Vec<JoinHandle<()>>,
    main_out: Vec<OutCell>,
    main_coarse: CoarseChunk,
    hint_buf: String,
}

#[derive(Clone, Copy)]
struct FrameParams {
    yaw: f32,
    anim_t: f32,
    paused: bool,
    mode: RenderMode,
    palette: Palette,
}

impl RenderPool {
    fn new() -> Self {
        let total_threads = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(16);
        let num_workers = total_threads.saturating_sub(1);

        let mut slots = Vec::with_capacity(num_workers);
        let mut coarse_slots = Vec::with_capacity(num_workers);
        for _ in 0..num_workers {
            slots.push(Mutex::new(Vec::with_capacity(2048)));
            coarse_slots.push(Mutex::new(CoarseChunk {
                row_offsets: Vec::with_capacity(32),
                cells: Vec::with_capacity(2048),
            }));
        }

        let shared = Arc::new(PoolShared {
            state: Mutex::new(PoolState {
                generation: 0,
                shutdown: false,
                active_workers: 0,
                job: None,
            }),
            work_cv: Condvar::new(),
            done_cv: Condvar::new(),
            next_row: AtomicUsize::new(0),
            slots,
            coarse_slots,
            coarse_grid: RwLock::new(Vec::with_capacity(16384)),
        });

        let mut workers = Vec::with_capacity(num_workers);
        for worker_id in 0..num_workers {
            let shared_ref = Arc::clone(&shared);
            let handle = thread::spawn(move || {
                let mut seen_gen = 0u64;
                let mut local_out = Vec::<OutCell>::with_capacity(2048);
                let mut local_coarse = CoarseChunk {
                    row_offsets: Vec::with_capacity(32),
                    cells: Vec::with_capacity(2048),
                };

                loop {
                    let job = {
                        let mut guard = shared_ref.state.lock().unwrap();
                        while !guard.shutdown && guard.generation == seen_gen {
                            guard = shared_ref.work_cv.wait(guard).unwrap();
                        }
                        if guard.shutdown {
                            break;
                        }
                        seen_gen = guard.generation;
                        guard.job.unwrap()
                    };

                    let row_end = job.row_end as usize;
                    match job.phase {
                        PoolPhase::Direct => {
                            local_out.clear();
                            loop {
                                let r = shared_ref.next_row.fetch_add(1, Ordering::Relaxed);
                                if r >= row_end {
                                    break;
                                }
                                render_row(&job, r as u16, &mut local_out);
                            }
                            let mut slot = shared_ref.slots[worker_id].lock().unwrap();
                            std::mem::swap(&mut *slot, &mut local_out);
                        }
                        PoolPhase::BrailleCoarse => {
                            local_coarse.row_offsets.clear();
                            local_coarse.cells.clear();
                            loop {
                                let r = shared_ref.next_row.fetch_add(1, Ordering::Relaxed);
                                if r >= row_end {
                                    break;
                                }
                                local_coarse.row_offsets.push(r - job.bbox.row_start as usize);
                                render_braille_coarse_row(&job, r as u16, &mut local_coarse.cells);
                            }
                            let mut slot = shared_ref.coarse_slots[worker_id].lock().unwrap();
                            std::mem::swap(&mut *slot, &mut local_coarse);
                        }
                        PoolPhase::BrailleFine => {
                            local_out.clear();
                            let coarse_guard = shared_ref.coarse_grid.read().unwrap();
                            loop {
                                let r = shared_ref.next_row.fetch_add(1, Ordering::Relaxed);
                                if r >= row_end {
                                    break;
                                }
                                render_braille_fine_row(&job, r as u16, &coarse_guard, &mut local_out);
                            }
                            drop(coarse_guard);
                            let mut slot = shared_ref.slots[worker_id].lock().unwrap();
                            std::mem::swap(&mut *slot, &mut local_out);
                        }
                    }

                    let mut guard = shared_ref.state.lock().unwrap();
                    guard.active_workers -= 1;
                    if guard.active_workers == 0 {
                        shared_ref.done_cv.notify_one();
                    }
                }
            });
            workers.push(handle);
        }

        Self {
            shared,
            workers,
            main_out: Vec::with_capacity(4096),
            main_coarse: CoarseChunk {
                row_offsets: Vec::with_capacity(32),
                cells: Vec::with_capacity(4096),
            },
            hint_buf: String::with_capacity(64),
        }
    }

    fn dispatch_parallel(&mut self, job: RenderJob, row_start: u16) {
        let num_workers = self.workers.len();
        self.shared
            .next_row
            .store(row_start as usize, Ordering::Relaxed);
        {
            let mut guard = self.shared.state.lock().unwrap();
            guard.job = Some(job);
            guard.active_workers = num_workers;
            guard.generation += 1;
            self.shared.work_cv.notify_all();
        }

        // Main thread participates alongside worker threads
        let end_usize = job.row_end as usize;
        match job.phase {
            PoolPhase::Direct => {
                self.main_out.clear();
                loop {
                    let r = self.shared.next_row.fetch_add(1, Ordering::Relaxed);
                    if r >= end_usize {
                        break;
                    }
                    render_row(&job, r as u16, &mut self.main_out);
                }
            }
            PoolPhase::BrailleCoarse => {
                self.main_coarse.row_offsets.clear();
                self.main_coarse.cells.clear();
                loop {
                    let r = self.shared.next_row.fetch_add(1, Ordering::Relaxed);
                    if r >= end_usize {
                        break;
                    }
                    self.main_coarse
                        .row_offsets
                        .push(r - job.bbox.row_start as usize);
                    render_braille_coarse_row(&job, r as u16, &mut self.main_coarse.cells);
                }
            }
            PoolPhase::BrailleFine => {
                self.main_out.clear();
                let coarse_guard = self.shared.coarse_grid.read().unwrap();
                loop {
                    let r = self.shared.next_row.fetch_add(1, Ordering::Relaxed);
                    if r >= end_usize {
                        break;
                    }
                    render_braille_fine_row(&job, r as u16, &coarse_guard, &mut self.main_out);
                }
            }
        }

        // Wait for workers to finish
        {
            let mut guard = self.shared.state.lock().unwrap();
            while guard.active_workers > 0 {
                guard = self.shared.done_cv.wait(guard).unwrap();
            }
        }
    }

    fn render_frame(&mut self, area: Rect, buf: &mut Buffer, params: FrameParams) {
        if area.width < 4 || area.height < 4 {
            return;
        }

        // Reserve the bottom controls row + 1 guaranteed blank margin row above it
        // whenever the status hint is shown, so the dog never crowds the controls text.
        let show_hint = area.height >= 12 && area.width >= 42;
        let dog_area = if show_hint {
            Rect {
                height: area.height.saturating_sub(2),
                ..area
            }
        } else {
            area
        };

        let frame = PreparedFrame::new(params.yaw, params.anim_t, params.palette);
        let bbox = frame.screen_bbox(dog_area);
        let mode = params.mode;

        let (row_start, row_end) = match mode {
            RenderMode::SignalField => (0u16, dog_area.height),
            _ => (bbox.row_start, bbox.row_end),
        };

        let active_rows = row_end.saturating_sub(row_start) as usize;
        let active_cols = match mode {
            RenderMode::SignalField => dog_area.width as usize,
            _ => bbox.col_end.saturating_sub(bbox.col_start) as usize,
        };
        let active_cells = active_rows * active_cols;

        let use_two_pass_braille = mode == RenderMode::Braille
            && dog_area.width >= 140
            && dog_area.height >= 42
            && active_cells > 0;

        let parallel_threshold = match mode {
            RenderMode::Braille => 256,
            RenderMode::HalfBlock => 512,
            RenderMode::SignalField | RenderMode::Ascii => 800,
        };
        let use_parallel =
            !self.workers.is_empty() && active_rows >= 4 && active_cells >= parallel_threshold;

        if use_two_pass_braille {
            let mut job = RenderJob {
                frame,
                area: dog_area,
                buf_width: buf.area.width,
                buf_x: buf.area.x,
                buf_y: buf.area.y,
                mode,
                bbox,
                row_end,
                phase: PoolPhase::BrailleCoarse,
            };

            if use_parallel {
                // Pass 1: parallel 1-ray-per-cell coarse pass
                self.dispatch_parallel(job, row_start);

                // Assemble flat coarse grid (tiny ~200 KB L2 memcpy)
                {
                    let mut grid = self.shared.coarse_grid.write().unwrap();
                    grid.resize(active_rows * active_cols, CoarseCell::MISS);

                    for (i, &local_r) in self.main_coarse.row_offsets.iter().enumerate() {
                        let src = &self.main_coarse.cells[i * active_cols..(i + 1) * active_cols];
                        grid[local_r * active_cols..(local_r + 1) * active_cols]
                            .copy_from_slice(src);
                    }
                    for slot_mutex in &self.shared.coarse_slots {
                        let mut slot = slot_mutex.lock().unwrap();
                        for (i, &local_r) in slot.row_offsets.iter().enumerate() {
                            let src = &slot.cells[i * active_cols..(i + 1) * active_cols];
                            grid[local_r * active_cols..(local_r + 1) * active_cols]
                                .copy_from_slice(src);
                        }
                        slot.row_offsets.clear();
                        slot.cells.clear();
                    }
                }

                // Pass 2: parallel interior fast-path + exact 8-subpixel edge/feature pass
                job.phase = PoolPhase::BrailleFine;
                self.dispatch_parallel(job, row_start);

                apply_out_cells(buf, &self.main_out);
                for slot_mutex in &self.shared.slots {
                    let mut slot = slot_mutex.lock().unwrap();
                    apply_out_cells(buf, &slot);
                    slot.clear();
                }
            } else {
                let mut grid = self.shared.coarse_grid.write().unwrap();
                grid.clear();
                grid.reserve(active_rows * active_cols);
                for r in row_start..row_end {
                    render_braille_coarse_row(&job, r, &mut grid);
                }
                self.main_out.clear();
                for r in row_start..row_end {
                    render_braille_fine_row(&job, r, &grid, &mut self.main_out);
                }
                apply_out_cells(buf, &self.main_out);
            }
        } else {
            let job = RenderJob {
                frame,
                area: dog_area,
                buf_width: buf.area.width,
                buf_x: buf.area.x,
                buf_y: buf.area.y,
                mode,
                bbox,
                row_end,
                phase: PoolPhase::Direct,
            };

            if use_parallel {
                self.dispatch_parallel(job, row_start);
                apply_out_cells(buf, &self.main_out);
                for slot_mutex in &self.shared.slots {
                    let mut slot = slot_mutex.lock().unwrap();
                    apply_out_cells(buf, &slot);
                    slot.clear();
                }
            } else {
                self.main_out.clear();
                for r in row_start..row_end {
                    render_row(&job, r, &mut self.main_out);
                }
                apply_out_cells(buf, &self.main_out);
            }
        }

        render_bark_bubble(&frame, dog_area, buf);
        if show_hint {
            self.render_status_hint(area, buf, params.paused, params.mode, params.palette);
        }
    }

    fn render_status_hint(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        paused: bool,
        mode: RenderMode,
        palette: Palette,
    ) {
        if area.height < 12 || area.width < 42 {
            return;
        }
        self.hint_buf.clear();
        if paused {
            let _ = write!(
                self.hint_buf,
                " paused · {} · {} · space · d · q ",
                mode.label(),
                palette.name
            );
        } else {
            let _ = write!(
                self.hint_buf,
                " ←/→ speed · ↑/↓ {} · d {} · space · q ",
                palette.name,
                mode.label()
            );
        }
        let text_len = self.hint_buf.chars().count() as u16;
        if text_len <= area.width {
            let x = area.x + (area.width - text_len) / 2;
            let y = area.y + area.height - 1;
            let a = palette.accent;
            let style = Style::default().fg(Color::Rgb(a.0, a.1, a.2));
            for (i, ch) in self.hint_buf.chars().enumerate() {
                buf[(x + i as u16, y)].set_char(ch).set_style(style);
            }
        }
    }
}

impl Drop for RenderPool {
    fn drop(&mut self) {
        {
            let mut guard = self.shared.state.lock().unwrap();
            guard.shutdown = true;
            self.shared.work_cv.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

// Compact 2-row and 3-row half-block pixel fonts for scaling bark text on larger terminals
// (capped at 3 rows tall so the bark bubble always stays proportional and never dominates).
const WOOF_MED: &[&str] = &[
    "█   █ ▄▀▄ ▄▀▄ █▀▀ █",
    "▀▄▀▄▀ ▀▄▀ ▀▄▀ █▀  ▄",
];
const ARF_MED: &[&str] = &[
    "▄▀▄ █▀▀▄ █▀▀ █",
    "█▀█ █▀█  █▀  ▄",
];

const WOOF_LG: &[&str] = &[
    "█   █ ▄▀▀▄ ▄▀▀▄ █▀▀▀ █",
    "█ █ █ █  █ █  █ █▀▀  ▀",
    " ▀ ▀   ▀▀   ▀▀  ▀    ▀",
];
const ARF_LG: &[&str] = &[
    "▄▀▀▄ █▀▀▄ █▀▀▀ █",
    "█▀▀█ █▀█  █▀▀  ▀",
    "▀  ▀ ▀  ▀ ▀    ▀",
];

/// Render a crisp, head-proportioned "woof!" / "arf!" pop near the snout.
/// Gently scales across 3 discrete tiers (1-row text -> 2-row half-block -> capped 3-row half-block)
/// so it stays balanced with the dog from tiny corner panes up to 4K terminals.
fn render_bark_bubble(frame: &PreparedFrame, area: Rect, buf: &mut Buffer) {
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

    let (r, g, b) = frame.palette.bark_rgb(bark.text_alpha);
    let mut style = Style::default().fg(Color::Rgb(r, g, b));
    if bark.text_alpha > 0.45 {
        style = style.add_modifier(Modifier::BOLD);
    }

    let box_w = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0) as u16;
    let box_h = lines.len() as u16;

    let max_x = area.x + area.width.saturating_sub(box_w + 1);
    let start_x = ax.saturating_sub(box_w / 2).clamp(area.x, max_x);
    let max_y = area.y + area.height.saturating_sub(box_h + 1);
    let start_y = ay.saturating_sub(box_h.saturating_sub(1)).clamp(area.y, max_y);

    for (dy, line) in lines.iter().enumerate() {
        let y = start_y + dy as u16;
        for (dx, ch) in line.chars().enumerate() {
            if ch != ' ' {
                buf[(start_x + dx as u16, y)].set_char(ch).set_style(style);
            }
        }
    }
}

/// Buffers all ANSI output during a frame and emits BeginSynchronizedUpdate +
/// diff payload + EndSynchronizedUpdate in a single `write_all` syscall.
struct SyncBufWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
    buffering: Rc<Cell<bool>>,
}

impl<W: Write> SyncBufWriter<W> {
    fn new(inner: W, buffering: Rc<Cell<bool>>) -> Self {
        Self {
            inner,
            buf: Vec::with_capacity(256 * 1024),
            buffering,
        }
    }
}

impl<W: Write> Write for SyncBufWriter<W> {
    #[inline]
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.buffering.get() {
            self.buf.extend_from_slice(data);
            Ok(data.len())
        } else {
            self.inner.write(data)
        }
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        if self.buffering.get() {
            Ok(())
        } else {
            if !self.buf.is_empty() {
                // Skip empty frames that only contain BeginSynchronizedUpdate + EndSynchronizedUpdate
                if self.buf.as_slice() != b"\x1b[?2026h\x1b[?2026l" {
                    self.inner.write_all(&self.buf)?;
                }
                self.buf.clear();
            }
            self.inner.flush()
        }
    }
}

enum EventOutcome {
    Continue,
    RedrawNow,
    Quit,
}

fn handle_event(
    ev: Event,
    yaw: &mut f32,
    speed: &mut f32,
    paused: &mut bool,
    mode: &mut RenderMode,
    palette_idx: &mut usize,
) -> EventOutcome {
    match ev {
        Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
            KeyCode::Char('q') | KeyCode::Esc => EventOutcome::Quit,
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                EventOutcome::Quit
            }
            KeyCode::Char(' ') => {
                *paused = !*paused;
                EventOutcome::RedrawNow
            }
            KeyCode::Char('d') | KeyCode::Char('m') => {
                *mode = mode.next();
                EventOutcome::RedrawNow
            }
            KeyCode::Left => {
                *speed = (*speed - 0.35).max(-3.5);
                EventOutcome::Continue
            }
            KeyCode::Right => {
                *speed = (*speed + 0.35).min(3.5);
                EventOutcome::Continue
            }
            KeyCode::Up => {
                *palette_idx = (*palette_idx + 1) % PALETTES.len();
                EventOutcome::RedrawNow
            }
            KeyCode::Down => {
                *palette_idx = (*palette_idx + PALETTES.len() - 1) % PALETTES.len();
                EventOutcome::RedrawNow
            }
            KeyCode::Char('r') => {
                *yaw = 0.55;
                *speed = 1.0;
                *paused = false;
                EventOutcome::RedrawNow
            }
            _ => EventOutcome::Continue,
        },
        Event::Resize(_, _) => EventOutcome::RedrawNow,
        _ => EventOutcome::Continue,
    }
}

fn run_app<W: Write>(
    terminal: &mut Terminal<CrosstermBackend<SyncBufWriter<W>>>,
    buffering: &Rc<Cell<bool>>,
) -> io::Result<()> {
    let mut pool = RenderPool::new();
    let mut yaw = 0.55_f32;
    let mut anim_t = 0.0_f32;
    let mut speed = 1.0_f32;
    let mut paused = false;
    let mut mode = RenderMode::Braille;
    let mut palette_idx: usize = 0;
    let mut last = Instant::now();
    let mut next_frame = last;
    let mut needs_redraw = true;

    loop {
        if paused && !needs_redraw {
            // Zero-CPU idle when paused: block until an input or resize event arrives
            let ev = event::read()?;
            let mut outcome = handle_event(
                ev,
                &mut yaw,
                &mut speed,
                &mut paused,
                &mut mode,
                &mut palette_idx,
            );
            if matches!(outcome, EventOutcome::Quit) {
                break;
            }
            // Coalesce any additional queued events
            while event::poll(Duration::ZERO)? {
                match handle_event(
                    event::read()?,
                    &mut yaw,
                    &mut speed,
                    &mut paused,
                    &mut mode,
                    &mut palette_idx,
                ) {
                    EventOutcome::Quit => return Ok(()),
                    EventOutcome::RedrawNow => outcome = EventOutcome::RedrawNow,
                    EventOutcome::Continue => {}
                }
            }
            if matches!(outcome, EventOutcome::RedrawNow) {
                needs_redraw = true;
                if !paused {
                    last = Instant::now();
                    next_frame = last;
                }
            }
            continue;
        }

        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        last = now;

        if !paused {
            yaw += dt * speed;
            anim_t += dt;
        }

        // Single-syscall synchronized frame draw
        buffering.set(true);
        queue!(terminal.backend_mut(), BeginSynchronizedUpdate)?;
        terminal.draw(|f| {
            let area = f.area();
            pool.render_frame(
                area,
                f.buffer_mut(),
                FrameParams {
                    yaw,
                    anim_t,
                    paused,
                    mode,
                    palette: PALETTES[palette_idx],
                },
            );
        })?;
        queue!(terminal.backend_mut(), EndSynchronizedUpdate)?;
        buffering.set(false);
        terminal.backend_mut().flush()?;
        needs_redraw = false;

        if paused {
            continue;
        }

        // Fixed-deadline frame pacing without catch-up spirals on slow terminals
        next_frame += TARGET_FRAME_TIME;
        let after_draw = Instant::now();
        if next_frame < after_draw {
            next_frame = after_draw + TARGET_FRAME_TIME;
        }

        // Wait until next_frame while draining & coalescing events
        while let Some(rem) = next_frame.checked_duration_since(Instant::now()) {
            if !event::poll(rem)? {
                break;
            }
            let mut redraw_early = false;
            loop {
                match handle_event(
                    event::read()?,
                    &mut yaw,
                    &mut speed,
                    &mut paused,
                    &mut mode,
                    &mut palette_idx,
                ) {
                    EventOutcome::Quit => return Ok(()),
                    EventOutcome::RedrawNow => redraw_early = true,
                    EventOutcome::Continue => {}
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
            if redraw_early {
                needs_redraw = true;
                next_frame = Instant::now();
                break;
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
        let _ = execute!(io::stdout(), EndSynchronizedUpdate, LeaveAlternateScreen);
        prev_hook(info);
    }));

    let buffering = Rc::new(Cell::new(false));
    let sync_writer = SyncBufWriter::new(stdout.lock(), Rc::clone(&buffering));
    let backend = CrosstermBackend::new(sync_writer);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let res = run_app(&mut terminal, &buffering);

    buffering.set(false);
    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        EndSynchronizedUpdate,
        LeaveAlternateScreen
    );
    let _ = terminal.show_cursor();
    let _ = terminal.backend_mut().flush();

    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::Backend;

    #[test]
    fn renders_all_modes_cleanly() {
        let mut pool = RenderPool::new();
        let area = Rect::new(0, 0, 80, 24);
        let modes = [
            RenderMode::Braille,
            RenderMode::SignalField,
            RenderMode::HalfBlock,
            RenderMode::Ascii,
        ];
        for &mode in &modes {
            let mut buf = Buffer::empty(area);
            pool.render_frame(
                area,
                &mut buf,
                FrameParams {
                    yaw: 0.55,
                    anim_t: 0.35,
                    paused: false,
                    mode,
                    palette: PALETTES[0],
                },
            );
            let non_empty = buf
                .content
                .iter()
                .filter(|c| c.symbol() != " ")
                .count();
            assert!(
                non_empty > 40,
                "mode {} rendered too few cells ({non_empty})",
                mode.label()
            );
        }
    }

    #[test]
    fn handles_tiny_terminal_sizes() {
        let mut pool = RenderPool::new();
        for &(w, h) in &[(0u16, 0u16), (3, 3), (4, 4), (15, 7)] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            pool.render_frame(
                area,
                &mut buf,
                FrameParams {
                    yaw: 0.55,
                    anim_t: 0.4,
                    paused: false,
                    mode: RenderMode::Braille,
                    palette: PALETTES[0],
                },
            );
        }
    }

    #[test]
    fn bark_text_scales_across_all_tiers() {
        let mut pool = RenderPool::new();
        // Verify Tier 1 (80x24), Tier 2 (160x50), Tier 3 (240x70) render both WOOF! and ARF! cleanly
        for &(w, h) in &[(80u16, 24u16), (160, 50), (240, 70)] {
            let area = Rect::new(0, 0, w, h);
            for &anim_t in &[0.38_f32, 0.82_f32] {
                let mut buf = Buffer::empty(area);
                pool.render_frame(
                    area,
                    &mut buf,
                    FrameParams {
                        yaw: 0.55,
                        anim_t,
                        paused: false,
                        mode: RenderMode::Braille,
                        palette: PALETTES[0],
                    },
                );
            }
        }
    }

    #[test]
    fn small_terminal_keeps_margin_above_controls() {
        let mut pool = RenderPool::new();
        for &(w, h) in &[(42u16, 12u16), (60, 14), (80, 24)] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            pool.render_frame(
                area,
                &mut buf,
                FrameParams {
                    yaw: 0.55,
                    anim_t: 0.38,
                    paused: false,
                    mode: RenderMode::Braille,
                    palette: PALETTES[0],
                },
            );
            let margin_row = h - 2;
            let non_empty_on_margin = (0..w)
                .filter(|&x| buf[(x, margin_row)].symbol() != " ")
                .count();
            assert_eq!(
                non_empty_on_margin, 0,
                "expected blank margin row above controls at {w}x{h}"
            );
        }
    }

    #[test]
    #[ignore]
    fn benchmark_render_modes() {
        let cores = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        println!("CPU logical cores: {cores}");

        let mut pool = RenderPool::new();
        let sizes = [(80u16, 24u16), (160, 50), (240, 70), (320, 90)];
        let modes = [
            RenderMode::Braille,
            RenderMode::SignalField,
            RenderMode::HalfBlock,
            RenderMode::Ascii,
        ];

        for &(w, h) in &sizes {
            let area = Rect::new(0, 0, w, h);
            for &mode in &modes {
                let frames = 60;
                let mut prev_buf = Buffer::empty(area);
                let mut cur_buf = Buffer::empty(area);

                let byte_counter = Rc::new(Cell::new(0usize));
                struct CountingWriter(Rc<Cell<usize>>);
                impl Write for CountingWriter {
                    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                        self.0.set(self.0.get() + buf.len());
                        Ok(buf.len())
                    }
                    fn flush(&mut self) -> io::Result<()> {
                        Ok(())
                    }
                }
                let mut backend = CrosstermBackend::new(CountingWriter(Rc::clone(&byte_counter)));

                let mut render_ms = Vec::with_capacity(frames);
                let mut reset_ms = Vec::with_capacity(frames);
                let mut diff_draw_ms = Vec::with_capacity(frames);
                let mut ansi_bytes = Vec::with_capacity(frames);

                // Warmup 2 frames
                for i in 0..2 {
                    cur_buf.reset();
                    pool.render_frame(
                        area,
                        &mut cur_buf,
                        FrameParams {
                            yaw: 0.55 + i as f32 * 0.033,
                            anim_t: i as f32 * 0.033 + 0.35,
                            paused: false,
                            mode,
                            palette: PALETTES[0],
                        },
                    );
                }

                for i in 0..frames {
                    let t_reset = Instant::now();
                    cur_buf.reset();
                    reset_ms.push(t_reset.elapsed().as_secs_f64() * 1000.0);

                    let t0 = Instant::now();
                    pool.render_frame(
                        area,
                        &mut cur_buf,
                        FrameParams {
                            yaw: 0.55 + i as f32 * 0.033,
                            anim_t: i as f32 * 0.033 + 0.35,
                            paused: false,
                            mode,
                            palette: PALETTES[0],
                        },
                    );
                    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
                    render_ms.push(elapsed);

                    let t_diff = Instant::now();
                    byte_counter.set(0);
                    let diff = prev_buf.diff(&cur_buf);
                    backend.draw(diff.into_iter()).unwrap();
                    diff_draw_ms.push(t_diff.elapsed().as_secs_f64() * 1000.0);
                    if i > 0 {
                        ansi_bytes.push(byte_counter.get());
                    }
                    std::mem::swap(&mut prev_buf, &mut cur_buf);
                }

                render_ms.sort_by(|a, b| a.total_cmp(b));
                let mean = render_ms.iter().sum::<f64>() / render_ms.len() as f64;
                let p95 = render_ms[(render_ms.len() * 95 / 100).min(render_ms.len() - 1)];
                let mean_reset = reset_ms.iter().sum::<f64>() / reset_ms.len() as f64;
                let mean_diff = diff_draw_ms.iter().sum::<f64>() / diff_draw_ms.len() as f64;
                let avg_kb =
                    (ansi_bytes.iter().sum::<usize>() as f64 / ansi_bytes.len().max(1) as f64)
                        / 1024.0;

                println!(
                    "size={w:>3}x{h:<2} mode={:<6} | render={mean:>5.2} ms (p95={p95:>5.2}) reset={mean_reset:>4.2} diff+ansi={mean_diff:>4.2} | total_fps={:>6.1} | ansi={avg_kb:>5.1} KB",
                    mode.label(),
                    1000.0 / (mean + mean_reset + mean_diff)
                );
            }
        }
    }
}
