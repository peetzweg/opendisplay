package app.opendisplay.android.video

import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Which refresh rate to ask the panel for while a stream is shown.
 *
 * Frames are released to the surface as they arrive, not in step with the
 * panel. In a mode as fast as the stream, two frames then regularly land in
 * one refresh and one of them is never shown (a Pixel 10a left at 60 Hz
 * showed 48 to 56 of 60). In a mode at twice the stream rate, or another
 * whole multiple of it, each frame gets a refresh of its own, and sooner.
 *
 * The stream's own rate is never asked for. It would gain nothing, and an
 * explicit vote for it could hold down a panel that Android runs faster for
 * its own reasons (a 60/90 Hz panel animating at 90). No vote leaves such a
 * panel exactly as it is without this class.
 */
object PanelRate {
    /** How far a panel rate may sit from a whole multiple: 59.94 and 120.00001 count, 90 for 60 does not. */
    private const val TOLERANCE = 0.01

    /**
     * Never ask for more than this. Only 60 against 120 Hz is measured, a
     * faster mode costs more power, and no gain past 120 Hz is known.
     */
    const val MAX_RATE = 120f

    /** `android.view.Display.Mode` as far as the vote needs it, so the rules below run in a plain unit test. */
    data class Mode(
        val id: Int,
        val width: Int,
        val height: Int,
        val refreshRate: Float,
        /** `Display.Mode.getAlternativeRefreshRates()`, API 31 and later; empty before. */
        val alternativeRefreshRates: List<Float> = emptyList(),
    )

    /**
     * The lowest of [panelRates] up to [MAX_RATE] that is a whole multiple of
     * [streamFps] and at least twice it, or null for no vote: stream rate
     * unknown, or the panel has no such rate. The lowest, because twice the
     * stream rate already gives every frame its own refresh and anything
     * faster only costs power.
     * [panelRates] are the rates the panel can switch between without
     * blanking, the current one included.
     */
    fun vote(streamFps: Int, panelRates: Collection<Float>): Float? {
        if (streamFps <= 0) return null
        return panelRates.filter { rate ->
            if (rate > MAX_RATE * (1 + TOLERANCE)) return@filter false
            val multiple = (rate / streamFps).roundToInt()
            multiple >= 2 && abs(rate - multiple * streamFps) <= rate * TOLERANCE
        }.minOrNull()
    }

    /**
     * The refresh rates the panel can change between without blanking, the
     * [current] mode's first. Empty below API 30, where nothing is asked.
     *
     * API 31 and later say so themselves. API 30 does not: there it is the
     * modes that differ from the current one in rate only, the kind it
     * changes between by itself.
     */
    fun seamlessRates(sdk: Int, current: Mode, supported: Collection<Mode>): List<Float> = when {
        sdk < 30 -> emptyList()
        sdk >= 31 -> listOf(current.refreshRate) + current.alternativeRefreshRates
        else -> listOf(current.refreshRate) + supported.filter {
            it.id != current.id && it.width == current.width && it.height == current.height
        }.map { it.refreshRate }
    }
}
