//! The PROTOCOL.md §5.1 rules a receiver relies on, checked on one encoded
//! frame, so `od-sender probe` can validate a GPU's encoder without a
//! receiver. Ported from the Annex B checks of martinhoess/opendisplay-win
//! `tools/mock_receiver.py`. No Windows API, so it unit-tests anywhere.

use opendisplay_proto::video::{NalType, START_CODE, nal_units, normalize_start_codes};

/// One access unit from the encoder, ready for the wire (§5.1).
pub struct Encoded {
    pub annexb: Vec<u8>,
    pub idr: bool,
}

/// What breaks §5.1 in the access unit `au`; empty when it conforms.
pub fn problems(au: &[u8]) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !au.starts_with(&START_CODE) {
        out.push("does not start with a 4-byte start code");
    }
    let three_byte = (0..au.len().saturating_sub(2))
        .any(|i| au[i..i + 3] == [0, 0, 1] && (i == 0 || au[i - 1] != 0));
    if three_byte {
        out.push("has a 3-byte start code");
    }
    let types: Vec<NalType> = nal_units(au).filter_map(NalType::of).collect();
    if !types.iter().any(|t| t.is_vcl()) {
        out.push("carries no picture data");
    }
    let has = |ts: &[NalType], t: NalType| ts.contains(&t);
    match types.iter().position(|&t| t == NalType::IdrSlice) {
        Some(idr) => {
            let front = &types[..idr];
            if !(has(front, NalType::Sps) && has(front, NalType::Pps)) {
                out.push("is a keyframe without SPS and PPS in front");
            }
        }
        None => {
            if has(&types, NalType::Sps) || has(&types, NalType::Pps) {
                out.push(
                    "carries SPS or PPS on a non-keyframe (the Android receiver rebuilds its decoder)",
                );
            }
        }
    }
    out
}

/// Turns what the encoder emits into §5.1 access units on the live path.
/// Keyframes get the SPS and PPS in front, taken from the frame or from the
/// last complete, matching pair; non-keyframes lose parameter sets that
/// repeat that pair (Intel Quick Sync puts the PPS on every frame, and the
/// Android receiver rebuilds its decoder on any parameter set). A frame it
/// cannot make conform is dropped, and a keyframe is then needed.
#[derive(Default)]
pub struct Assembler {
    /// SPS and PPS of the last good keyframe (each with its start code).
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

impl Assembler {
    /// One encoder output as a wire access unit, or why it was dropped.
    /// `sequence_header`: the encoder's own SPS/PPS, asked only when a
    /// keyframe comes without them and none are known.
    pub fn push(
        &mut self,
        raw: &[u8],
        sequence_header: impl FnOnce() -> Vec<u8>,
    ) -> Result<Encoded, &'static str> {
        let annexb = normalize_start_codes(raw);
        let nals: Vec<&[u8]> = nal_units(&annexb).collect();
        // Every parameter set counts, not just the first: one pair is kept,
        // so a second, different set would be lost.
        let one = |t: NalType| {
            let mut of = nals.iter().copied().filter(|n| NalType::of(n) == Some(t));
            let first = of.next();
            if of.all(|n| Some(n) == first) {
                Ok(first)
            } else {
                Err("an access unit carries two different SPS or PPS")
            }
        };
        let idr = nals
            .iter()
            .any(|n| NalType::of(n) == Some(NalType::IdrSlice));
        let (sps, pps) = (one(NalType::Sps)?, one(NalType::Pps)?);
        if !idr {
            let repeats = |n: &[u8], known: &Option<Vec<u8>>| known.as_deref() == Some(n);
            if sps.is_some_and(|s| !repeats(s, &self.sps))
                || pps.is_some_and(|p| !repeats(p, &self.pps))
            {
                return Err("a non-keyframe changes the parameter sets");
            }
            let out = join(nals.iter().copied().filter(|n| !is_parameter_set(n)));
            return checked(out, false);
        }
        let (sps, pps) = match (sps, pps) {
            (Some(s), Some(p)) => (s.to_vec(), p.to_vec()),
            // The PPS alone may change; the SPS it refers to is known.
            (None, Some(p)) if self.sps.is_some() => (self.sps.clone().unwrap(), p.to_vec()),
            (Some(s), None) if self.sps.as_deref() == Some(s) && self.pps.is_some() => {
                (s.to_vec(), self.pps.clone().unwrap())
            }
            (Some(_), None) => {
                // A new SPS without its PPS: what is known no longer fits.
                (self.sps, self.pps) = (None, None);
                return Err("a keyframe has a new SPS but no PPS");
            }
            (None, None) if self.sps.is_some() && self.pps.is_some() => {
                (self.sps.clone().unwrap(), self.pps.clone().unwrap())
            }
            _ => {
                let header = sequence_header();
                let units: Vec<&[u8]> = nal_units(&header).collect();
                let find = |t| units.iter().find(|n| NalType::of(n) == Some(t));
                match (find(NalType::Sps), find(NalType::Pps)) {
                    (Some(s), Some(p)) if pps.is_none_or(|q| q == *p) => (s.to_vec(), p.to_vec()),
                    _ => return Err("a keyframe without SPS and PPS"),
                }
            }
        };
        // AUD first (H.264 7.4.1.2.3), then SPS, PPS and the rest.
        let aud = nals
            .iter()
            .copied()
            .filter(|n| NalType::of(n) == Some(NalType::AccessUnitDelimiter));
        let rest = nals.iter().copied().filter(|n| {
            !is_parameter_set(n) && NalType::of(n) != Some(NalType::AccessUnitDelimiter)
        });
        let out = join(aud.chain([&sps[..], &pps[..]]).chain(rest));
        let au = checked(out, true)?;
        (self.sps, self.pps) = (Some(sps), Some(pps));
        Ok(au)
    }
}

fn is_parameter_set(nal: &[u8]) -> bool {
    matches!(NalType::of(nal), Some(NalType::Sps | NalType::Pps))
}

fn join<'a>(nals: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    for n in nals {
        out.extend_from_slice(&START_CODE);
        out.extend_from_slice(n);
    }
    out
}

fn checked(annexb: Vec<u8>, idr: bool) -> Result<Encoded, &'static str> {
    match problems(&annexb).first() {
        Some(p) => Err(p),
        None => Ok(Encoded { annexb, idr }),
    }
}

/// NAL units as Intel Quick Sync emits them, from arifburhan's report and
/// fix (arifburhan/opendisplay-win b257eb3), shared with `encoder`'s tests.
#[cfg(test)]
pub(crate) mod fixtures {
    pub const SPS: &[u8] = &[0x27, 0x64, 0x00, 0x28, 0xac];
    pub const PPS: &[u8] = &[0x28, 0xee, 0x3c, 0xb0];
    pub const AUD: &[u8] = &[0x09, 0xf0];
    pub const SEI: &[u8] = &[0x06, 0x05, 0x01];
    pub const SLICE: &[u8] = &[0x21, 0x9a, 0x00, 0x00, 0x03, 0x01, 0x42];
    pub const IDR: &[u8] = &[0x25, 0x88, 0x84, 0x00, 0x03, 0x21];

    /// An access unit of `nals` with 4-byte start codes.
    pub fn au(nals: &[&[u8]]) -> Vec<u8> {
        nals.iter()
            .flat_map(|n| [&[0u8, 0, 0, 1][..], n].concat())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::{Assembler, problems};

    const PPS2: &[u8] = &[0x28, 0xee, 0x3c, 0x80];
    const SPS2: &[u8] = &[0x27, 0x64, 0x00, 0x1f, 0xac];

    fn none() -> Vec<u8> {
        Vec::new()
    }

    #[test]
    fn the_live_path_strips_repeated_and_drops_changed_parameter_sets() {
        let mut a = Assembler::default();
        assert_eq!(
            a.push(&au(&[SPS, PPS, IDR]), none).unwrap().annexb,
            au(&[SPS, PPS, IDR])
        );
        // Quick Sync's PPS on every frame goes.
        let p = a.push(&au(&[AUD, PPS, SEI, SLICE]), none).unwrap();
        assert_eq!(p.annexb, au(&[AUD, SEI, SLICE]));
        // A changed one would rebuild the receiver's decoder: dropped.
        assert!(a.push(&au(&[AUD, PPS2, SLICE]), none).is_err());
        assert!(a.push(&au(&[SPS2, SLICE]), none).is_err());
        // Also behind a repeated one, and on a keyframe.
        assert!(a.push(&au(&[AUD, PPS, PPS2, SLICE]), none).is_err());
        assert!(a.push(&au(&[SPS, PPS, PPS2, IDR]), none).is_err());
        assert!(a.push(&au(&[SPS, PPS, PPS, IDR]), none).is_ok());
        // Picture-less output is dropped too.
        assert!(a.push(&au(&[SEI]), none).is_err());
    }

    #[test]
    fn a_keyframe_needs_a_complete_matching_pair() {
        let mut a = Assembler::default();
        // Nothing known and nothing from the encoder: no bare keyframe.
        assert!(a.push(&au(&[IDR]), none).is_err());
        // The encoder's sequence header completes it.
        let got = a.push(&au(&[AUD, IDR]), || au(&[SPS, PPS])).unwrap();
        assert_eq!(got.annexb, au(&[AUD, SPS, PPS, IDR]));
        assert!(got.idr);
        // Known now: a bare keyframe gets the pair.
        assert_eq!(
            a.push(&au(&[IDR]), none).unwrap().annexb,
            au(&[SPS, PPS, IDR])
        );
        // The same SPS alone gets the known PPS.
        assert_eq!(
            a.push(&au(&[SPS, IDR]), none).unwrap().annexb,
            au(&[SPS, PPS, IDR])
        );
        // A new PPS alone is fine with the known SPS, and becomes known.
        assert_eq!(
            a.push(&au(&[PPS2, IDR]), none).unwrap().annexb,
            au(&[SPS, PPS2, IDR])
        );
        assert!(a.push(&au(&[PPS2, SLICE]), none).is_ok());
        // A new SPS without its PPS: dropped, and the old pair is no longer
        // trusted for the bare keyframe that follows.
        assert!(a.push(&au(&[SPS2, IDR]), none).is_err());
        assert!(a.push(&au(&[IDR]), none).is_err());
        // Parameter sets behind the slice are moved in front.
        assert_eq!(
            a.push(&au(&[IDR, SPS, PPS]), none).unwrap().annexb,
            au(&[SPS, PPS, IDR])
        );
    }

    #[test]
    fn a_keyframe_with_its_parameter_sets_and_a_plain_p_frame_conform() {
        assert!(problems(&au(&[SPS, PPS, IDR])).is_empty());
        assert!(problems(&au(&[AUD, SPS, PPS, SEI, IDR])).is_empty());
        assert!(problems(&au(&[AUD, SEI, SLICE])).is_empty());
    }

    #[test]
    fn the_quick_sync_pps_on_p_frames_is_caught() {
        let got = problems(&au(&[AUD, PPS, SEI, SLICE]));
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("non-keyframe"));
    }

    #[test]
    fn a_keyframe_without_parameter_sets_is_caught() {
        assert_eq!(
            problems(&au(&[IDR])),
            ["is a keyframe without SPS and PPS in front"]
        );
        // Behind the slice is too late for a decoder.
        assert_eq!(problems(&au(&[IDR, SPS, PPS])).len(), 1);
    }

    #[test]
    fn framing_mistakes_are_caught() {
        // A 3-byte start code in front of the slice.
        let mut three = au(&[SPS, PPS]);
        three.extend_from_slice(&[0, 0, 1]);
        three.extend_from_slice(IDR);
        assert!(problems(&three).contains(&"has a 3-byte start code"));
        // A control message is never a video frame (§4).
        let json = br#"{"type":"ping"}"#;
        assert!(problems(json).contains(&"does not start with a 4-byte start code"));
        assert!(problems(&au(&[SPS, PPS])).contains(&"carries no picture data"));
    }
}
