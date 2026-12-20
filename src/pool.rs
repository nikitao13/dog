use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::palette::*;
use crate::render::braille::{render_braille_coarse_row, render_braille_fine_row};
use crate::render::{apply_out_cells, render_row};
use crate::render::{OutCell, PoolPhase, RenderJob, RenderMode};
use crate::scene::*;
use crate::ui;

pub(crate) struct CoarseChunk {
    pub(crate) row_offsets: Vec<usize>,
    pub(crate) cells: Vec<CoarseCell>,
}

pub(crate) struct PoolState {
    pub(crate) generation: u64,
    pub(crate) shutdown: bool,
    pub(crate) active_workers: usize,
    pub(crate) job: Option<RenderJob>,
}

pub(crate) struct PoolShared {
    pub(crate) state: Mutex<PoolState>,
    pub(crate) work_cv: Condvar,
    pub(crate) done_cv: Condvar,
    pub(crate) next_row: AtomicUsize,
    pub(crate) slots: Vec<Mutex<Vec<OutCell>>>,
    pub(crate) coarse_slots: Vec<Mutex<CoarseChunk>>,
    pub(crate) coarse_grid: RwLock<Vec<CoarseCell>>,
}

/// Safe, zero-dependency persistent worker thread pool with dynamic row-stealing
/// and reusable per-worker output buffers (zero per-frame heap allocations).
pub(crate) struct RenderPool {
    pub(crate) shared: Arc<PoolShared>,
    pub(crate) workers: Vec<JoinHandle<()>>,
    pub(crate) main_out: Vec<OutCell>,
    pub(crate) main_coarse: CoarseChunk,
    pub(crate) hint_buf: String,
}

#[derive(Clone, Copy)]
pub(crate) struct FrameParams {
    pub(crate) yaw: f32,
    pub(crate) anim_t: f32,
    pub(crate) paused: bool,
    pub(crate) mode: RenderMode,
    pub(crate) palette: Palette,
}

impl RenderPool {
    pub(crate) fn new() -> Self {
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
                                local_coarse
                                    .row_offsets
                                    .push(r - job.bbox.row_start as usize);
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
                                render_braille_fine_row(
                                    &job,
                                    r as u16,
                                    &coarse_guard,
                                    &mut local_out,
                                );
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

    pub(crate) fn dispatch_parallel(&mut self, job: RenderJob, row_start: u16) {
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

    pub(crate) fn render_frame(&mut self, area: Rect, buf: &mut Buffer, params: FrameParams) {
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
            RenderMode::Blocks => 512,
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

        ui::render_bark_bubble(&frame, dog_area, buf);
        if show_hint {
            ui::render_status_hint(
                &mut self.hint_buf,
                area,
                buf,
                params.paused,
                params.mode,
                params.palette,
            );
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
