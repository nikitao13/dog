use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

use crate::scene::*;

pub(crate) mod ascii;
pub(crate) mod blocks;
pub(crate) mod braille;
pub(crate) mod signal;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RenderMode {
    Braille,
    SignalField,
    Blocks,
    Ascii,
}

impl RenderMode {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Braille => Self::SignalField,
            Self::SignalField => Self::Blocks,
            Self::Blocks => Self::Ascii,
            Self::Ascii => Self::Braille,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Braille => "dots",
            Self::SignalField => "signal",
            Self::Blocks => "blocks",
            Self::Ascii => "ascii",
        }
    }
}

/// Compact non-empty cell emitted by render workers before scattering into `ratatui::Buffer`.
#[derive(Clone, Copy)]
pub(crate) struct OutCell {
    pub(crate) idx: u32,
    pub(crate) ch: char,
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) bold: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum PoolPhase {
    Direct,
    BrailleCoarse,
    BrailleFine,
}

#[derive(Clone, Copy)]
pub(crate) struct RenderJob {
    pub(crate) frame: PreparedFrame,
    pub(crate) area: Rect,
    pub(crate) buf_width: u16,
    pub(crate) buf_x: u16,
    pub(crate) buf_y: u16,
    pub(crate) mode: RenderMode,
    pub(crate) bbox: ScreenBBox,
    pub(crate) row_end: u16,
    pub(crate) phase: PoolPhase,
}

/// Dispatch a row to the active mode presenter.
#[inline(always)]
pub(crate) fn render_row(job: &RenderJob, row: u16, out: &mut Vec<OutCell>) {
    match job.mode {
        RenderMode::Braille => braille::render_row(job, row, out),
        RenderMode::SignalField => signal::render_row(job, row, out),
        RenderMode::Blocks => blocks::render_row(job, row, out),
        RenderMode::Ascii => ascii::render_row(job, row, out),
    }
}

#[inline(always)]
pub(crate) fn apply_out_cells(buf: &mut Buffer, cells: &[OutCell]) {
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
