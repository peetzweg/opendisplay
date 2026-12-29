//! Writes to the receiver that cannot hang the sender.
//!
//! A receiver that drops off the network without closing the connection
//! (Wi-Fi gone, device asleep) stops acknowledging data. Once the socket
//! buffer is full a plain write waits until TCP gives up, about 15 minutes
//! on Linux. The session only notices silence (§8.2) and Ctrl+C between
//! writes, so all that time it neither redials nor stops, and systemd's
//! SIGKILL then skips the display's cleanup. [`WriteGuard`] ends such a
//! write after a while without progress, and at once on shutdown.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::watch;
use tokio::time::Sleep;

/// The error of a write that made no progress for the guard's limit.
#[derive(Debug)]
pub struct Stalled(pub Duration);

impl std::fmt::Display for Stalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the receiver took no data for {} s",
            self.0.as_secs_f32()
        )
    }
}

impl std::error::Error for Stalled {}

/// A stream whose writes fail with [`Stalled`] (`TimedOut`) after `limit`
/// without progress, and with `ConnectionAborted` once shutdown is asked
/// while one is waiting. Reads, and writes that go through, are untouched.
pub struct WriteGuard<S> {
    inner: S,
    limit: Duration,
    /// Armed when a write first has to wait, dropped on progress. A write
    /// future dropped while waiting leaves it armed for the next write;
    /// `session()` never cancels a write, so that cannot happen today.
    stall: Option<Pin<Box<Sleep>>>,
    /// Resolves once shutdown is asked; `None` after that.
    shutdown: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl<S> WriteGuard<S> {
    pub fn new(inner: S, limit: Duration, mut shutdown: watch::Receiver<bool>) -> Self {
        let asked = async move {
            loop {
                if *shutdown.borrow_and_update() {
                    return;
                }
                if shutdown.changed().await.is_err() {
                    // Nobody can ask any more.
                    std::future::pending::<()>().await;
                }
            }
        };
        Self {
            inner,
            limit,
            stall: None,
            shutdown: Some(Box::pin(asked)),
        }
    }

    /// The inner write is waiting: give up on shutdown or after `limit`.
    fn waiting(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let asked = match self.shutdown.as_mut() {
            Some(f) => f.as_mut().poll(cx).is_ready(),
            None => true,
        };
        if asked {
            self.shutdown = None;
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "write abandoned: shutting down",
            )));
        }
        let limit = self.limit;
        let stall = self
            .stall
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(limit)));
        match stall.as_mut().poll(cx) {
            Poll::Ready(()) => {
                self.stall = None;
                Poll::Ready(Err(io::Error::new(io::ErrorKind::TimedOut, Stalled(limit))))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for WriteGuard<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Ready(r) => {
                this.stall = None;
                Poll::Ready(r)
            }
            Poll::Pending => this.waiting(cx),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for WriteGuard<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(5);

    /// A pipe holding 64 bytes, and a guard on its writing end.
    fn pipe() -> (
        WriteGuard<tokio::io::DuplexStream>,
        tokio::io::DuplexStream,
        watch::Sender<bool>,
    ) {
        let (ours, theirs) = tokio::io::duplex(64);
        let (tx, rx) = watch::channel(false);
        (WriteGuard::new(ours, LIMIT, rx), theirs, tx)
    }

    #[tokio::test(start_paused = true)]
    async fn a_write_nobody_reads_fails_after_the_limit() {
        let (mut w, _theirs, _tx) = pipe();
        let start = tokio::time::Instant::now();
        let e = w.write_all(&[0; 1024]).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(e.get_ref().is_some_and(|i| i.is::<Stalled>()), "{e}");
        assert_eq!(start.elapsed(), LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_reader_keeps_the_write_going() {
        let (mut w, mut theirs, _tx) = pipe();
        // Takes 16 bytes every 4 s: far slower than the write, never stuck
        // for the whole limit.
        let reader = tokio::spawn(async move {
            let mut got = 0;
            let mut buf = [0u8; 16];
            while got < 1024 {
                tokio::time::sleep(Duration::from_secs(4)).await;
                got += theirs.read(&mut buf).await.unwrap();
            }
            got
        });
        w.write_all(&[1; 1024]).await.unwrap();
        drop(w);
        assert_eq!(reader.await.unwrap(), 1024);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_ends_a_waiting_write_at_once() {
        let (mut w, _theirs, tx) = pipe();
        let start = tokio::time::Instant::now();
        let asker = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tx.send(true).unwrap();
            tx
        });
        let e = w.write_all(&[0; 1024]).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::ConnectionAborted);
        assert_eq!(start.elapsed(), Duration::from_secs(1));
        drop(asker.await.unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn writes_that_go_through_ignore_shutdown() {
        let (mut w, mut theirs, tx) = pipe();
        tx.send(true).unwrap();
        w.write_all(b"goodbye").await.unwrap();
        let mut buf = [0u8; 7];
        theirs.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"goodbye");
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_shutdown_sender_never_aborts() {
        let (mut w, _theirs, tx) = pipe();
        drop(tx);
        let e = w.write_all(&[0; 1024]).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
    }
}
