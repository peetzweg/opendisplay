package app.opendisplay.android.video

import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Which refresh rate to ask the panel for while a stream is shown.
 *
 * Frames are released to the surface as they arrive, not in step with the
 * panel. In a mode as fast as the stream, two frames then regularly land in
 * one refresh and one of them is never shown (a Pixel 10a left at 60 Hz
 * showed 48 to 56 of 60). In a mode that is a whole multiple of the stream
 * rate each frame gets a refresh of its own, and sooner.
 */
object PanelRate {
    /** How far a panel rate may sit from a whole multiple: 59.94 and 120.00001 count, 90 for 60 does not. */
    private const val TOLERANCE = 0.01

    /**
     * The highest of [panelRates] that is a whole multiple of [streamFps], or
     * null for no vote: stream rate unknown, or no rate here shows it evenly.
     * [panelRates] are the rates the panel can switch between without
     * blanking, the current one included.
     */
    fun vote(streamFps: Int, panelRates: Collection<Float>): Float? {
        if (streamFps <= 0) return null
        return panelRates.filter { rate ->
            val multiple = (rate / streamFps).roundToInt()
            multiple >= 1 && abs(rate - multiple * streamFps) <= rate * TOLERANCE
        }.maxOrNull()
    }
}
