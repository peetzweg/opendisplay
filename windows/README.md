# OpenDisplay on Windows

A Cargo workspace with one lock for the Windows apps:

- [`receiver/`](receiver/README.md): `od-receiver.exe`, shows a sender's desktop on a Windows PC.
- [`sender/`](sender/README.md): a Windows sender, imported from vhdlmike-labs/opendisplay-win.

Build and test everything from here with `cargo test --workspace`.
