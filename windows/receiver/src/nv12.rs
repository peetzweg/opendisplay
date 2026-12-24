//! Checked NV12 geometry for code that reads or writes a mapped picture with raw pointers. NV12 is
//! a luma plane of `height` rows followed by an interleaved U/V plane of `height / 2` rows, both
//! `pitch` bytes per row ([DXGI_FORMAT_NV12]). Every offset comes from here, computed with checked
//! arithmetic against the surface the mapping describes, never from a caller's word.
//!
//! [DXGI_FORMAT_NV12]: https://learn.microsoft.com/en-us/windows/win32/api/dxgiformat/ne-dxgiformat-dxgi_format

use std::mem::MaybeUninit;
use std::ops::Range;
use std::ptr;

/// Where the visible picture lies in a mapping of an NV12 surface.
#[derive(Debug, PartialEq)]
pub struct Nv12 {
    pitch: usize,
    rows: usize,
    row_bytes: usize,
    /// Start of the chroma plane: `pitch` x the surface's (padded) height.
    chroma: usize,
    chroma_rows: usize,
    /// Whole U/V pairs: the visible width rounded up to even.
    chroma_row_bytes: usize,
    /// Bytes from the start of the mapping that the picture spans.
    len: usize,
}

impl Nv12 {
    /// The `visible` part of a `surface` (px) mapped with `pitch` bytes per row. None if the visible
    /// size is empty or larger than the surface, the surface is not a valid NV12 size (non-zero and
    /// even), a row does not fit the pitch, or a size overflows.
    pub fn new(visible: (u32, u32), surface: (u32, u32), pitch: usize) -> Option<Self> {
        let (w, h) = (visible.0 as usize, visible.1 as usize);
        let (sw, sh) = (surface.0 as usize, surface.1 as usize);
        if w == 0 || h == 0 || w > sw || h > sh || sw % 2 != 0 || sh % 2 != 0 || pitch < sw {
            return None;
        }
        let chroma = pitch.checked_mul(sh)?;
        let (chroma_rows, chroma_row_bytes) = (h.div_ceil(2), w + w % 2);
        let len = chroma
            .checked_add(pitch.checked_mul(chroma_rows - 1)?)?
            .checked_add(chroma_row_bytes)?;
        Some(Self {
            pitch,
            rows: h,
            row_bytes: w,
            chroma,
            chroma_rows,
            chroma_row_bytes,
            len,
        })
    }

    /// Bytes the mapping must hold.
    pub fn span(&self) -> usize {
        self.len
    }

    /// Visible luma rows, then visible chroma rows, as byte ranges into the mapping; each lies
    /// within [`Nv12::span`].
    pub fn rows(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let luma = (0..self.rows).map(|r| r * self.pitch..r * self.pitch + self.row_bytes);
        let chroma = (0..self.chroma_rows).map(|r| {
            let at = self.chroma + r * self.pitch;
            at..at + self.chroma_row_bytes
        });
        luma.chain(chroma)
    }

    /// Size of the packed visible picture (no padding).
    pub fn packed_len(&self) -> usize {
        self.rows * self.row_bytes + self.chroma_rows * self.chroma_row_bytes
    }
}

/// Copies the visible picture from `src` laid out as `from` into `dst` laid out as `to` (each
/// with its own pitch and padded height). False, copying nothing, unless both describe the same
/// visible size and each buffer holds its span. `dst` may be uninitialized, as a freshly mapped
/// texture is: only the visible rows are written, and nothing is read from it.
pub fn copy(src: &[u8], from: &Nv12, dst: &mut [MaybeUninit<u8>], to: &Nv12) -> bool {
    let same =
        (from.rows, from.row_bytes, from.chroma_rows) == (to.rows, to.row_bytes, to.chroma_rows);
    if !same || src.len() < from.span() || dst.len() < to.span() {
        return false;
    }
    for (s, d) in from.rows().zip(to.rows()) {
        let (s, d) = (&src[s], &mut dst[d]);
        assert_eq!(s.len(), d.len());
        // SAFETY: both rows are in bounds (the indexing checked them) and equally long; a shared
        // and an exclusive borrow cannot overlap; `MaybeUninit<u8>` has the layout of `u8`.
        unsafe { ptr::copy_nonoverlapping(s.as_ptr(), d.as_mut_ptr().cast::<u8>(), s.len()) };
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padded_surface_and_pitch() {
        // 1920x1080 decoded into 1920x1088 surfaces with a 2048-byte pitch.
        let n = Nv12::new((1920, 1080), (1920, 1088), 2048).unwrap();
        let rows: Vec<_> = n.rows().collect();
        assert_eq!(rows.len(), 1080 + 540);
        assert_eq!(rows[1], 2048..2048 + 1920);
        assert_eq!(
            rows[1080],
            2048 * 1088..2048 * 1088 + 1920,
            "chroma after the padded rows"
        );
        assert_eq!(rows.last().unwrap().end, n.span());
        assert!(n.span() <= 2048 * 1088 * 3 / 2, "inside the mapped surface");
        assert_eq!(n.packed_len(), 1920 * 1080 * 3 / 2);
    }

    #[test]
    fn odd_visible_size_keeps_whole_chroma_pairs() {
        let n = Nv12::new((641, 361), (656, 368), 704).unwrap();
        let rows: Vec<_> = n.rows().collect();
        assert_eq!(rows.len(), 361 + 181);
        assert_eq!(rows[361].len(), 642);
        assert!(rows.iter().all(|r| r.end <= n.span()));
    }

    #[test]
    fn copies_between_pitches() {
        // A software decoder's 6x4 picture in an 8x6 surface (pitch 8) into a 6x4 texture
        // mapped with pitch 16.
        let from = Nv12::new((6, 4), (8, 6), 8).unwrap();
        let to = Nv12::new((6, 4), (6, 4), 16).unwrap();
        let src: Vec<u8> = (0..8 * 6 * 3 / 2).map(|i| i as u8).collect();
        let mut out = vec![MaybeUninit::new(0xee); to.span()];
        assert!(copy(&src, &from, &mut out, &to));
        // SAFETY: every byte was initialized above.
        let dst: Vec<u8> = out.iter().map(|b| unsafe { b.assume_init() }).collect();
        assert_eq!(&dst[16..22], &src[8..14], "luma row 1");
        assert_eq!(&dst[22..32], &[0xee; 10], "pitch padding untouched");
        assert_eq!(
            &dst[64..70],
            &src[48..54],
            "chroma row 0 after each surface's luma"
        );
        assert_eq!(&dst[80..86], &src[56..62], "chroma row 1");

        assert!(
            !copy(&src[..from.span() - 1], &from, &mut out, &to),
            "short source"
        );
        let mut short = vec![MaybeUninit::new(0); to.span() - 1];
        assert!(!copy(&src, &from, &mut short, &to), "short target");
        let other = Nv12::new((6, 2), (6, 4), 16).unwrap();
        assert!(!copy(&src, &from, &mut out, &other), "different picture");
    }

    /// A mapped upload texture starts with undefined contents: the copy fills the visible rows
    /// of uninitialized memory, coded height and pitch differing on both sides, and the rows
    /// come out whole while the padding is never touched.
    #[test]
    fn copies_into_uninitialized_memory() {
        // 1920x1080 decoded into 1920x1088 (pitch 1920) and uploaded with a 2048-byte pitch.
        let from = Nv12::new((1920, 1080), (1920, 1088), 1920).unwrap();
        let to = Nv12::new((1920, 1080), (1920, 1080), 2048).unwrap();
        let src: Vec<u8> = (0..from.span()).map(|i| (i % 251) as u8).collect();
        let mut dst = Vec::<u8>::with_capacity(to.span());
        assert!(copy(
            &src,
            &from,
            &mut dst.spare_capacity_mut()[..to.span()],
            &to
        ));
        let rows = from.rows().zip(to.rows());
        for (s, d) in rows {
            let row = &dst.spare_capacity_mut()[d];
            // SAFETY: the copy wrote every byte of each visible row.
            let row: Vec<u8> = row.iter().map(|b| unsafe { b.assume_init() }).collect();
            assert_eq!(row, src[s]);
        }
    }

    #[test]
    fn rejects_what_does_not_fit() {
        assert_eq!(Nv12::new((0, 1080), (1920, 1088), 2048), None, "empty");
        assert_eq!(
            Nv12::new((1920, 1090), (1920, 1088), 2048),
            None,
            "taller than the surface"
        );
        assert_eq!(
            Nv12::new((1922, 1080), (1920, 1088), 2048),
            None,
            "wider than the surface"
        );
        assert_eq!(
            Nv12::new((1920, 1080), (1920, 1088), 1900),
            None,
            "pitch shorter than a row"
        );
        assert_eq!(
            Nv12::new((1919, 1080), (1919, 1088), 2048),
            None,
            "odd surface"
        );
        assert_eq!(
            Nv12::new((2, 2), (u32::MAX - 1, u32::MAX - 1), usize::MAX),
            None,
            "overflow"
        );
    }
}
