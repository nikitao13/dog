use std::cell::Cell;
use std::io::{self, Write};
use std::rc::Rc;
use std::thread;
use std::time::Instant;

use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

use crate::math::*;
use crate::palette::*;
use crate::pool::*;
use crate::render::*;
use crate::scene::*;

#[test]
fn renders_all_modes_cleanly() {
    let mut pool = RenderPool::new();
    let area = Rect::new(0, 0, 80, 24);
    let modes = [
        RenderMode::Braille,
        RenderMode::SignalField,
        RenderMode::Blocks,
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
        let non_empty = buf.content.iter().filter(|c| c.symbol() != " ").count();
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

/// Unpruned reference copy of `PreparedFrame::eval_dist` used to verify the
/// exact bounding-sphere guards against the full primitive evaluation.
fn reference_eval_dist(frame: &PreparedFrame, mut p: Vec3) -> f32 {
    p.y -= frame.bob;
    // Deliberately unguarded, full evaluation of every primitive in the same
    // blend order as `PreparedFrame::eval_dist`.
    let mut d = frame.torso.sd(p);
    d = smin(d, frame.chest.sd(p), 0.14);
    d = smin(d, frame.belly.sd(p), 0.14);
    d = smin(d, frame.neck.sd(p), 0.14);

    let qx = p.x - 0.68;
    let qy = p.y - 0.42;
    let ph = Vec3::new(
        qx * frame.head_cos - qy * frame.head_sin + 0.68,
        qx * frame.head_sin + qy * frame.head_cos + 0.42,
        p.z,
    );
    let ph_mir = Vec3::new(ph.x, ph.y, ph.z.abs());

    d = smin(d, frame.head.sd(ph), 0.12);
    d = smin(d, frame.cheeks.sd(ph_mir), 0.06);
    d = smin(d, frame.snout_top.sd(ph), 0.08);
    d = smin(d, frame.jaw.sd(ph), 0.045);

    let ear_a = frame.ear_a.sd(ph_mir);
    let ear_b = frame.ear_b.sd(ph_mir);
    let ear = smin(ear_a, ear_b, 0.05);
    d = smin(d, ear, 0.04);

    if frame.has_tongue {
        d = d.min(frame.tongue.sd(ph));
    }
    d = d.min(sd_sphere(ph, frame.nose_c, 0.082));
    d = d.min(sd_sphere(ph_mir, frame.eye_c, 0.062));
    d = d.min(sd_sphere(ph_mir, frame.glint_c, 0.018));

    let pl = Vec3::new(p.x, p.y, p.z.abs());
    d = smin(d, frame.front_leg.sd(pl), 0.07);
    d = smin(d, frame.back_leg.sd(pl), 0.075);

    d = smin(d, frame.tail.sd(p), 0.08);
    d
}

#[test]
fn pruned_sdf_matches_unpruned_reference() {
    let mut seed = 0x1234_5678_u32;
    let mut next_f32 = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };

    for &(yaw, anim_t) in &[(0.55_f32, 0.0_f32), (1.7, 0.35), (3.1, 0.82), (4.4, 0.99)] {
        let frame = PreparedFrame::new(yaw, anim_t, PALETTES[0]);
        for _ in 0..20_000 {
            let p = Vec3::new(
                next_f32() * 3.6 - 1.8,
                next_f32() * 2.2 - 1.1,
                next_f32() * 1.6 - 0.8,
            );
            let guarded = frame.eval_dist(p);
            let reference = reference_eval_dist(&frame, p);
            assert!(
                (guarded - reference).abs() < 2e-4,
                "SDF mismatch at ({}, {}, {}): guarded={guarded} reference={reference}",
                p.x,
                p.y,
                p.z
            );
        }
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
        RenderMode::Blocks,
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
                (ansi_bytes.iter().sum::<usize>() as f64 / ansi_bytes.len().max(1) as f64) / 1024.0;

            println!(
                    "size={w:>3}x{h:<2} mode={:<6} | render={mean:>5.2} ms (p95={p95:>5.2}) reset={mean_reset:>4.2} diff+ansi={mean_diff:>4.2} | total_fps={:>6.1} | ansi={avg_kb:>5.1} KB",
                    mode.label(),
                    1000.0 / (mean + mean_reset + mean_diff)
                );
        }
    }
}

fn color_tag(c: Color) -> String {
    match c {
        Color::Reset => "r".to_string(),
        Color::Rgb(r, g, b) => format!("{r},{g},{b}"),
        other => format!("{other:?}"),
    }
}

fn render_snapshot(
    w: u16,
    h: u16,
    mode: RenderMode,
    yaw: f32,
    anim_t: f32,
    palette_idx: usize,
) -> String {
    use std::fmt::Write as _;
    let mut pool = RenderPool::new();
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    pool.render_frame(
        area,
        &mut buf,
        FrameParams {
            yaw,
            anim_t,
            paused: false,
            mode,
            palette: PALETTES[palette_idx],
        },
    );

    let mut out = String::new();
    let _ = writeln!(
        out,
        "# mode={} size={}x{} yaw={:.2} anim_t={:.2} palette={}",
        mode.label(),
        w,
        h,
        yaw,
        anim_t,
        PALETTES[palette_idx].name
    );
    for y in 0..h {
        for x in 0..w {
            let cell = &buf[(x, y)];
            let sym = cell.symbol();
            let default = sym == " " && cell.fg == Color::Reset && cell.bg == Color::Reset;
            if default {
                continue;
            }
            let bold = if cell.modifier.contains(Modifier::BOLD) {
                1
            } else {
                0
            };
            let _ = writeln!(
                out,
                "{x}\t{y}\t{sym}\t{}\t{}\t{bold}",
                color_tag(cell.fg),
                color_tag(cell.bg)
            );
        }
    }
    out
}

#[test]
fn render_snapshots_match_golden() {
    let cases = [
        (
            "braille_80x24",
            80u16,
            24u16,
            RenderMode::Braille,
            0.55f32,
            0.35f32,
            0usize,
        ),
        ("braille_160x50", 160, 50, RenderMode::Braille, 1.7, 0.82, 0),
        (
            "signal_80x24",
            80,
            24,
            RenderMode::SignalField,
            0.55,
            0.35,
            0,
        ),
        ("blocks_80x24", 80, 24, RenderMode::Blocks, 0.55, 0.35, 0),
        ("ascii_80x24", 80, 24, RenderMode::Ascii, 0.55, 0.35, 0),
        ("aurora_80x24", 80, 24, RenderMode::Braille, 0.55, 0.35, 8),
        (
            "thermal_blocks_80x24",
            80,
            24,
            RenderMode::Blocks,
            0.55,
            0.35,
            10,
        ),
        ("chrome_80x24", 80, 24, RenderMode::Braille, 0.55, 0.35, 12),
    ];
    let update = std::env::var_os("DOG_UPDATE_SNAPSHOTS").is_some();
    let snapshot_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots");
    if update {
        std::fs::create_dir_all(&snapshot_dir).unwrap();
    }

    for (name, w, h, mode, yaw, anim_t, palette_idx) in cases {
        let actual = render_snapshot(w, h, mode, yaw, anim_t, palette_idx);
        let path = snapshot_dir.join(format!("{name}.txt"));
        if update {
            std::fs::write(&path, actual).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!(
                "missing snapshot {}; run DOG_UPDATE_SNAPSHOTS=1 cargo test to generate it",
                path.display()
            )
        });
        assert_eq!(
            actual, expected,
            "rendered snapshot changed for {name}; run DOG_UPDATE_SNAPSHOTS=1 cargo test to update"
        );
    }
}

#[test]
fn all_palettes_render_all_modes_cleanly() {
    let mut pool = RenderPool::new();
    let area = Rect::new(0, 0, 80, 24);
    for palette in PALETTES {
        for &mode in &[
            RenderMode::Braille,
            RenderMode::SignalField,
            RenderMode::Blocks,
            RenderMode::Ascii,
        ] {
            let mut buf = Buffer::empty(area);
            pool.render_frame(
                area,
                &mut buf,
                FrameParams {
                    yaw: 0.55,
                    anim_t: 0.35,
                    paused: false,
                    mode,
                    palette: *palette,
                },
            );
            let non_empty = buf.content.iter().filter(|c| c.symbol() != " ").count();
            assert!(
                non_empty > 40,
                "palette {} mode {} rendered too few cells ({non_empty})",
                palette.name,
                mode.label()
            );
        }
    }
}
