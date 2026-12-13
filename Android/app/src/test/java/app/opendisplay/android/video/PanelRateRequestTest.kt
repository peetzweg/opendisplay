package app.opendisplay.android.video

import app.opendisplay.android.video.PanelRateRequest.Outcome
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelRateRequestTest {
    /** A surface that records which form was called with which rate. */
    private class Surface : PanelRateRequest.Target {
        val calls = mutableListOf<String>()
        var failing = false

        override fun setFrameRate(rate: Float) = record("api30", rate)
        override fun setFrameRateOnlyIfSeamless(rate: Float) = record("onlyIfSeamless", rate)

        private fun record(form: String, rate: Float) {
            calls += "$form($rate)"
            if (failing) throw IllegalStateException("Surface has already been released")
        }
    }

    private val surface = Surface()

    @Test
    fun belowApi30NothingIsEverCalled() {
        for (sdk in listOf(21, 23, 28, 29)) {
            val request = PanelRateRequest(sdk)
            assertFalse(request.isSupported)
            assertEquals(Outcome.UNSUPPORTED, request.ask(surface, 120f))
            assertEquals(Outcome.UNSUPPORTED, request.ask(surface, 0f))
        }
        assertEquals(emptyList<String>(), surface.calls)
    }

    @Test
    fun api30UsesTheFormWithoutAStrategy() {
        val request = PanelRateRequest(30)
        assertTrue(request.isSupported)
        assertFalse(request.asksOnlyIfSeamless)
        assertEquals(Outcome.APPLIED, request.ask(surface, 120f))
        assertEquals(Outcome.APPLIED, request.ask(surface, 0f))
        assertEquals(listOf("api30(120.0)", "api30(0.0)"), surface.calls)
    }

    @Test
    fun api31AndLaterAskOnlyIfSeamless() {
        for (sdk in listOf(31, 33, 35, 37)) {
            val own = Surface()
            val request = PanelRateRequest(sdk)
            assertTrue(request.asksOnlyIfSeamless)
            assertEquals(Outcome.APPLIED, request.ask(own, 120f))
            assertEquals(listOf("onlyIfSeamless(120.0)"), own.calls)
        }
    }

    @Test
    fun theSameRateIsNotAskedTwice() {
        val request = PanelRateRequest(34)
        assertEquals(Outcome.APPLIED, request.ask(surface, 120f))
        repeat(100) { assertEquals(Outcome.UNCHANGED, request.ask(surface, 120f)) }
        assertEquals(1, surface.calls.size)
        assertEquals(120f, request.asked)
    }

    @Test
    fun aFreshSurfaceIsNotToldToAskForNothing() {
        val request = PanelRateRequest(34)
        assertEquals(Outcome.UNCHANGED, request.ask(surface, 0f))
        assertEquals(emptyList<String>(), surface.calls)
    }

    @Test
    fun aNewSurfaceGetsTheVoteAgain() {
        val request = PanelRateRequest(34)
        request.ask(surface, 120f)
        request.surfaceReplaced()
        assertEquals(0f, request.asked)
        assertEquals(Outcome.APPLIED, request.ask(surface, 120f))
        assertEquals(2, surface.calls.size)
    }

    @Test
    fun aFailedVoteIsTriedAgainOnTheNextChange() {
        val request = PanelRateRequest(34)
        surface.failing = true
        assertEquals(Outcome.FAILED, request.ask(surface, 120f))
        assertNull(request.asked)
        assertEquals("Surface has already been released", request.lastError?.message)
        surface.failing = false
        assertEquals(Outcome.APPLIED, request.ask(surface, 120f))
        assertEquals(120f, request.asked)
    }

    @Test
    fun aFailedClearIsTriedAgainWhateverComesNext() {
        val request = PanelRateRequest(34)
        request.ask(surface, 120f)
        surface.failing = true
        assertEquals(Outcome.FAILED, request.ask(surface, 0f))
        surface.failing = false
        // The surface may still carry the old vote or not: both a vote and a clear call again.
        assertEquals(Outcome.APPLIED, request.ask(surface, 120f))
        surface.failing = true
        assertEquals(Outcome.FAILED, request.ask(surface, 0f))
        surface.failing = false
        assertEquals(Outcome.APPLIED, request.ask(surface, 0f))
        assertEquals(0f, request.asked)
        assertEquals(Outcome.UNCHANGED, request.ask(surface, 0f))
    }

    @Test
    fun aFailureOnApi30IsHandledTheSameWay() {
        val request = PanelRateRequest(30)
        surface.failing = true
        assertEquals(Outcome.FAILED, request.ask(surface, 60f))
        surface.failing = false
        assertEquals(Outcome.APPLIED, request.ask(surface, 60f))
        assertEquals(listOf("api30(60.0)", "api30(60.0)"), surface.calls)
    }
}
