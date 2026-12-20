pub(crate) const CELL_ASPECT: f32 = 2.0; // typical terminal cell height / width ratio
/// Pick a framing scale so the chonky dog fills ~72-76% of the terminal window
/// with comfortable breathing room for the bark bubble at any aspect ratio.
#[inline]
pub(crate) fn framing_scale(sub_w: f32, sub_h: f32) -> f32 {
    (sub_w / 1.18).min(sub_h / 0.76)
}

// Unicode Braille bit mapping for a 2x4 subpixel grid:
// (0,0)=0x01  (1,0)=0x08
// (0,1)=0x02  (1,1)=0x10
// (0,2)=0x04  (1,2)=0x20
// (0,3)=0x40  (1,3)=0x80
pub(crate) const BRAILLE_BITS: [[u32; 2]; 4] =
    [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

// Ordered 4x4 Bayer dithering matrix for smooth, crisp dot-field shading
pub(crate) const BAYER_4X4: [[f32; 4]; 4] = [
    [0.5 / 16.0, 8.5 / 16.0, 2.5 / 16.0, 10.5 / 16.0],
    [12.5 / 16.0, 4.5 / 16.0, 14.5 / 16.0, 6.5 / 16.0],
    [3.5 / 16.0, 11.5 / 16.0, 1.5 / 16.0, 9.5 / 16.0],
    [15.5 / 16.0, 7.5 / 16.0, 13.5 / 16.0, 5.5 / 16.0],
];

#[derive(Clone, Copy)]
pub(crate) struct Vec3 {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) z: f32,
}

impl Vec3 {
    // methods made pub(crate) below
    #[inline(always)]
    pub(crate) const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline(always)]
    pub(crate) fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline(always)]
    pub(crate) fn len_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline(always)]
    pub(crate) fn len(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline(always)]
    pub(crate) fn normalize(self) -> Self {
        let inv_l = 1.0 / self.len().max(1e-6);
        Self::new(self.x * inv_l, self.y * inv_l, self.z * inv_l)
    }

    #[inline(always)]
    pub(crate) fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    #[inline(always)]
    pub(crate) fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    #[inline(always)]
    pub(crate) fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    pub(crate) fn rot_y(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x * c + self.z * s, self.y, -self.x * s + self.z * c)
    }

    #[inline]
    pub(crate) fn rot_x(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x, self.y * c - self.z * s, self.y * s + self.z * c)
    }
}

#[inline(always)]
pub(crate) fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[inline(always)]
pub(crate) fn sd_sphere(p: Vec3, c: Vec3, r: f32) -> f32 {
    p.sub(c).len() - r
}

/// Same exact prune condition as the precomputed primitives, for raw spheres.
#[inline(always)]
pub(crate) fn sphere_can_skip(p: Vec3, c: Vec3, r: f32, d: f32, k: f32) -> bool {
    let rr = d + k + r;
    rr > 0.0 && p.sub(c).len_sq() > rr * rr
}

#[inline(always)]
pub(crate) fn pow20(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    let x16 = x8 * x8;
    x16 * x4
}

#[inline(always)]
pub(crate) fn pow2_5(x: f32) -> f32 {
    x * x * x.sqrt()
}

/// Precomputed ellipsoid with reciprocals so inner-loop evaluation uses only multiplies.
#[derive(Clone, Copy)]
pub(crate) struct PreEllipsoid {
    c: Vec3,
    inv_r: Vec3,
    inv_r2: Vec3,
    r_min: f32,
}

impl PreEllipsoid {
    // methods made pub(crate) below
    #[inline]
    pub(crate) fn new(c: Vec3, r: Vec3) -> Self {
        let inv_r = Vec3::new(1.0 / r.x, 1.0 / r.y, 1.0 / r.z);
        let inv_r2 = Vec3::new(inv_r.x * inv_r.x, inv_r.y * inv_r.y, inv_r.z * inv_r.z);
        let r_min = r.x.min(r.y).min(r.z);
        Self {
            c,
            inv_r,
            inv_r2,
            r_min,
        }
    }

    /// Exact prune test for `smin(d, sd(p), k)` or `min(d, sd(p))`.
    /// `sd()` uses the fast approximate ellipsoid distance
    /// `k0 * (k0 - 1) / k1`. Since `k1 <= k0 / r_min`, we have
    /// `sd >= r_min * (k0 - 1)`, so `sd > d + k` is guaranteed whenever
    /// `k0 > 1 + (d + k) / r_min`. Checking `k0^2` avoids the square root.
    #[inline(always)]
    pub(crate) fn can_skip(&self, p: Vec3, d: f32, k: f32) -> bool {
        let t = d + k;
        if t <= 0.0 {
            return false;
        }
        let kth = 1.0 + t / self.r_min;
        let q = p.sub(self.c);
        let k0_sq =
            q.x * q.x * self.inv_r2.x + q.y * q.y * self.inv_r2.y + q.z * q.z * self.inv_r2.z;
        k0_sq > kth * kth
    }

    #[inline(always)]
    pub(crate) fn sd(&self, p: Vec3) -> f32 {
        let q = p.sub(self.c);
        let k0 = Vec3::new(q.x * self.inv_r.x, q.y * self.inv_r.y, q.z * self.inv_r.z).len();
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
pub(crate) struct PreCapsule {
    a: Vec3,
    ba: Vec3,
    inv_l2: f32,
    r: f32,
    bound_c: Vec3,
    bound_r: f32,
}

impl PreCapsule {
    // methods made pub(crate) below
    #[inline]
    pub(crate) fn new(a: Vec3, b: Vec3, r: f32) -> Self {
        let ba = b.sub(a);
        let inv_l2 = 1.0 / ba.dot(ba).max(1e-6);
        let bound_c = a.add(b).mul(0.5);
        let bound_r = ba.len() * 0.5 + r;
        Self {
            a,
            ba,
            inv_l2,
            r,
            bound_c,
            bound_r,
        }
    }

    #[inline(always)]
    pub(crate) fn can_skip(&self, p: Vec3, d: f32, k: f32) -> bool {
        let r = d + k + self.bound_r;
        r > 0.0 && p.sub(self.bound_c).len_sq() > r * r
    }

    #[inline(always)]
    pub(crate) fn sd(&self, p: Vec3) -> f32 {
        let pa = p.sub(self.a);
        let h = (pa.dot(self.ba) * self.inv_l2).clamp(0.0, 1.0);
        pa.sub(self.ba.mul(h)).len() - self.r
    }
}

/// Precomputed round cone eliminating all frame-constant divisions and vector setup.
#[derive(Clone, Copy)]
pub(crate) struct PreCone {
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
    bound_c: Vec3,
    bound_r: f32,
}

impl PreCone {
    // methods made pub(crate) below
    #[inline]
    pub(crate) fn new(a: Vec3, b: Vec3, r1: f32, r2: f32) -> Self {
        let ba = b.sub(a);
        let l2 = ba.dot(ba);
        let rr = r1 - r2;
        let a2 = l2 - rr * rr;
        let il2 = 1.0 / l2;
        let k_coef = rr.signum() * rr * rr;
        let a2_il2 = a2 * il2;
        let bound_c = a.add(b).mul(0.5);
        let bound_r = l2.sqrt() * 0.5 + r1.max(r2);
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
            bound_c,
            bound_r,
        }
    }

    #[inline(always)]
    pub(crate) fn can_skip(&self, p: Vec3, d: f32, k: f32) -> bool {
        let r = d + k + self.bound_r;
        r > 0.0 && p.sub(self.bound_c).len_sq() > r * r
    }

    #[inline(always)]
    pub(crate) fn sd(&self, p: Vec3) -> f32 {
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
