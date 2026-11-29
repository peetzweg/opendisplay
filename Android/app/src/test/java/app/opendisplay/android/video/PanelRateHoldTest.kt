package app.opendisplay.android.video

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelRateHoldTest {
    private var now = 10_000L
    private val hold = PanelRateHold { now }

    /** A frame [afterMs] after the previous one; true when it starts motion. */
    private fun frame(afterMs: Long): Boolean {
        now += afterMs
        return hold.noteFrame()
    }

    /** Frames [everyMs] apart for [forMs]; how many of them started motion. */
    private fun stream(everyMs: Long, forMs: Long): Int {
        var starts = 0
        repeat((forMs / everyMs).toInt()) { if (frame(everyMs)) starts++ }
        return starts
    }

    @Test
    fun aStreamStartsStill() {
        assertFalse(hold.isMoving)
        assertTrue(hold.isStillNow())
    }

    @Test
    fun theFirstFrameAloneIsNotMotion() {
        assertFalse(frame(0))
        assertFalse(hold.isMoving)
    }

    @Test
    fun twoFramesCloseTogetherAreMotionAndSaysSoOnce() {
        assertFalse(frame(0))
        assertTrue(frame(17))
        assertTrue(hold.isMoving)
        // Every later frame of the same motion is no news: no vote call per frame.
        assertEquals(0, stream(everyMs = 17, forMs = 2_000))
        assertTrue(hold.isMoving)
    }

    @Test
    fun theMotionGapIsInclusive() {
        frame(0)
        assertTrue(frame(PanelRateHold.MOTION_GAP_MS))
    }

    @Test
    fun framesFurtherApartThanTheGapAreNotMotion() {
        frame(0)
        assertFalse(frame(PanelRateHold.MOTION_GAP_MS + 1))
        assertFalse(hold.isMoving)
    }

    @Test
    fun loneFramesDoNotWakeThePanel() {
        // A blinking caret: one frame every half second, for a minute.
        assertEquals(0, stream(everyMs = 500, forMs = 60_000))
        assertFalse(hold.isMoving)
        // The menu bar clock: one a second.
        assertEquals(0, stream(everyMs = 1_000, forMs = 60_000))
        // Slow typing: five keystrokes a second.
        assertEquals(0, stream(everyMs = 200, forMs = 10_000))
        assertFalse(hold.isMoving)
    }

    @Test
    fun aMovingPictureIsNotStillWhileFramesKeepComing() {
        frame(0)
        frame(17)
        repeat(40) {
            stream(everyMs = 17, forMs = PanelRateHold.IDLE_CHECK_MS)
            assertFalse(hold.isStillNow())
        }
        assertTrue(hold.isMoving)
    }

    @Test
    fun halfASecondWithoutAFrameIsAStillPicture() {
        frame(0)
        frame(17)
        now += PanelRateHold.IDLE_AFTER_MS - 1
        assertFalse(hold.isStillNow())
        now += 1
        assertTrue(hold.isStillNow())
        assertFalse(hold.isMoving)
    }

    @Test
    fun slowButSteadyMotionKeepsTheVote() {
        // 10 fps: every gap is motion, and none is as long as the idle time.
        frame(0)
        assertTrue(frame(100))
        repeat(20) {
            stream(everyMs = 100, forMs = PanelRateHold.IDLE_CHECK_MS * 2)
            assertFalse(hold.isStillNow())
        }
    }

    @Test
    fun motionAfterAStillPictureWakesItAgain() {
        frame(0)
        frame(17)
        now += 2_000
        assertTrue(hold.isStillNow())
        // The first frame after the pause has no close neighbour yet.
        assertFalse(frame(0))
        assertFalse(hold.isMoving)
        assertTrue(frame(17))
        assertTrue(hold.isMoving)
    }

    @Test
    fun aLoneFrameWhileStillDoesNotCountTowardsLaterMotion() {
        frame(0)
        frame(17)
        now += 2_000
        assertTrue(hold.isStillNow())
        assertFalse(frame(0))      // caret
        assertFalse(frame(500))    // caret again
        assertTrue(hold.isStillNow())
        assertTrue(frame(17))      // now something moves
    }

    @Test
    fun manyPausesAndResumesReportEachChangeOnce() {
        frame(0)
        var starts = 0
        var stops = 0
        repeat(50) {
            starts += stream(everyMs = 17, forMs = 1_000)
            assertFalse(hold.isStillNow())
            now += 600
            if (hold.isStillNow()) stops++
            assertTrue(hold.isStillNow()) // asking again changes nothing
        }
        assertEquals(50, starts)
        assertEquals(50, stops)
    }

    @Test
    fun theCheckOfAStillPictureStaysStill() {
        // The caller stops checking on the first true; a late check must not flip anything.
        frame(0)
        frame(17)
        now += 1_000
        assertTrue(hold.isStillNow())
        now += 10_000
        assertTrue(hold.isStillNow())
        assertFalse(hold.isMoving)
    }

    @Test
    fun resetEndsMotionAndForgetsTheLastFrame() {
        frame(0)
        frame(17)
        hold.reset()
        assertFalse(hold.isMoving)
        assertTrue(hold.isStillNow())
        // A frame right after the reset has no neighbour from the old stream.
        assertFalse(frame(5))
        assertTrue(frame(17))
    }
}
