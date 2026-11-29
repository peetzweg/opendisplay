package app.opendisplay.android.video

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PanelRateTest {
    private fun vote(fps: Int, vararg rates: Float) = PanelRate.vote(fps, rates.toList())

    @Test
    fun sixtyOnA60And120PanelAsksFor120() = assertEquals(120f, vote(60, 60f, 120f))

    @Test
    fun sixtyOnA60And90PanelStaysAt60() = assertEquals(60f, vote(60, 60f, 90f))

    @Test
    fun sixtyOnA60And90And120PanelAsksFor120() = assertEquals(120f, vote(60, 60f, 90f, 120f))

    @Test
    fun thirtyTakesTheHighestMultiple() {
        assertEquals(120f, vote(30, 60f, 90f, 120f))
        assertEquals(90f, vote(30, 60f, 90f))
        assertEquals(60f, vote(30, 60f))
    }

    @Test
    fun aStreamAtThePanelsTopRateKeepsIt() {
        assertEquals(120f, vote(120, 60f, 120f))
        assertEquals(90f, vote(90, 60f, 90f, 120f))
    }

    @Test
    fun ratesThatAreNotWholeMultiplesAreSkipped() {
        assertEquals(120f, vote(60, 60f, 90f, 120f, 144f, 165f))
        assertEquals(96f, vote(48, 60f, 96f, 120f))
    }

    @Test
    fun neverAsksForMoreThan120() {
        // 240 Hz is a whole multiple of 60, 120 and 30, and still not asked for.
        assertEquals(120f, vote(60, 60f, 120f, 240f))
        assertEquals(120f, vote(120, 60f, 120f, 240f))
        assertEquals(120f, vote(30, 60f, 90f, 120f, 240f))
        assertEquals(60f, vote(60, 60f, 144f, 240f))
        assertEquals(60f, vote(60, 60f, 165f, 180f))
    }

    @Test
    fun noVoteWhenOnlyRatesAbove120FitTheStream() {
        assertNull(vote(60, 144f, 240f))
        assertNull(vote(60, 180f))
        assertNull(vote(48, 60f, 120f, 144f))
        assertNull(vote(144, 60f, 144f))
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
        assertEquals(59.94f, vote(60, 59.94f, 90f))
    }

    @Test
    fun orderDoesNotMatter() = assertEquals(120f, vote(60, 120f, 90f, 60f))

    @Test
    fun noVoteWhenNoRateShowsTheStreamEvenly() {
        assertNull(vote(60, 90f))
        assertNull(vote(60, 50f, 100f))
        assertNull(vote(120, 60f, 90f)) // a panel slower than the stream
    }

    @Test
    fun noVoteForAnUnknownStreamRate() {
        assertNull(vote(0, 60f, 120f))
        assertNull(vote(-1, 60f, 120f))
    }

    @Test
    fun noVoteForAnUnknownPanel() = assertNull(vote(60))
}
