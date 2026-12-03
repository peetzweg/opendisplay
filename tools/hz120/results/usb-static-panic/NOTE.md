# USB load runs with TV static (2026-12-02), not to be repeated

These runs streamed full-screen TV static to load the USB link. The method
kernel-panicked the Mac three times, with a DART fault in the hardware video
encoder (`dart-ave1 … PTE invalid exception on write`). The static pattern was
removed afterwards (see ../../README.md, Measuring).

- `usb-noise-18`, `-200`, `-500`, `-1000` and the `usb-noise-check` runs at 14:36,
  14:37, 14:38 and 14:39: the static never reached the screen. A bug in the pattern
  window hid it, so these measured the ordinary test pattern.
- `usb-noise-check` at 14:40 and `usb-noise100-500` at 14:41: static on screen,
  encoder at 500 Mbps. The link carried about 490 Mbps as 5 MB frames at 11–17
  fps, and the Mac dropped the rest (net↓). Throughput matched the encoder
  setting, so this is not the link's ceiling.
- The next run (1000 Mbps) panicked the Mac and left no report.
