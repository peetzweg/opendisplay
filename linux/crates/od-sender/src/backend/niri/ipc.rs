//! niri IPC for virtual outputs: one JSON request per line over
//! `$NIRI_SOCKET`. Only the requests this backend uses are modelled, with
//! niri-ipc's wire shapes (externally tagged enums, snake_case struct fields).
//!
//! Virtual outputs are niri PR #3800, not in 26.04. [`NiriIpc::supports_virtual_outputs`]
//! probes without creating one: every niri that knows the request validates
//! the width before it creates anything, and one that does not know it fails
//! to parse the request and answers "error parsing request".

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

/// niri answers every request on the connection it arrives on; a stuck
/// compositor must not hang the sender's input thread.
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct NiriIpc {
    socket: PathBuf,
}

/// niri's reply, `{"Ok": ...}` or `{"Err": "..."}`.
pub type Reply = std::result::Result<Response, String>;

/// The replies the sender's requests produce.
#[derive(Debug, Deserialize)]
pub enum Response {
    Handled,
    Version(String),
    Outputs(HashMap<String, Output>),
    VirtualOutputCreated(String),
    OutputConfigChanged(OutputConfigChanged),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum OutputConfigChanged {
    Applied,
    OutputWasMissing,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Output {
    pub name: String,
    #[serde(default)]
    pub modes: Vec<Mode>,
    /// Index into `modes`; `None` while the output is disabled.
    #[serde(default)]
    pub current_mode: Option<usize>,
    #[serde(default)]
    pub logical: Option<LogicalOutput>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Mode {
    pub width: u16,
    pub height: u16,
    /// Millihertz, as niri reports it.
    pub refresh_rate: u32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct LogicalOutput {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

impl Output {
    pub fn mode(&self) -> Option<&Mode> {
        self.current_mode.and_then(|i| self.modes.get(i))
    }

    /// The logical (layout) rectangle, as `place` and the pen map use it.
    pub fn logical_rect(&self) -> Option<crate::backend::LayoutRect> {
        let logical = self.logical.as_ref()?;
        Some(crate::backend::LayoutRect {
            x: logical.x,
            y: logical.y,
            width: logical.width as i32,
            height: logical.height as i32,
        })
    }
}

#[derive(Debug, Serialize)]
pub enum Request<'a> {
    Version,
    Outputs,
    /// Width and height are in physical pixels, as the output's mode.
    CreateVirtualOutput {
        width: Option<u16>,
        height: Option<u16>,
        refresh_rate: Option<u32>,
        name: Option<&'a str>,
    },
    RemoveVirtualOutput {
        name: &'a str,
    },
    /// Apply a temporary output configuration (not saved to niri's config).
    Output {
        output: &'a str,
        action: OutputAction,
    },
}

#[derive(Debug, Serialize)]
pub enum OutputAction {
    Scale { scale: ScaleToSet },
    Position { position: PositionToSet },
    CustomMode { mode: ConfiguredMode },
}

#[derive(Debug, Serialize)]
pub enum ScaleToSet {
    Specific(f64),
}

#[derive(Debug, Serialize)]
pub enum PositionToSet {
    Specific(ConfiguredPosition),
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ConfiguredPosition {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ConfiguredMode {
    pub width: u16,
    pub height: u16,
    pub refresh: Option<f64>,
}

impl NiriIpc {
    pub fn new(socket: PathBuf) -> Self {
        Self { socket }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn version(&self) -> Result<String> {
        match self.request_ok(&Request::Version)? {
            Response::Version(v) => Ok(v),
            other => bail!("niri answered {other:?} to Version"),
        }
    }

    pub fn outputs(&self) -> Result<HashMap<String, Output>> {
        match self.request_ok(&Request::Outputs)? {
            Response::Outputs(o) => Ok(o),
            other => bail!("niri answered {other:?} to Outputs"),
        }
    }

    pub fn output(&self, name: &str) -> Result<Option<Output>> {
        Ok(self.outputs()?.remove(name))
    }

    pub fn create_virtual_output(
        &self,
        width: u16,
        height: u16,
        hz: u32,
        name: &str,
    ) -> Result<String> {
        let req = Request::CreateVirtualOutput {
            width: Some(width),
            height: Some(height),
            refresh_rate: Some(hz),
            name: Some(name),
        };
        match self.request(&req)? {
            Ok(Response::VirtualOutputCreated(created)) => Ok(created),
            Ok(other) => bail!("niri answered {other:?} to CreateVirtualOutput"),
            Err(e) => bail!("{e}"),
        }
    }

    /// `Ok(true)` when a virtual output was removed, `Ok(false)` when `name`
    /// is not a virtual output (a real monitor with an `od-` name).
    pub fn remove_virtual_output(&self, name: &str) -> Result<bool> {
        let req = Request::RemoveVirtualOutput { name };
        match self.request(&req)? {
            Ok(Response::Handled) => Ok(true),
            Err(e) if e.contains("not found") => Ok(false),
            Err(e) => bail!("{e}"),
            Ok(other) => bail!("niri answered {other:?} to RemoveVirtualOutput"),
        }
    }

    pub fn set_scale(&self, output: &str, scale: f64) -> Result<()> {
        self.configure(
            output,
            OutputAction::Scale {
                scale: ScaleToSet::Specific(scale),
            },
        )
    }

    pub fn set_position(&self, output: &str, x: i32, y: i32) -> Result<()> {
        self.configure(
            output,
            OutputAction::Position {
                position: PositionToSet::Specific(ConfiguredPosition { x, y }),
            },
        )
    }

    pub fn set_mode(&self, output: &str, width: u16, height: u16, hz: u32) -> Result<()> {
        self.configure(
            output,
            OutputAction::CustomMode {
                mode: ConfiguredMode {
                    width,
                    height,
                    refresh: Some(f64::from(hz)),
                },
            },
        )
    }

    fn configure(&self, output: &str, action: OutputAction) -> Result<()> {
        match self.request(&Request::Output { output, action })? {
            Ok(Response::OutputConfigChanged(OutputConfigChanged::Applied)) => Ok(()),
            Ok(Response::OutputConfigChanged(OutputConfigChanged::OutputWasMissing)) => {
                bail!("niri no longer has output {output}")
            }
            Ok(other) => bail!("niri answered {other:?} to Output"),
            Err(e) => bail!("{e}"),
        }
    }

    /// Whether this niri knows `CreateVirtualOutput` (PR #3800). The probe
    /// cannot create an output: a width of 0 is rejected before that, on
    /// every build that understands the request.
    pub fn supports_virtual_outputs(&self) -> Result<bool> {
        let probe = Request::CreateVirtualOutput {
            width: Some(0),
            height: Some(0),
            refresh_rate: Some(0),
            name: Some("od-probe"),
        };
        match self.request(&probe)? {
            Ok(Response::VirtualOutputCreated(name)) => {
                // Defensive: a future niri that accepts a 0-width output.
                let _ = self.remove_virtual_output(&name);
                Ok(true)
            }
            Ok(other) => bail!("niri answered {other:?} to the virtual-output probe"),
            // niri's server collapses every deserialize error to this text
            // (src/ipc/server.rs): the request variant is unknown.
            Err(e) if e == "error parsing request" => Ok(false),
            // The winit backend and any newer refusal saying unsupported means
            // this compositor cannot create virtual outputs.
            Err(e)
                if {
                    let lower = e.to_ascii_lowercase();
                    lower.contains("not supported") || lower.contains("unsupported")
                } =>
            {
                warn!("niri refused the virtual-output probe: {e}");
                Ok(false)
            }
            // Unknown refusals may be validation errors from a newer niri;
            // keep the capability optimistic instead of disabling the backend.
            Err(e) => {
                debug!("niri virtual-output probe gave an unknown refusal: {e}");
                Ok(true)
            }
        }
    }

    fn request_ok(&self, req: &Request<'_>) -> Result<Response> {
        match self.request(req)? {
            Ok(r) => Ok(r),
            Err(e) => bail!("{e}"),
        }
    }

    fn request(&self, req: &Request<'_>) -> Result<Reply> {
        let mut stream = UnixStream::connect(&self.socket)
            .with_context(|| format!("connecting to niri IPC at {}", self.socket.display()))?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let mut line = serde_json::to_string(req)?;
        line.push('\n');
        stream.write_all(line.as_bytes())?;
        let mut reader = BufReader::new(stream);
        let mut reply = String::new();
        if reader.read_line(&mut reply)? == 0 {
            bail!("niri closed the IPC connection without a reply");
        }
        serde_json::from_str(&reply)
            .with_context(|| format!("parsing niri's reply: {}", reply.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_have_niris_json_shape() {
        let create = Request::CreateVirtualOutput {
            width: Some(2732),
            height: Some(2048),
            refresh_rate: Some(120),
            name: Some("od-3f9a1c"),
        };
        assert_eq!(
            serde_json::to_string(&create).unwrap(),
            r#"{"CreateVirtualOutput":{"width":2732,"height":2048,"refresh_rate":120,"name":"od-3f9a1c"}}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::RemoveVirtualOutput { name: "od-3f9a1c" }).unwrap(),
            r#"{"RemoveVirtualOutput":{"name":"od-3f9a1c"}}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Output {
                output: "od-3f9a1c",
                action: OutputAction::Scale {
                    scale: ScaleToSet::Specific(2.0)
                },
            })
            .unwrap(),
            r#"{"Output":{"output":"od-3f9a1c","action":{"Scale":{"scale":{"Specific":2.0}}}}}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Output {
                output: "od-3f9a1c",
                action: OutputAction::Position {
                    position: PositionToSet::Specific(ConfiguredPosition { x: 1920, y: -100 }),
                },
            })
            .unwrap(),
            r#"{"Output":{"output":"od-3f9a1c","action":{"Position":{"position":{"Specific":{"x":1920,"y":-100}}}}}}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Output {
                output: "od-3f9a1c",
                action: OutputAction::CustomMode {
                    mode: ConfiguredMode {
                        width: 1366,
                        height: 1024,
                        refresh: Some(60.0),
                    }
                },
            })
            .unwrap(),
            r#"{"Output":{"output":"od-3f9a1c","action":{"CustomMode":{"mode":{"width":1366,"height":1024,"refresh":60.0}}}}}"#
        );
    }

    /// `niri msg outputs --json` on the patched build, trimmed to fields we
    /// read, and every reply shape used above.
    const OUTPUTS: &str = r#"{"Ok":{"Outputs":{
        "HEADLESS-1":{"name":"HEADLESS-1","make":"niri","model":"HEADLESS-1","serial":null,
          "physical_size":null,
          "modes":[{"width":1920,"height":1080,"refresh_rate":60000,"is_preferred":true}],
          "current_mode":0,"is_custom_mode":true,"vrr_supported":false,"vrr_enabled":false,
          "logical":{"x":0,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":"Normal"},
          "max_bpc":null},
        "od-3f9a1c":{"name":"od-3f9a1c","make":"niri","model":"od-3f9a1c","serial":null,
          "physical_size":null,
          "modes":[{"width":2732,"height":2048,"refresh_rate":120000,"is_preferred":true}],
          "current_mode":0,"is_custom_mode":true,"vrr_supported":false,"vrr_enabled":false,
          "logical":{"x":1920,"y":-100,"width":1366,"height":1024,"scale":2.0,"transform":"Normal"},
          "max_bpc":null}}}}"#;

    #[test]
    fn replies_parse_and_name_the_output() {
        let reply: Reply = serde_json::from_str(OUTPUTS).unwrap();
        let Response::Outputs(mut outputs) = reply.unwrap() else {
            panic!("not Outputs");
        };
        let ipad = outputs.remove("od-3f9a1c").unwrap();
        assert_eq!(ipad.name, "od-3f9a1c");
        let mode = ipad.mode().unwrap();
        assert_eq!(
            (mode.width, mode.height, mode.refresh_rate),
            (2732, 2048, 120_000)
        );
        let rect = ipad.logical_rect().unwrap();
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (1920, -100, 1366, 1024)
        );
        assert_eq!(ipad.logical.unwrap().scale, 2.0);

        let created: Reply =
            serde_json::from_str(r#"{"Ok":{"VirtualOutputCreated":"od-3f9a1c"}}"#).unwrap();
        assert!(matches!(created, Ok(Response::VirtualOutputCreated(n)) if n == "od-3f9a1c"));
        let applied: Reply =
            serde_json::from_str(r#"{"Ok":{"OutputConfigChanged":"Applied"}}"#).unwrap();
        assert!(matches!(
            applied,
            Ok(Response::OutputConfigChanged(OutputConfigChanged::Applied))
        ));
        let missing: Reply =
            serde_json::from_str(r#"{"Ok":{"OutputConfigChanged":"OutputWasMissing"}}"#).unwrap();
        assert!(matches!(
            missing,
            Ok(Response::OutputConfigChanged(
                OutputConfigChanged::OutputWasMissing
            ))
        ));
        let handled: Reply = serde_json::from_str(r#"{"Ok":"Handled"}"#).unwrap();
        assert!(matches!(handled, Ok(Response::Handled)));
        let error: Reply = serde_json::from_str(r#"{"Err":"output not found"}"#).unwrap();
        assert_eq!(error.unwrap_err(), "output not found");
    }

    /// A one-shot niri that answers the next request with `reply`.
    fn fake_niri(
        tag: &str,
        reply: &'static str,
    ) -> (NiriIpc, std::thread::JoinHandle<()>, PathBuf) {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("od-niri-ipc-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("niri.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            assert!(line.starts_with('{'), "{line}");
            stream.write_all(reply.as_bytes()).unwrap();
            stream.write_all(b"\n").unwrap();
        });
        (NiriIpc::new(socket), handle, dir)
    }

    #[test]
    fn the_capability_probe_reads_the_unknown_request_error() {
        // niri's IPC server collapses serde errors to this text; a build
        // without PR #3800 does not know CreateVirtualOutput.
        let (ipc, server, dir) = fake_niri("stock", r#"{"Err":"error parsing request"}"#);
        assert!(!ipc.supports_virtual_outputs().unwrap());
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_capability_probe_accepts_validation_and_unknown_refusals() {
        // A patched niri refuses the 0-width probe before creating anything.
        // Unknown refusal wording from a newer niri also stays optimistic.
        for message in [
            r#"{"Err":"width must be greater than 0"}"#,
            r#"{"Err":"output name must not be empty"}"#,
            r#"{"Err":"something new from a future niri"}"#,
        ] {
            let (ipc, server, dir) = fake_niri("patched", message);
            assert!(ipc.supports_virtual_outputs().unwrap(), "{message}");
            server.join().unwrap();
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_capability_probe_rejects_the_winit_backend() {
        let (ipc, server, dir) = fake_niri(
            "winit",
            r#"{"Err":"virtual outputs are not supported on the Winit backend"}"#,
        );
        assert!(!ipc.supports_virtual_outputs().unwrap());
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn capability_probe_rejects_other_unsupported_wordings() {
        for message in [
            r#"{"Err":"CreateVirtualOutput is NOT SUPPORTED in this backend"}"#,
            r#"{"Err":"unsupported request"}"#,
        ] {
            let (ipc, server, dir) = fake_niri("other", message);
            assert!(!ipc.supports_virtual_outputs().unwrap(), "{message}");
            server.join().unwrap();
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
