# Not a measurement

`20261202-204930-…-proresEncoderhw.txt` has no probe rows. The Mac's hardware
ProRes encoder worked: `prores: active hw lt apcs 2420x1668`, 3.2–3.4 ms per
frame, 818 KB, no errors. The iPad never showed the stream, though: it shows
its video view only once `videoSize` is known, and HEVC sets that from its
parameter sets. ProRes frames have none, so the Metal renderer never existed
and every frame was dropped (`prores: frame dropped, Metal renderer not
active`). With no canvas on screen, the synthetic Pencil never started.

Fixed in `Shared/StreamReceiver.swift`: `handleProRes` now publishes
`videoSize` itself, once per size per connection.
