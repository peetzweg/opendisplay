package app.opendisplay.android.video

/**
 * Puts the panel rate vote (see [PanelRate]) on the video surface: picks the
 * form of `Surface.setFrameRate` the Android version has, and only calls it
 * when the rate to ask for is another one than the surface already has.
 *
 * Free of the framework, so the choice per API level is unit tested with a
 * stand-in [Target]. One thread only (the main thread in the app).
 */
class PanelRateRequest(private val sdk: Int) {
    /** The two forms of `Surface.setFrameRate` with a fixed-source vote. Rate 0 takes the vote back. */
    interface Target {
        /** API 30: `(rate, compatibility)`. It has no strategy argument and only ever switches seamlessly. */
        fun setFrameRate(rate: Float)

        /** API 31 and later: `(rate, compatibility, CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS)`. */
        fun setFrameRateOnlyIfSeamless(rate: Float)
    }

    enum class Outcome {
        /** Below API 30: nothing is ever called. */
        UNSUPPORTED,
        /** The surface already asks for this rate: nothing was called. */
        UNCHANGED,
        APPLIED,
        /** The call threw; see [lastError]. The next [ask] calls again, whatever its rate. */
        FAILED,
    }

    val isSupported: Boolean get() = sdk >= 30

    /** Whether [ask] uses the API 31 form. */
    val asksOnlyIfSeamless: Boolean get() = sdk >= 31

    /** What the surface asks for: 0 for nothing, null when the last call failed and it is not known. */
    var asked: Float? = 0f
        private set

    var lastError: RuntimeException? = null
        private set

    /** A new surface asks for nothing yet, and a destroyed one took its vote with it. */
    fun surfaceReplaced() {
        asked = 0f
    }

    fun ask(target: Target, rate: Float): Outcome {
        if (!isSupported) return Outcome.UNSUPPORTED
        if (asked == rate) return Outcome.UNCHANGED
        try {
            if (asksOnlyIfSeamless) target.setFrameRateOnlyIfSeamless(rate) else target.setFrameRate(rate)
        } catch (e: RuntimeException) {
            asked = null
            lastError = e
            return Outcome.FAILED
        }
        asked = rate
        return Outcome.APPLIED
    }
}
