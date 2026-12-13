//! Feeds Annex B files through the receiver's real decode pipeline and reports timing.
//!
//! usage: decode-bench [--throughput] [--start K] [--dump N out.nv12] <file.h264>...
//!   Files are fed back to back, so mixing resolutions exercises the SPS-change rebuild.
//!   --throughput  no per-frame GPU sync; report the sustained decode rate instead of latency.
//!   --fps N       pace input at N frames/s like a live sender (default: back to back).
//!   --start K     begin the first file at access unit K (a non-IDR simulates joining mid-GOP).
//!   --dump N      write decoded frame N (visible NV12) for comparison with a reference decoder.

#[cfg(windows)]
mod bench;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    bench::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("decode-bench drives Media Foundation and runs on Windows only");
    std::process::exit(1);
}
