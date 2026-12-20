use ratatui::style::Color;

use crate::math::Vec3;

#[derive(Clone, Copy)]
pub(crate) struct Stop {
    pub(crate) t: f32,
    pub(crate) r: f32,
    pub(crate) g: f32,
    pub(crate) b: f32,
}

const fn stop(t: f32, r: f32, g: f32, b: f32) -> Stop {
    Stop { t, r, g, b }
}

#[derive(Clone, Copy)]
pub(crate) enum Effect {
    /// Standard lit ramp: shadow -> midtone -> highlight, plus a specular tint.
    Ramp {
        stops: &'static [Stop],
        spec: (f32, f32, f32),
    },
    /// Multi-stop gradient flowing across the body over time.
    Flow {
        stops: &'static [Stop],
        pos: (f32, f32, f32),
        speed: f32,
        lum_shift: f32,
        floor: f32,
        span: f32,
        lift: (f32, f32, f32),
    },
    /// False-colour heatmap driven by surface luminance.
    Thermal {
        stops: &'static [Stop],
        lift: (f32, f32, f32),
    },
    /// Metallic ramp with a moving specular sheen band.
    Sheen {
        stops: &'static [Stop],
        spec: (f32, f32, f32),
        sheen: (f32, f32, f32),
        axis: (f32, f32, f32),
        freq: f32,
        speed: f32,
        strength: f32,
        lum_boost: f32,
    },
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) name: &'static str,
    // Subtle background signal dot color & UI hint color
    pub(crate) field_dim: (u8, u8, u8),
    pub(crate) accent: (u8, u8, u8),
    effect: Effect,
}

// ---------------------------------------------------------------------------
// Standard themed palette ramps ("Night Garden": jewel-bright, shared shading)
// ---------------------------------------------------------------------------

const CORAL_STOPS: &[Stop] = &[
    stop(0.00, 70.0, 16.0, 28.0),
    stop(0.35, 176.0, 48.0, 58.0),
    stop(0.70, 246.0, 106.0, 94.0),
    stop(1.00, 255.0, 210.0, 188.0),
];

const SAFFRON_STOPS: &[Stop] = &[
    stop(0.00, 74.0, 34.0, 8.0),
    stop(0.35, 174.0, 108.0, 22.0),
    stop(0.70, 246.0, 190.0, 58.0),
    stop(1.00, 255.0, 242.0, 186.0),
];

const MATCHA_STOPS: &[Stop] = &[
    stop(0.00, 14.0, 44.0, 30.0),
    stop(0.35, 52.0, 124.0, 66.0),
    stop(0.70, 132.0, 208.0, 110.0),
    stop(1.00, 224.0, 255.0, 198.0),
];

const LAGOON_STOPS: &[Stop] = &[
    stop(0.00, 8.0, 38.0, 54.0),
    stop(0.35, 20.0, 112.0, 132.0),
    stop(0.70, 64.0, 206.0, 196.0),
    stop(1.00, 208.0, 255.0, 246.0),
];

const COBALT_STOPS: &[Stop] = &[
    stop(0.00, 14.0, 22.0, 74.0),
    stop(0.35, 40.0, 70.0, 190.0),
    stop(0.70, 88.0, 142.0, 246.0),
    stop(1.00, 208.0, 226.0, 255.0),
];

const ORCHID_STOPS: &[Stop] = &[
    stop(0.00, 46.0, 16.0, 72.0),
    stop(0.35, 118.0, 48.0, 164.0),
    stop(0.70, 198.0, 108.0, 242.0),
    stop(1.00, 246.0, 216.0, 255.0),
];

const SAKURA_STOPS: &[Stop] = &[
    stop(0.00, 74.0, 20.0, 50.0),
    stop(0.35, 186.0, 64.0, 114.0),
    stop(0.70, 250.0, 142.0, 180.0),
    stop(1.00, 255.0, 226.0, 236.0),
];

const FROST_STOPS: &[Stop] = &[
    stop(0.00, 44.0, 54.0, 72.0),
    stop(0.35, 126.0, 144.0, 170.0),
    stop(0.70, 210.0, 226.0, 244.0),
    stop(1.00, 250.0, 252.0, 255.0),
];

// ---------------------------------------------------------------------------
// Wildcard effects
// ---------------------------------------------------------------------------

const AURORA_STOPS: &[Stop] = &[
    stop(0.00, 40.0, 232.0, 170.0),
    stop(0.25, 50.0, 172.0, 246.0),
    stop(0.50, 122.0, 86.0, 255.0),
    stop(0.75, 232.0, 92.0, 220.0),
];

const VAPOR_STOPS: &[Stop] = &[
    stop(0.00, 255.0, 112.0, 184.0),
    stop(0.25, 172.0, 92.0, 255.0),
    stop(0.50, 58.0, 210.0, 255.0),
    stop(0.75, 255.0, 192.0, 92.0),
];

const THERMAL_STOPS: &[Stop] = &[
    stop(0.00, 16.0, 14.0, 46.0),
    stop(0.22, 50.0, 30.0, 122.0),
    stop(0.42, 152.0, 32.0, 132.0),
    stop(0.62, 236.0, 72.0, 56.0),
    stop(0.82, 255.0, 168.0, 44.0),
    stop(1.00, 255.0, 244.0, 184.0),
];

const SOAP_STOPS: &[Stop] = &[
    stop(0.00, 148.0, 236.0, 255.0),
    stop(0.20, 190.0, 172.0, 255.0),
    stop(0.40, 255.0, 164.0, 222.0),
    stop(0.60, 162.0, 255.0, 216.0),
    stop(0.80, 255.0, 232.0, 172.0),
];

const CHROME_STOPS: &[Stop] = &[
    stop(0.00, 28.0, 34.0, 50.0),
    stop(0.35, 92.0, 104.0, 128.0),
    stop(0.70, 178.0, 194.0, 216.0),
    stop(1.00, 246.0, 250.0, 255.0),
];

pub(crate) const PALETTES: &[Palette] = &[
    // ---- Standard cohesive family ----------------------------------------
    Palette {
        name: "coral",
        field_dim: (62, 20, 28),
        accent: (220, 84, 78),
        effect: Effect::Ramp {
            stops: CORAL_STOPS,
            spec: (138.0, 104.0, 88.0),
        },
    },
    Palette {
        name: "saffron",
        field_dim: (62, 38, 12),
        accent: (214, 146, 48),
        effect: Effect::Ramp {
            stops: SAFFRON_STOPS,
            spec: (120.0, 100.0, 55.0),
        },
    },
    Palette {
        name: "matcha",
        field_dim: (20, 52, 34),
        accent: (104, 188, 96),
        effect: Effect::Ramp {
            stops: MATCHA_STOPS,
            spec: (105.0, 132.0, 92.0),
        },
    },
    Palette {
        name: "lagoon",
        field_dim: (14, 46, 56),
        accent: (52, 176, 176),
        effect: Effect::Ramp {
            stops: LAGOON_STOPS,
            spec: (96.0, 136.0, 142.0),
        },
    },
    Palette {
        name: "cobalt",
        field_dim: (20, 28, 66),
        accent: (78, 124, 232),
        effect: Effect::Ramp {
            stops: COBALT_STOPS,
            spec: (100.0, 112.0, 152.0),
        },
    },
    Palette {
        name: "orchid",
        field_dim: (40, 22, 64),
        accent: (162, 84, 222),
        effect: Effect::Ramp {
            stops: ORCHID_STOPS,
            spec: (126.0, 100.0, 142.0),
        },
    },
    Palette {
        name: "sakura",
        field_dim: (62, 24, 46),
        accent: (232, 111, 152),
        effect: Effect::Ramp {
            stops: SAKURA_STOPS,
            spec: (142.0, 106.0, 120.0),
        },
    },
    Palette {
        name: "frost",
        field_dim: (42, 48, 60),
        accent: (168, 188, 214),
        effect: Effect::Ramp {
            stops: FROST_STOPS,
            spec: (112.0, 128.0, 144.0),
        },
    },
    // ---- Wildcards --------------------------------------------------------
    Palette {
        name: "aurora",
        field_dim: (20, 52, 56),
        accent: (60, 210, 200),
        effect: Effect::Flow {
            stops: AURORA_STOPS,
            pos: (0.30, 0.22, 0.18),
            speed: 0.07,
            lum_shift: 0.08,
            floor: 0.30,
            span: 0.78,
            lift: (95.0, 110.0, 120.0),
        },
    },
    Palette {
        name: "vapor",
        field_dim: (48, 26, 60),
        accent: (225, 105, 205),
        effect: Effect::Flow {
            stops: VAPOR_STOPS,
            pos: (0.22, 0.35, 0.15),
            speed: 0.09,
            lum_shift: 0.10,
            floor: 0.30,
            span: 0.78,
            lift: (110.0, 105.0, 125.0),
        },
    },
    Palette {
        name: "thermal",
        field_dim: (28, 22, 52),
        accent: (255, 120, 60),
        effect: Effect::Thermal {
            stops: THERMAL_STOPS,
            lift: (55.0, 60.0, 60.0),
        },
    },
    Palette {
        name: "soap",
        field_dim: (42, 46, 62),
        accent: (190, 170, 235),
        effect: Effect::Flow {
            stops: SOAP_STOPS,
            pos: (0.18, 0.24, 0.28),
            speed: 0.10,
            lum_shift: 0.34,
            floor: 0.38,
            span: 0.70,
            lift: (130.0, 135.0, 145.0),
        },
    },
    Palette {
        name: "chrome",
        field_dim: (38, 44, 56),
        accent: (170, 192, 220),
        effect: Effect::Sheen {
            stops: CHROME_STOPS,
            spec: (130.0, 145.0, 160.0),
            sheen: (150.0, 190.0, 230.0),
            axis: (0.55, 0.10, 0.45),
            freq: 3.4,
            speed: 2.0,
            strength: 0.85,
            lum_boost: 0.26,
        },
    },
];

#[inline(always)]
fn lerp3(a: (f32, f32, f32), b: (f32, f32, f32), f: f32) -> (f32, f32, f32) {
    (
        a.0 + (b.0 - a.0) * f,
        a.1 + (b.1 - a.1) * f,
        a.2 + (b.2 - a.2) * f,
    )
}

/// Sample a piecewise-linear colour stop list.
/// When `cyclic`, the list wraps smoothly from its last stop back to its first;
/// otherwise `t` is clamped to `[0, 1]`.
#[inline(always)]
fn sample_stops(stops: &[Stop], t: f32, cyclic: bool) -> (f32, f32, f32) {
    if stops.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let t = if cyclic {
        t.rem_euclid(1.0)
    } else {
        t.clamp(0.0, 1.0)
    };
    for i in 0..stops.len() - 1 {
        let a = stops[i];
        let b = stops[i + 1];
        if t <= b.t {
            let span = (b.t - a.t).max(1e-6);
            let f = ((t - a.t) / span).clamp(0.0, 1.0);
            return lerp3((a.r, a.g, a.b), (b.r, b.g, b.b), f);
        }
    }
    let last = stops[stops.len() - 1];
    if cyclic {
        let first = stops[0];
        let span = (1.0 - last.t).max(1e-6);
        let f = ((t - last.t) / span).clamp(0.0, 1.0);
        lerp3((last.r, last.g, last.b), (first.r, first.g, first.b), f)
    } else {
        (last.r, last.g, last.b)
    }
}

#[inline(always)]
fn clamp_rgb(r: f32, g: f32, b: f32) -> (u8, u8, u8) {
    (
        r.clamp(0.0, 255.0) as u8,
        g.clamp(0.0, 255.0) as u8,
        b.clamp(0.0, 255.0) as u8,
    )
}

#[inline(always)]
fn pow8(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    x4 * x4
}

#[inline(always)]
fn sheen_band(pos: Vec3, anim_t: f32, axis: (f32, f32, f32), freq: f32, speed: f32) -> f32 {
    let phase = (pos.x * axis.0 + pos.y * axis.1 + pos.z * axis.2) * freq + anim_t * speed;
    pow8((phase.sin() * 0.5 + 0.5).clamp(0.0, 1.0))
}

impl Palette {
    #[inline(always)]
    fn rgb_at(&self, pos: Vec3, anim_t: f32, lum: f32, spec: f32) -> (u8, u8, u8) {
        match self.effect {
            Effect::Ramp {
                stops,
                spec: spec_tint,
            } => {
                let (r, g, b) = sample_stops(stops, lum, false);
                clamp_rgb(
                    r + spec * spec_tint.0,
                    g + spec * spec_tint.1,
                    b + spec * spec_tint.2,
                )
            }
            Effect::Flow {
                stops,
                pos: ps,
                speed,
                lum_shift,
                floor,
                span,
                lift,
            } => {
                let t =
                    pos.x * ps.0 + pos.y * ps.1 + pos.z * ps.2 + anim_t * speed + lum * lum_shift;
                let (cr, cg, cb) = sample_stops(stops, t, true);
                let shade = floor + lum * span;
                clamp_rgb(
                    cr * shade + spec * lift.0,
                    cg * shade + spec * lift.1,
                    cb * shade + spec * lift.2,
                )
            }
            Effect::Thermal { stops, lift } => {
                let t = (lum * 0.95 + spec * 0.28).clamp(0.0, 1.0);
                let (r, g, b) = sample_stops(stops, t, false);
                clamp_rgb(r + spec * lift.0, g + spec * lift.1, b + spec * lift.2)
            }
            Effect::Sheen {
                stops,
                spec: spec_tint,
                sheen,
                axis,
                freq,
                speed,
                strength,
                lum_boost,
            } => {
                let (r, g, b) = sample_stops(stops, lum, false);
                // `lum` passed in already includes `lum_boost * band` from
                // `adjust_lum`; recompute the band only for the tint.
                let band = sheen_band(pos, anim_t, axis, freq, speed) * strength * lum_boost;
                clamp_rgb(
                    r + spec * spec_tint.0 + band * sheen.0,
                    g + spec * spec_tint.1 + band * sheen.1,
                    b + spec * spec_tint.2 + band * sheen.2,
                )
            }
        }
    }

    #[inline(always)]
    pub(crate) fn surface_rgb(self, pos: Vec3, anim_t: f32, lum: f32, spec: f32) -> (u8, u8, u8) {
        self.rgb_at(pos, anim_t, lum, spec)
    }

    /// Some effects (currently the chrome sheen) perturb dot-field luminance
    /// as well as colour, so the moving highlight also reads in the dot mask.
    #[inline(always)]
    pub(crate) fn adjust_lum(self, pos: Vec3, anim_t: f32, lum: f32) -> f32 {
        match self.effect {
            Effect::Sheen {
                axis,
                freq,
                speed,
                strength,
                lum_boost,
                ..
            } => {
                let band = sheen_band(pos, anim_t, axis, freq, speed) * strength * lum_boost;
                (lum + band).clamp(0.0, 1.0)
            }
            _ => lum,
        }
    }

    #[inline]
    pub(crate) fn bark_rgb(self, alpha: f32, anim_t: f32) -> (u8, u8, u8) {
        let a = alpha.clamp(0.0, 1.0);
        self.rgb_at(
            Vec3::new(1.58, 0.72, 0.0),
            anim_t,
            0.42 + a * 0.58,
            a * 0.55,
        )
    }
}

/// Subtle RGB quantization (step of 8, max error <= 4/255 ≈ 1.5%) so adjacent
/// cells along a scanline share identical `Color::Rgb` values, letting Ratatui
/// skip redundant 19-byte truecolor ANSI escape sequences and unchanged cells.
#[inline(always)]
pub(crate) fn quantize_rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(
        r.saturating_add(4) & !7,
        g.saturating_add(4) & !7,
        b.saturating_add(4) & !7,
    )
}
