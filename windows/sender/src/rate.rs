//! The frame rate a stream really runs at, which is what `streamConfig`
//! announces (PROTOCOL.md §6.2). No Windows API, so it unit-tests anywhere.

/// The rate to capture, encode and announce: the plan's, but never above the
/// streamed monitor's refresh (Desktop Duplication delivers at most one
/// image per refresh) nor above the encoder's own limit. `None`, 0 or 1:
/// not known, no limit (Windows reports 0 or 1 for "hardware default").
pub fn stream_fps(plan: u32, refresh: Option<u32>, encoder: Option<u32>) -> u32 {
    [refresh, encoder]
        .into_iter()
        .flatten()
        .filter(|&f| f > 1)
        .fold(plan, u32::min)
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::stream_fps;

    #[test]
    fn the_plan_rate_when_nothing_is_slower() {
        assert_eq!(stream_fps(60, Some(60), None), 60);
        assert_eq!(stream_fps(60, Some(144), None), 60);
        assert_eq!(stream_fps(60, None, None), 60);
    }

    #[test]
    fn never_above_the_monitor_refresh() {
        // A Linux or Windows receiver on a 120/144 Hz panel gets a 120 plan,
        // but every virtual display mode runs at 60 Hz.
        assert_eq!(stream_fps(120, Some(60), None), 60);
        assert_eq!(stream_fps(144, Some(59), None), 59);
    }

    #[test]
    fn never_above_the_encoder() {
        // The software encoder's cap.
        assert_eq!(stream_fps(60, Some(60), Some(30)), 30);
        assert_eq!(stream_fps(120, Some(144), Some(30)), 30);
        // A battery-saver plan is already below it.
        assert_eq!(stream_fps(30, Some(60), Some(30)), 30);
    }

    #[test]
    fn unknown_limits_change_nothing() {
        assert_eq!(stream_fps(60, Some(0), Some(0)), 60);
        assert_eq!(stream_fps(60, Some(1), None), 60);
        assert_eq!(stream_fps(0, None, None), 1);
    }
}
