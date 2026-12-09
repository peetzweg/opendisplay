package app.opendisplay.android.video

import app.opendisplay.android.video.PanelRate.Mode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PanelRateTest {
    private fun vote(fps: Int, vararg rates: Float) = PanelRate.vote(fps, rates.toList())

    @Test
    fun sixtyOnA60And120PanelAsksFor120() = assertEquals(120f, vote(60, 60f, 120f))

    @Test
    fun sixtyOnA60And90PanelIsLeftAlone() {
        // 90 does not show 60 evenly, and a vote for 60 could hold down a
        // panel Android runs at 90 for its own animations.
        assertNull(vote(60, 60f, 90f))
        assertNull(vote(60, 90f, 60f))
    }

    @Test
    fun sixtyOnA60And90And120PanelAsksFor120() = assertEquals(120f, vote(60, 60f, 90f, 120f))

    @Test
    fun sixtyOnA144PanelAsksFor120OnlyIfItIsOffered() {
        assertEquals(120f, vote(60, 60f, 120f, 144f))
        assertNull(vote(60, 60f, 144f))
        assertNull(vote(60, 60f, 90f, 144f, 165f))
    }

    @Test
    fun theStreamsOwnRateIsNeverAskedFor() {
        assertNull(vote(60, 60f))
        assertNull(vote(30, 30f))
        assertNull(vote(90, 60f, 90f, 120f))
        assertNull(vote(120, 60f, 120f))
        assertNull(vote(60, 59.94f, 90f))
    }

    @Test
    fun thirtyTakesTwiceItsRateNotTheFastest() {
        assertEquals(60f, vote(30, 60f, 120f))
        assertEquals(60f, vote(30, 60f, 90f, 120f))
        assertEquals(60f, vote(30, 120f, 90f, 60f))
        assertEquals(60f, vote(30, 60f))
    }

    @Test
    fun aHigherMultipleIsTakenWhenTwiceTheRateIsNotOffered() {
        assertEquals(90f, vote(30, 90f, 120f))
        assertEquals(120f, vote(30, 120f))
        assertEquals(120f, vote(40, 60f, 120f))
        assertEquals(96f, vote(48, 60f, 96f, 120f))
    }

    @Test
    fun fiftyNeedsA100HzMode() {
        assertNull(vote(50, 60f, 120f))
        assertNull(vote(50, 50f, 60f))
        assertEquals(100f, vote(50, 50f, 60f, 100f, 120f))
    }

    @Test
    fun aStreamAt120OrAboveGetsNoVote() {
        // Twice its rate would be past the cap.
        assertNull(vote(120, 60f, 120f, 240f))
        assertNull(vote(144, 60f, 144f))
        assertNull(vote(90, 60f, 90f, 180f))
    }

    @Test
    fun neverAsksForMoreThan120() {
        assertEquals(120f, vote(60, 60f, 120f, 240f))
        assertNull(vote(60, 60f, 240f))
        assertNull(vote(60, 144f, 240f))
        assertNull(vote(60, 60f, 165f, 180f))
        assertNull(vote(48, 60f, 120f, 144f))
        assertEquals(60f, vote(30, 60f, 240f))
    }

    @Test
    fun theCapLeavesRoomForA120HzModeThatReportsAFractionMore() {
        assertEquals(120.00001f, vote(60, 60f, 120.00001f, 240f))
        assertEquals(120.5f, vote(60, 60f, 120.5f))
    }

    @Test
    fun panelRatesAreRarelyRoundNumbers() {
        // A Pixel 10a reports its two modes as 60.0 and 120.00001.
        assertEquals(120.00001f, vote(60, 60f, 120.00001f))
        assertEquals(119.88f, vote(60, 59.94f, 119.88f))
        assertEquals(59.94f, vote(30, 59.94f, 119.88f))
    }

    @Test
    fun orderDoesNotMatter() = assertEquals(120f, vote(60, 120f, 90f, 60f))

    @Test
    fun noVoteForAnUnknownStreamRate() {
        assertNull(vote(0, 60f, 120f))
        assertNull(vote(-1, 60f, 120f))
    }

    @Test
    fun noVoteForAnUnknownPanel() = assertNull(vote(60))

    // The Pixel 10a's two modes, as `dumpsys display` lists them.
    private val pixel60 = Mode(1, 1080, 2424, 60f, listOf(120.00001f))
    private val pixel120 = Mode(2, 1080, 2424, 120.00001f, listOf(60f))

    @Test
    fun api31TakesTheRatesTheCurrentModeSaysItSwitchesToSeamlessly() {
        for (sdk in listOf(31, 34, 37)) {
            assertEquals(listOf(60f, 120.00001f), PanelRate.seamlessRates(sdk, pixel60, listOf(pixel60, pixel120)))
            assertEquals(listOf(120.00001f, 60f), PanelRate.seamlessRates(sdk, pixel120, listOf(pixel60, pixel120)))
        }
    }

    @Test
    fun api31IgnoresModesTheCurrentOneDoesNotListAsSeamless() {
        // Each mode is a group of its own: switching would blank the screen.
        val alone60 = Mode(1, 1920, 1080, 60f)
        val alone120 = Mode(2, 1920, 1080, 120f)
        assertEquals(listOf(60f), PanelRate.seamlessRates(33, alone60, listOf(alone60, alone120)))
        assertNull(PanelRate.vote(60, PanelRate.seamlessRates(33, alone60, listOf(alone60, alone120))))
    }

    @Test
    fun api30TakesTheModesThatDifferInRateOnly() {
        val fhd60 = Mode(1, 1080, 2400, 60f)
        val fhd90 = Mode(2, 1080, 2400, 90f)
        val fhd120 = Mode(3, 1080, 2400, 120f)
        val qhd60 = Mode(4, 1440, 3200, 60f)
        val qhd120 = Mode(5, 1440, 3200, 120f)
        val all = listOf(fhd60, fhd90, fhd120, qhd60, qhd120)
        assertEquals(listOf(60f, 90f, 120f), PanelRate.seamlessRates(30, fhd60, all))
        assertEquals(listOf(120f, 60f, 90f), PanelRate.seamlessRates(30, fhd120, all))
        assertEquals(listOf(60f, 120f), PanelRate.seamlessRates(30, qhd60, all))
    }

    @Test
    fun api30DoesNotReadTheApi31List() {
        // Whatever a stand-in mode carries there, API 30 never had it.
        val a = Mode(1, 1080, 2400, 60f, listOf(240f))
        assertEquals(listOf(60f), PanelRate.seamlessRates(30, a, listOf(a)))
    }

    @Test
    fun aPanelWithOneModeOffersOnlyThat() {
        val only = Mode(1, 1080, 1920, 60f)
        assertEquals(listOf(60f), PanelRate.seamlessRates(30, only, listOf(only)))
        assertEquals(listOf(60f), PanelRate.seamlessRates(34, only, listOf(only)))
    }

    @Test
    fun belowApi30ThereAreNoRatesToAskFor() {
        for (sdk in listOf(21, 23, 29)) {
            assertEquals(emptyList<Float>(), PanelRate.seamlessRates(sdk, pixel60, listOf(pixel60, pixel120)))
        }
    }

    @Test
    fun thePixelGets120For60FromEitherMode() {
        for (current in listOf(pixel60, pixel120)) {
            assertEquals(120.00001f, PanelRate.vote(60, PanelRate.seamlessRates(37, current, listOf(pixel60, pixel120))))
        }
    }
}
