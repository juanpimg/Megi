#[allow(unused_imports)]
use super::*;

pub(crate) const ADAM7: [[u32; 4]; 7] = [
    [0, 0, 8, 8],
    [4, 0, 8, 8],
    [0, 4, 4, 8],
    [2, 0, 4, 4],
    [0, 2, 2, 4],
    [1, 0, 2, 2],
    [0, 1, 1, 2],
];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Header {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bit_depth: u8,
    pub(crate) color_type: u8,
    pub(crate) interlace: u8,
}

impl Header {
    pub(crate) fn channels(self) -> u32 {
        match self.color_type {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    pub(crate) fn bits_per_pixel(self) -> u64 {
        self.channels() as u64 * self.bit_depth as u64
    }

    pub(crate) fn filter_bpp(self) -> usize {
        self.bits_per_pixel().div_ceil(8).max(1) as usize
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Transparency {
    Gray(u16),

    Rgb(u16, u16, u16),

    Palette(Vec<u8>),
}

pub(crate) struct Context<'a> {
    pub(crate) header: Header,
    pub(crate) palette: Option<&'a [[u8; 3]]>,
    pub(crate) transparency: Option<&'a Transparency>,
}
